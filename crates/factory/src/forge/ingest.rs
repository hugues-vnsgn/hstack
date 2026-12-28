//! Turning a GitHub issue into a work item spec.
//!
//! From `factory/ingest.py`. The text of an issue comes from outside, so its author must be in
//! `trusted_authors`, and the new spec must read back as exactly the text that went in.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use unicode_normalization::UnicodeNormalization;

use crate::config::{ConfigError, parse_work_item_spec, resolve_repo_config};
use crate::draft::private_spec_text;
use crate::forge::{self, Forge, ForgeError};
use crate::git::{Git, GitError};
use crate::os::fs::{FsError, write_atomic};
use crate::pystr;
use crate::scratch::Scratch;
use crate::text::private_paths::PathHider;
use crate::types::{GitHubIssue, GithubLogin, HstackHome, IssueUrl, Slug, TrustedAuthors};

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_TITLE_SLUG_LEN: usize = 60;

/// Why there is no spec.
#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    /// The issue breaks a rule, or another spec is in the way. The text is the whole message.
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Config(#[from] ConfigError),
    #[error("{0}")]
    Git(#[from] GitError),
    #[error("{0}")]
    Forge(#[from] ForgeError),
    #[error("{0}")]
    File(#[from] FsError),
}

/// Writes the spec of an issue to `specs/<repo_id>/gh-<number>-<words of the title>.md` in the
/// hStack home, and gives its path.
///
/// A spec with the same text stays as it is. With `refresh`, one with another text is replaced.
///
/// # Errors
///
/// If the issue is closed, a pull request, of a stranger, too long or shows a private path, and if
/// the issue has a spec under another title.
pub fn ingest_github_issue(
    home: &HstackHome,
    repo_id: &Slug,
    issue: u64,
    refresh: bool,
) -> Result<PathBuf, IngestError> {
    let repo_cfg = resolve_repo_config(repo_id, home)?;
    let origin_url = Git::new(&repo_cfg.toolchain_path).origin_url(&repo_cfg.repo_path)?;
    let owner_repo = forge::parse_github_repo(&origin_url)?;
    let token = forge::read_token(&repo_cfg.forge_account, &repo_cfg.toolchain_path)?;
    let scratch = Scratch::unrecorded();
    let client = Forge::with_token(&repo_cfg, owner_repo.clone(), &scratch, token);
    let issue_record = client.fetch_issue(issue)?;
    let trusted: Vec<String> = match &repo_cfg.trusted_authors {
        TrustedAuthors::ForgeAccount => vec![repo_cfg.forge_account.clone()],
        TrustedAuthors::Listed(logins) => logins
            .iter()
            .map(|login| login.as_str().to_owned())
            .collect(),
    };
    let (work_item_id, content) = render_spec(
        &issue_record,
        repo_cfg.repo_id.as_str(),
        &repo_cfg.default_base_branch,
        &trusted,
        &owner_repo.to_string(),
        home,
    )?;
    let spec_path = home
        .specs(&repo_cfg.repo_id)
        .join(format!("{work_item_id}.md"));
    write_spec(&spec_path, &content, issue_record.number, refresh)?;
    Ok(spec_path)
}

/// Turns a fetched issue into the id and the bytes of its spec. It checks the issue and that the
/// spec reads back as the same title and body.
///
/// # Errors
///
/// If the issue breaks a rule, if the spec does not round-trip, and if its title or first paragraph
/// shows a private path.
pub fn render_spec(
    issue: &GitHubIssue,
    repo_id: &str,
    default_base_branch: &str,
    trusted_authors: &[String],
    owner_repo: &str,
    home: &HstackHome,
) -> Result<(Slug, Vec<u8>), IngestError> {
    validate_issue(issue, trusted_authors, owner_repo)?;
    let work_item_id: Slug = work_item_id(issue.number, &issue.title)
        .parse()
        .expect("a title slug is a lowercase slug");
    let frontmatter = [
        "---".to_owned(),
        format!("id: {work_item_id}"),
        format!("repo: {repo_id}"),
        format!("title: {}", format_title(&issue.title)),
        format!("base_branch: {default_base_branch}"),
        format!("source: {}", issue.html_url),
        "---".to_owned(),
    ]
    .join("\n");
    let content = format!("{frontmatter}\n{}", issue.body).into_bytes();
    let path = PathBuf::from(format!("{work_item_id}.md"));
    let parsed = match parse_work_item_spec(&content, &path, Some(default_base_branch)) {
        Ok(parsed) => parsed,
        Err(error) => {
            return Err(IngestError::Refused(format!(
                "issue #{} title cannot round-trip through the frontmatter parser: {error}",
                issue.number
            )));
        }
    };
    let same = parsed.work_item_id == work_item_id
        && parsed.repo_id.as_str() == repo_id
        && parsed.title == issue.title
        && parsed.base_branch == default_base_branch
        && parsed.source.as_ref().map(IssueUrl::as_str) == Some(issue.html_url.as_str())
        && parsed.allowed_protected_paths.is_empty()
        && parsed.allowed_failing_base_commands.is_empty()
        && parsed.body == issue.body;
    if !same {
        return Err(IngestError::Refused(format!(
            "issue #{} did not round-trip identically through the frontmatter parser",
            issue.number
        )));
    }
    let hider = PathHider::new(home);
    if let Some(problem) = private_spec_text(&parsed, &hider, 1) {
        return Err(IngestError::Refused(format!(
            "issue #{}: {problem}",
            issue.number
        )));
    }
    Ok((work_item_id, content))
}

/// Writes the bytes of a spec, keeping one that already has them, and refusing another title for the
/// same issue.
///
/// # Errors
///
/// If another spec of the issue is there, if the file has another text without `refresh`, and if
/// the file or its folder cannot be written.
pub fn write_spec(
    spec_path: &Path,
    content: &[u8],
    issue_number: u64,
    refresh: bool,
) -> Result<(), IngestError> {
    let specs_dir = spec_path.parent().unwrap_or(Path::new("."));
    let prefix = format!("gh-{issue_number}");
    let mut retitled: Vec<String> = Vec::new();
    match fs::read_dir(specs_dir) {
        Ok(entries) => {
            for entry in entries {
                let entry =
                    entry.map_err(|source| IngestError::File(FsError::new(specs_dir, source)))?;
                let other = entry.path();
                let Some(name) = other.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if !name.starts_with(&prefix) || !name.ends_with(".md") {
                    continue;
                }
                if other == spec_path {
                    continue;
                }
                let Some(stem) = name.strip_suffix(".md") else {
                    continue;
                };
                if stem == prefix || stem.starts_with(&format!("{prefix}-")) {
                    retitled.push(other.to_string_lossy().into_owned());
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(IngestError::File(FsError::new(specs_dir, error))),
    }
    retitled.sort();
    if !retitled.is_empty() {
        return Err(IngestError::Refused(format!(
            "issue #{issue_number} already has spec {}; delete it before ingesting the retitled issue",
            retitled.join(", ")
        )));
    }
    if spec_path.exists() {
        let current = fs::read(spec_path)
            .map_err(|source| IngestError::File(FsError::new(spec_path, source)))?;
        if current == content {
            return Ok(());
        }
        if !refresh {
            return Err(IngestError::Refused(format!(
                "spec {} already exists with different contents; pass --refresh to overwrite",
                spec_path.display()
            )));
        }
    }
    fs::create_dir_all(specs_dir)
        .map_err(|source| IngestError::File(FsError::new(specs_dir, source)))?;
    write_atomic(spec_path, content)?;
    Ok(())
}

fn validate_issue(
    issue: &GitHubIssue,
    trusted_authors: &[String],
    owner_repo: &str,
) -> Result<(), IngestError> {
    if issue.is_pull_request {
        return Err(IngestError::Refused(format!(
            "#{} is a pull request, not an issue",
            issue.number
        )));
    }
    let reference = issue
        .html_url
        .parse::<IssueUrl>()
        .map(|url| url.reference())
        .unwrap_or_default();
    if !reference.eq_ignore_ascii_case(&format!("{owner_repo}#{}", issue.number)) {
        return Err(IngestError::Refused(format!(
            "issue #{} html_url {} does not match {owner_repo}#{}",
            issue.number,
            pystr::repr(&issue.html_url),
            issue.number
        )));
    }
    let author = issue.author_login.to_lowercase();
    let is_trusted = issue.author_login.parse::<GithubLogin>().is_ok()
        && trusted_authors
            .iter()
            .any(|login| login.to_lowercase() == author);
    if !is_trusted {
        return Err(IngestError::Refused(format!(
            "issue #{} author {} is not in trusted_authors",
            issue.number,
            pystr::repr(&issue.author_login)
        )));
    }
    if issue.state != "open" {
        return Err(IngestError::Refused(format!(
            "issue #{} state is {}, expected 'open'",
            issue.number,
            pystr::repr(&issue.state)
        )));
    }
    if let Some(ch) = first_disallowed_c0(&issue.title) {
        return Err(IngestError::Refused(c0_error(issue.number, "title", ch)));
    }
    if pystr::strip(&issue.title).is_empty() {
        return Err(IngestError::Refused(format!(
            "issue #{} title is empty",
            issue.number
        )));
    }
    if issue
        .title
        .chars()
        .any(|ch| matches!(ch, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'))
    {
        return Err(IngestError::Refused(format!(
            "issue #{} title must be a single line",
            issue.number
        )));
    }
    if pystr::strip(&issue.body).is_empty() {
        return Err(IngestError::Refused(format!(
            "issue #{} body is empty",
            issue.number
        )));
    }
    let body_bytes = issue.body.len();
    if body_bytes > MAX_BODY_BYTES {
        return Err(IngestError::Refused(format!(
            "issue #{} body is {body_bytes} UTF-8 bytes, exceeding the {MAX_BODY_BYTES} byte limit",
            issue.number
        )));
    }
    if let Some(ch) = first_disallowed_c0(&issue.body) {
        return Err(IngestError::Refused(c0_error(issue.number, "body", ch)));
    }
    Ok(())
}

fn work_item_id(issue_number: u64, title: &str) -> String {
    let ascii: String = title.nfkd().filter(|ch| ch.is_ascii()).collect();
    let mut collapsed = String::new();
    let mut in_other = false;
    for ch in ascii.chars() {
        let ch = ch.to_ascii_lowercase();
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            collapsed.push(ch);
            in_other = false;
        } else if !in_other {
            collapsed.push('-');
            in_other = true;
        }
    }
    let collapsed = collapsed.trim_matches('-');
    let mut trimmed: Vec<char> = collapsed.chars().take(MAX_TITLE_SLUG_LEN).collect();
    while trimmed.last() == Some(&'-') {
        trimmed.pop();
    }
    let trimmed: String = if trimmed.is_empty() {
        "issue".to_owned()
    } else {
        trimmed.into_iter().collect()
    };
    format!("gh-{issue_number}-{trimmed}")
}

fn format_title(title: &str) -> String {
    let first = title.chars().next();
    let last = title.chars().next_back();
    let plain = pystr::strip(title) == title
        && !matches!(first, Some('\'' | '"'))
        && !matches!(last, Some('\'' | '"'))
        && !title.contains(['"', '\\', '\t']);
    if plain {
        return title.to_owned();
    }
    let mut escaped = String::with_capacity(title.len());
    for ch in title.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\t' => escaped.push_str("\\t"),
            _ => escaped.push(ch),
        }
    }
    format!("\"{escaped}\"")
}

fn first_disallowed_c0(text: &str) -> Option<char> {
    text.chars().find(|ch| {
        let code = u32::from(*ch);
        code < 0x20 && !matches!(ch, '\t' | '\n' | '\r')
    })
}

fn c0_error(number: u64, field: &str, ch: char) -> String {
    if ch == '\0' {
        format!("issue #{number} {field} contains a NUL byte")
    } else {
        format!(
            "issue #{number} {field} contains C0 control character U+{:04X}",
            u32::from(ch)
        )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use tempfile::tempdir;

    use super::*;
    use crate::os::process::{Env, SystemTools, find_program, search_path};
    use crate::os::testing::{mode_of, write_program};

    fn git_program() -> PathBuf {
        let path = search_path(&[], SystemTools::Base).unwrap();
        let env = Env::from([("PATH".to_owned(), path)]);
        find_program("git", &env).expect("the system has git")
    }

    fn git_at(folder: &Path, args: &[&str]) {
        let path = search_path(&[], SystemTools::Base).unwrap();
        let done = Command::new(git_program())
            .args(args)
            .current_dir(folder)
            .env_clear()
            .env("PATH", path)
            .env("HOME", folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("git starts");
        assert!(
            done.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
    }

    #[test]
    fn writing_a_spec_keeps_the_same_bytes_and_refuses_another_title() {
        let folder = tempdir().unwrap();
        let root = crate::os::fs::resolve(folder.path());
        let specs = root.join("specs");
        fs::create_dir_all(&specs).unwrap();
        let path = specs.join("gh-42-greet.md");
        write_spec(&path, b"one\n", 42, false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"one\n");
        assert_eq!(mode_of(&path), 0o600);
        let same = fs::metadata(&path).unwrap().modified().unwrap();
        write_spec(&path, b"one\n", 42, false).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), same);
        let error = write_spec(&path, b"two\n", 42, false).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("already exists with different contents; pass --refresh"),
            "{error}"
        );
        assert_eq!(fs::read(&path).unwrap(), b"one\n");
        write_spec(&path, b"two\n", 42, true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two\n");
        assert_eq!(mode_of(&path), 0o600);
        fs::remove_file(&path).unwrap();

        let old = specs.join("gh-42-old-title.md");
        fs::write(&old, "old\n").unwrap();
        let new = specs.join("gh-42-new-title.md");
        for refresh in [false, true] {
            let error = write_spec(&new, b"new\n", 42, refresh).unwrap_err();
            let message = error.to_string();
            assert!(
                message.contains(&format!(
                    "issue #42 already has spec {}; delete it before ingesting the retitled issue",
                    old.display()
                )),
                "{message}"
            );
        }
        assert!(!new.exists());
        fs::remove_file(&old).unwrap();
        let other_number = specs.join("gh-421-other.md");
        fs::write(&other_number, "other\n").unwrap();
        write_spec(&new, b"new\n", 42, false).unwrap();
        assert_eq!(fs::read(&new).unwrap(), b"new\n");
        assert!(other_number.is_file());
    }

    #[test]
    fn writing_a_new_spec_makes_its_folder_and_a_private_file() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("specs/gh-42-new.md");
        write_spec(&path, b"fresh\n", 42, false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"fresh\n");
        assert_eq!(mode_of(&path), 0o600);
    }

    #[test]
    fn ingest_reads_the_issue_through_gh_and_writes_the_spec() {
        let folder = tempdir().unwrap();
        let root = crate::os::fs::resolve(folder.path());
        let owner = root.join("owner");
        let toolchain = root.join("toolchain");
        let home_root = root.join("home");
        fs::create_dir_all(&owner).unwrap();
        fs::create_dir_all(&toolchain).unwrap();
        fs::create_dir_all(home_root.join("repos")).unwrap();
        git_at(&owner, &["init", "-q", "-b", "main"]);
        git_at(
            &owner,
            &[
                "config",
                "remote.origin.url",
                "git@github.com:acme/widgets.git",
            ],
        );
        let payload = "{\"number\":42,\"title\":\"Greet the whole world\",\"body\":\"## Problem\\n\\nToo short.\\n\",\"state\":\"open\",\"html_url\":\"https://github.com/acme/widgets/issues/42\",\"updated_at\":\"2026-12-20T10:00:00Z\",\"user\":{\"login\":\"octo\"}}";
        write_program(
            &toolchain.join("gh"),
            &format!(
                "#!/bin/sh\ncase \"$1 $2\" in\n  'auth token') printf '%s\\n' opaque_token_9876543210 ;;\n  'api repos/acme/widgets/issues/42') printf '%s' '{}' ;;\n  *) echo unexpected >&2; exit 9 ;;\nesac\n",
                payload.replace('\'', "'\\''")
            ),
        );
        let quote = |path: &Path| serde_json::to_string(&path.to_string_lossy()).unwrap();
        let config = format!(
            "repo_id = \"widgets\"\nrepo_path = {}\ndefault_base_branch = \"main\"\nforge_account = \"octo\"\ntoolchain_path = {}\n\n[drivers]\nbuilder_driver = \"claude\"\nbuilder_model = \"claude-opus-5-5\"\nbuilder_effort = \"high\"\nverifier_driver = \"agy\"\nverifier_model = \"gemini-4-neon\"\nverifier_effort = \"high\"\n\n[budgets]\nmax_fix_rounds = 2\nmax_builder_turns = 30\nmax_builder_budget_usd = 5.0\nmax_worker_timeout_s = 600\n\n[setup]\ndeps_cache_dir = {}\nlockfiles = []\ninstall_commands = [[\"true\"]]\n\n[verification]\ntier1_commands = [[\"true\"]]\nprotected_paths = []\nprotected_existing_paths = []\nprotected_package_json_keys = []\nsandbox_allow = []\n\n[intake]\ntrusted_authors = [\"octo\"]\n",
            quote(&owner),
            quote(&toolchain),
            quote(&root.join("deps")),
        );
        fs::write(home_root.join("repos/widgets.toml"), config).unwrap();
        let home = HstackHome::new(home_root.clone());
        let repo: Slug = "widgets".parse().unwrap();
        let path = ingest_github_issue(&home, &repo, 42, false).unwrap();
        assert_eq!(
            path,
            home_root.join("specs/widgets/gh-42-greet-the-whole-world.md")
        );
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "---\nid: gh-42-greet-the-whole-world\nrepo: widgets\ntitle: Greet the whole world\nbase_branch: main\nsource: https://github.com/acme/widgets/issues/42\n---\n## Problem\n\nToo short.\n"
        );
        assert!(!text.contains("opaque_token_9876543210"));
        assert_eq!(mode_of(&path), 0o600);
        assert_eq!(ingest_github_issue(&home, &repo, 42, false).unwrap(), path);
    }
}
