//! Work item spec parsing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub use super::ConfigError;
use super::repo::{RepoConfig, resolve_repo_config};
use super::values::{
    check_string, hex_bytes, is_github_login, relative_path_text, slug_text, strip_python,
    token_text,
};

const SPEC_KEYS: &[&str] = &[
    "id",
    "repo",
    "title",
    "base_branch",
    "allowed_protected_paths",
    "allowed_failing_base_commands",
    "source",
    "holdouts",
];
const SPEC_REQUIRED: &[&str] = &["id", "repo", "title"];
const SPEC_LIST_KEYS: &[&str] = &[
    "allowed_protected_paths",
    "allowed_failing_base_commands",
    "holdouts",
];
const FENCE: &str = "---";
const QUOTES: &str = "'\"";
const LIST_STOPS: &str = ",[]'\"";

type Scalars = HashMap<String, String>;
type Lists = HashMap<String, Vec<String>>;

/// A parsed work item spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkItemSpec {
    /// The work item identifier.
    pub work_item_id: String,
    /// The repository identifier.
    pub repo_id: String,
    /// The work item title.
    pub title: String,
    /// The branch the work starts from.
    pub base_branch: String,
    /// Paths under protected directories the work may change.
    pub allowed_protected_paths: Vec<String>,
    /// The spec body after the frontmatter.
    pub body: String,
    /// The path the spec was read from.
    pub spec_path: PathBuf,
    /// The SHA-256 of the raw spec bytes, lowercase hex.
    pub spec_sha256: String,
    /// The source GitHub issue URL.
    pub source: Option<String>,
    /// Commands allowed to fail on the base branch.
    pub allowed_failing_base_commands: Vec<Vec<String>>,
    /// Holdout set names.
    pub holdouts: Vec<String>,
}

/// Returns `owner/repo#number` for a canonical GitHub issue URL.
///
/// # Errors
///
/// Returns [`ConfigError`] when `url` is not a canonical issue URL.
pub fn github_issue_reference(url: &str) -> Result<String, ConfigError> {
    let invalid = || {
        ConfigError::new(format!(
            "{url:?} is not a https://github.com/<owner>/<repo>/issues/<n> URL"
        ))
    };
    let rest = url
        .strip_prefix("https://github.com/")
        .ok_or_else(invalid)?;
    let mut parts = rest.split('/');
    let owner = parts.next().ok_or_else(invalid)?;
    let repo = parts.next().ok_or_else(invalid)?;
    let issues = parts.next().ok_or_else(invalid)?;
    let number = parts.next().ok_or_else(invalid)?;
    if parts.next().is_some()
        || issues != "issues"
        || !is_github_login(owner)
        || !is_issue_repo(repo)
        || !is_issue_number(number)
    {
        return Err(invalid());
    }
    if repo.contains("..") || repo.ends_with('.') || repo.to_ascii_lowercase().ends_with(".git") {
        return Err(invalid());
    }
    Ok(format!("{owner}/{repo}#{number}"))
}

/// Reads and parses a work item spec from `path`.
///
/// # Errors
///
/// Returns [`ConfigError`] when the file cannot be read or the spec is invalid.
pub fn load_work_item_spec(
    path: &Path,
    default_base_branch: Option<&str>,
) -> Result<WorkItemSpec, ConfigError> {
    let raw = read_spec_bytes(path)?;
    parse_work_item_spec(&raw, path, default_base_branch)
}

/// Parses a work item spec from `raw`, naming errors with `path`.
///
/// # Errors
///
/// Returns [`ConfigError`] when `raw` is not a valid work item spec.
pub fn parse_work_item_spec(
    raw: &[u8],
    path: &std::path::Path,
    default_base_branch: Option<&str>,
) -> Result<WorkItemSpec, ConfigError> {
    let parsed = parse_spec_bytes(raw, path)?;
    build_spec(raw, path, &parsed, default_base_branch)
}

/// Loads a work item spec and its repository configuration.
///
/// # Errors
///
/// Returns [`ConfigError`] when either the spec or its repository config is
/// invalid or unreadable.
pub fn load_spec_and_repo(
    spec_path: &Path,
    hstack_home: Option<&Path>,
) -> Result<(WorkItemSpec, RepoConfig), ConfigError> {
    let raw = read_spec_bytes(spec_path)?;
    let parsed = parse_spec_bytes(&raw, spec_path)?;
    let repo_name = slug_text(
        parsed.scalars.get("repo").expect("required key checked"),
        &format!("{}: repo", spec_path.display()),
    )?;
    let repo = resolve_repo_config(&repo_name, hstack_home)?;
    let spec = build_spec(&raw, spec_path, &parsed, Some(&repo.default_base_branch))?;
    Ok((spec, repo))
}

struct ParsedSpec {
    scalars: Scalars,
    lists: Lists,
    body: String,
}

fn read_spec_bytes(path: &Path) -> Result<Vec<u8>, ConfigError> {
    std::fs::read(path)
        .map_err(|err| ConfigError::new(format!("{}: cannot read spec: {err}", path.display())))
}

fn parse_spec_bytes(raw: &[u8], path: &Path) -> Result<ParsedSpec, ConfigError> {
    let path_text = path.display().to_string();
    let text = std::str::from_utf8(raw)
        .map_err(|err| ConfigError::new(format!("{path_text}: spec is not UTF-8: {err}")))?;
    let lines = split_lines_keepends(text);
    if lines.is_empty() || trim_end_crlf(lines[0]) != FENCE {
        return Err(ConfigError::new(format!(
            "{path_text}: spec must start with a '---' frontmatter line"
        )));
    }
    let closing = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| trim_end_crlf(line) == FENCE)
        .map(|(index, _)| index);
    let Some(closing) = closing else {
        return Err(ConfigError::new(format!(
            "{path_text}: frontmatter is not closed with '---'"
        )));
    };
    let front_lines: Vec<&str> = lines[1..closing]
        .iter()
        .map(|line| trim_end_crlf(line))
        .collect();
    let (scalars, lists) = parse_frontmatter(&front_lines, &path_text)?;
    let missing: Vec<&str> = SPEC_REQUIRED
        .iter()
        .copied()
        .filter(|key| !scalars.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        return Err(ConfigError::new(format!(
            "{path_text}: missing frontmatter key(s) {}",
            missing.join(", ")
        )));
    }
    let body = lines[closing + 1..].concat();
    if strip_python(&body).is_empty() {
        return Err(ConfigError::new(format!("{path_text}: spec body is empty")));
    }
    Ok(ParsedSpec {
        scalars,
        lists,
        body,
    })
}

fn build_spec(
    raw: &[u8],
    path: &Path,
    parsed: &ParsedSpec,
    default_base_branch: Option<&str>,
) -> Result<WorkItemSpec, ConfigError> {
    let path_text = path.display().to_string();
    let base_branch = parsed
        .scalars
        .get("base_branch")
        .map(String::as_str)
        .or(default_base_branch);
    let Some(base_branch) = base_branch else {
        return Err(ConfigError::new(format!(
            "{path_text}: base_branch is missing and no default was given"
        )));
    };
    let work_item_id = slug_text(
        parsed.scalars.get("id").expect("required key checked"),
        &format!("{path_text}: id"),
    )?;
    let repo_id = slug_text(
        parsed.scalars.get("repo").expect("required key checked"),
        &format!("{path_text}: repo"),
    )?;
    let title = parsed
        .scalars
        .get("title")
        .expect("required key checked")
        .clone();
    let base_branch = token_text(base_branch, &format!("{path_text}: base_branch"))?;
    let mut allowed_protected_paths = Vec::new();
    if let Some(items) = parsed.lists.get("allowed_protected_paths") {
        for item in items {
            allowed_protected_paths.push(relative_path_text(
                item,
                &format!("{path_text}: allowed_protected_paths"),
            )?);
        }
    }
    let spec_sha256 = sha256_hex(raw);
    let source = match parsed.scalars.get("source") {
        None => None,
        Some(value) => Some(parse_source(value, &format!("{path_text}: source"))?),
    };
    let mut allowed_failing_base_commands: Vec<Vec<String>> = Vec::new();
    if let Some(items) = parsed.lists.get("allowed_failing_base_commands") {
        for item in items {
            let command =
                spec_command(item, &format!("{path_text}: allowed_failing_base_commands"))?;
            if !allowed_failing_base_commands.contains(&command) {
                allowed_failing_base_commands.push(command);
            }
        }
    }
    let holdout_items = parsed.lists.get("holdouts").map_or(&[][..], Vec::as_slice);
    let holdouts = parse_holdouts(holdout_items, &format!("{path_text}: holdouts"))?;
    Ok(WorkItemSpec {
        work_item_id,
        repo_id,
        title,
        base_branch,
        allowed_protected_paths,
        body: parsed.body.clone(),
        spec_path: path.to_path_buf(),
        spec_sha256,
        source,
        allowed_failing_base_commands,
        holdouts,
    })
}

fn sha256_hex(raw: &[u8]) -> String {
    let digest = Sha256::digest(raw);
    let bytes: &[u8] = digest.as_ref();
    hex_bytes(bytes)
}

fn parse_frontmatter(lines: &[&str], where_: &str) -> Result<(Scalars, Lists), ConfigError> {
    let mut scalars = Scalars::new();
    let mut lists = Lists::new();
    let mut block: Option<String> = None;
    for (index, line) in lines.iter().enumerate() {
        let number = index + 2;
        let at = format!("{where_}:{number}");
        if line.contains('\0') {
            return Err(ConfigError::new(format!("{at}: NUL byte in frontmatter")));
        }
        if let Some(item) = match_item_line(line)
            && let Some(key) = &block
        {
            let value = parse_value(item, LIST_STOPS, &at)?;
            lists
                .get_mut(key)
                .expect("block list key inserted before use")
                .push(value);
            continue;
        }
        if strip_python(line).is_empty() {
            continue;
        }
        let Some((key, raw_value)) = match_key_line(line) else {
            return Err(ConfigError::new(format!(
                "{at}: unsupported frontmatter line {line:?}"
            )));
        };
        let value = strip_python(raw_value).to_string();
        if !SPEC_KEYS.contains(&key) {
            return Err(ConfigError::new(format!(
                "{at}: unknown frontmatter key {key:?}"
            )));
        }
        if scalars.contains_key(key) || lists.contains_key(key) {
            return Err(ConfigError::new(format!(
                "{at}: duplicate frontmatter key {key:?}"
            )));
        }
        block = None;
        if SPEC_LIST_KEYS.contains(&key) {
            if value.is_empty() {
                lists.insert(key.to_string(), Vec::new());
                block = Some(key.to_string());
            } else if value.starts_with('[') {
                let items = parse_inline_list(&value, &at)?;
                lists.insert(key.to_string(), items);
            } else {
                return Err(ConfigError::new(format!("{at}: {key} must be a list")));
            }
        } else if value.is_empty() {
            return Err(ConfigError::new(format!("{at}: {key} must not be empty")));
        } else {
            let parsed = parse_value(&value, "", &at)?;
            scalars.insert(key.to_string(), parsed);
        }
    }
    Ok((scalars, lists))
}

fn parse_value(text: &str, stops: &str, where_: &str) -> Result<String, ConfigError> {
    let (value, end) = scan(text, 0, stops, where_)?;
    if skip_spaces(text, end) != text.len() {
        return Err(ConfigError::new(format!(
            "{where_}: unexpected text after the closing quote or list item"
        )));
    }
    if strip_python(&value).is_empty() {
        return Err(ConfigError::new(format!("{where_} must not be empty")));
    }
    Ok(value)
}

fn parse_inline_list(text: &str, where_: &str) -> Result<Vec<String>, ConfigError> {
    let mut items = Vec::new();
    let mut pos = skip_spaces(text, 1);
    let mut closed = text[pos..].starts_with(']');
    if closed {
        pos += 1;
    }
    while !closed {
        let (item, next_pos) = scan(text, pos, LIST_STOPS, where_)?;
        if strip_python(&item).is_empty() {
            return Err(ConfigError::new(format!("{where_}: empty list item")));
        }
        items.push(item);
        pos = skip_spaces(text, next_pos);
        let separator = text[pos..].chars().next();
        if separator != Some(',') && separator != Some(']') {
            return Err(ConfigError::new(format!(
                "{where_}: malformed list near {:?}",
                &text[pos..]
            )));
        }
        closed = separator == Some(']');
        pos = skip_spaces(text, pos + 1);
    }
    if pos != text.len() {
        return Err(ConfigError::new(format!(
            "{where_}: unexpected text after the closing ']'"
        )));
    }
    Ok(items)
}

fn scan(text: &str, pos: usize, stops: &str, where_: &str) -> Result<(String, usize), ConfigError> {
    if let Some(quote @ ('\'' | '"')) = text[pos..].chars().next() {
        let mut value = String::new();
        let start = pos + quote.len_utf8();
        let mut chars = text[start..].char_indices().peekable();
        while let Some((relative, ch)) = chars.next() {
            let index = start + relative;
            if ch == quote
                && quote == '\''
                && let Some(&(_, '\'')) = chars.peek()
            {
                value.push('\'');
                chars.next();
                continue;
            }
            if ch == quote {
                return Ok((value, index + ch.len_utf8()));
            }
            if ch == '\\' && quote == '"' {
                let escaped = match chars.next() {
                    Some((_, '"')) => '"',
                    Some((_, '\\')) => '\\',
                    Some((_, 'n')) => '\n',
                    Some((_, 't')) => '\t',
                    Some((_, other)) => {
                        return Err(ConfigError::new(format!(
                            "{where_}: unsupported escape {:?}",
                            format!("\\{other}")
                        )));
                    }
                    None => {
                        return Err(ConfigError::new(format!(
                            "{where_}: unsupported escape {:?}",
                            "\\"
                        )));
                    }
                };
                value.push(escaped);
                continue;
            }
            value.push(ch);
        }
        return Err(ConfigError::new(format!("{where_}: unbalanced quotes")));
    }
    let mut end = pos;
    for (relative, ch) in text[pos..].char_indices() {
        if stops.contains(ch) {
            break;
        }
        end = pos + relative + ch.len_utf8();
    }
    let value = strip_python(&text[pos..end]).to_string();
    if value.chars().last().is_some_and(|ch| QUOTES.contains(ch)) {
        return Err(ConfigError::new(format!("{where_}: unbalanced quotes")));
    }
    Ok((value, end))
}

fn skip_spaces(text: &str, mut pos: usize) -> usize {
    while let Some(ch) = text[pos..].chars().next() {
        if ch != ' ' && ch != '\t' {
            break;
        }
        pos += ch.len_utf8();
    }
    pos
}

fn match_key_line(line: &str) -> Option<(&str, &str)> {
    if line.contains('\n') {
        return None;
    }
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() && (bytes[index].is_ascii_lowercase() || bytes[index] == b'_') {
        index += 1;
    }
    if index == 0 || index >= bytes.len() || bytes[index] != b':' {
        return None;
    }
    let key = &line[..index];
    index += 1;
    if index == bytes.len() {
        return Some((key, ""));
    }
    if bytes[index] != b' ' && bytes[index] != b'\t' {
        return None;
    }
    while index < bytes.len() && (bytes[index] == b' ' || bytes[index] == b'\t') {
        index += 1;
    }
    Some((key, &line[index..]))
}

fn match_item_line(line: &str) -> Option<&str> {
    if line.contains('\n') {
        return None;
    }
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() && (bytes[index] == b' ' || bytes[index] == b'\t') {
        index += 1;
    }
    if index >= bytes.len() || bytes[index] != b'-' {
        return None;
    }
    index += 1;
    let spaces_start = index;
    while index < bytes.len() && (bytes[index] == b' ' || bytes[index] == b'\t') {
        index += 1;
    }
    if index == spaces_start {
        return None;
    }
    Some(&line[index..])
}

fn split_lines_keepends(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        let boundary = matches!(
            ch,
            '\n' | '\r'
                | '\u{000b}'
                | '\u{000c}'
                | '\u{001c}'
                | '\u{001d}'
                | '\u{001e}'
                | '\u{0085}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if !boundary {
            continue;
        }
        let mut end = index + ch.len_utf8();
        if ch == '\r'
            && let Some(&(next_index, '\n')) = chars.peek()
        {
            chars.next();
            end = next_index + 1;
        }
        lines.push(&text[start..end]);
        start = end;
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn trim_end_crlf(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

fn parse_source(value: &str, where_: &str) -> Result<String, ConfigError> {
    github_issue_reference(value).map_err(|err| ConfigError::new(format!("{where_}: {err}")))?;
    Ok(value.to_string())
}

fn parse_holdouts(items: &[String], where_: &str) -> Result<Vec<String>, ConfigError> {
    let mut names = Vec::with_capacity(items.len());
    for item in items {
        names.push(slug_text(item, where_)?);
    }
    for (index, name) in names.iter().enumerate() {
        if names[..index].contains(name) {
            return Err(ConfigError::new(format!("{where_} names a duplicate set")));
        }
    }
    Ok(names)
}

fn spec_command(value: &str, where_: &str) -> Result<Vec<String>, ConfigError> {
    let parts = shlex_split(value).map_err(|reason| {
        ConfigError::new(format!("{where_}: invalid command {value:?}: {reason}"))
    })?;
    if parts.is_empty() {
        return Err(ConfigError::new(format!(
            "{where_} must be a non-empty command"
        )));
    }
    let mut command = Vec::with_capacity(parts.len());
    for part in parts {
        check_string(&part, where_)?;
        command.push(part);
    }
    Ok(command)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShlexState {
    Start,
    Word,
    Quote(char),
    Escape,
    End,
}

fn shlex_split(text: &str) -> Result<Vec<String>, &'static str> {
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0;
    let mut state = ShlexState::Start;
    let mut tokens = Vec::new();
    while let Some(token) = next_shlex_token(&chars, &mut pos, &mut state)? {
        tokens.push(token);
    }
    Ok(tokens)
}

fn next_shlex_token(
    chars: &[char],
    pos: &mut usize,
    state: &mut ShlexState,
) -> Result<Option<String>, &'static str> {
    let mut token = String::new();
    let mut quoted = false;
    let mut escaped_state = ShlexState::Word;
    loop {
        let next = chars.get(*pos).copied();
        if next.is_some() {
            *pos += 1;
        }
        match *state {
            ShlexState::End => return Ok(None),
            ShlexState::Start => match next {
                None => {
                    *state = ShlexState::End;
                    break;
                }
                Some(' ' | '\t' | '\r' | '\n') => continue,
                Some('\\') => {
                    escaped_state = ShlexState::Word;
                    *state = ShlexState::Escape;
                }
                Some('\'') => *state = ShlexState::Quote('\''),
                Some('"') => *state = ShlexState::Quote('"'),
                Some(ch) => {
                    token.push(ch);
                    *state = ShlexState::Word;
                }
            },
            ShlexState::Quote(quote) => {
                quoted = true;
                match next {
                    None => return Err("No closing quotation"),
                    Some(ch) if ch == quote => *state = ShlexState::Word,
                    Some('\\') if quote == '"' => {
                        escaped_state = ShlexState::Quote(quote);
                        *state = ShlexState::Escape;
                    }
                    Some(ch) => token.push(ch),
                }
            }
            ShlexState::Escape => {
                let Some(ch) = next else {
                    return Err("No escaped character");
                };
                if let ShlexState::Quote(quote) = escaped_state
                    && ch != '\\'
                    && ch != quote
                {
                    token.push('\\');
                }
                token.push(ch);
                *state = escaped_state;
            }
            ShlexState::Word => match next {
                None => {
                    *state = ShlexState::End;
                    break;
                }
                Some(' ' | '\t' | '\r' | '\n') => {
                    *state = ShlexState::Start;
                    if !token.is_empty() || quoted {
                        break;
                    }
                }
                Some('\'') => *state = ShlexState::Quote('\''),
                Some('"') => *state = ShlexState::Quote('"'),
                Some('\\') => {
                    escaped_state = ShlexState::Word;
                    *state = ShlexState::Escape;
                }
                Some(ch) => token.push(ch),
            },
        }
    }
    if token.is_empty() && !quoted {
        Ok(None)
    } else {
        Ok(Some(token))
    }
}

fn is_issue_repo(text: &str) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 100
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn is_issue_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    matches!(bytes.first(), Some(b'1'..=b'9'))
        && bytes[1..].iter().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const RFC_SPEC: &str = r#"---
id: wi-001-example-fix
repo: jev-ios-bridge
title: Fix edge case in CLI argument parser
base_branch: main
allowed_protected_paths: []
---

## Problem
Observed bug and reproduction steps.

## Acceptance Criteria
- [ ] Parser rejects malformed flag values with exit code 2.
- [ ] New unit test in `tests/` covers the failing case.
"#;
    const TITLE: &str = "title: Fix edge case in CLI argument parser";
    const PATHS: &str = "allowed_protected_paths: []";

    fn parse_at(
        text: &str,
        path: &Path,
        default_base_branch: Option<&str>,
    ) -> Result<WorkItemSpec, ConfigError> {
        parse_work_item_spec(text.as_bytes(), path, default_base_branch)
    }

    fn parse(text: &str) -> Result<WorkItemSpec, ConfigError> {
        parse_at(text, Path::new("wi.md"), None)
    }

    fn parse_ok(text: &str) -> WorkItemSpec {
        match parse(text) {
            Ok(spec) => spec,
            Err(err) => panic!("unexpected error: {err}"),
        }
    }

    fn parse_err(text: &str) -> ConfigError {
        match parse(text) {
            Ok(_) => panic!("expected an error"),
            Err(err) => err,
        }
    }

    fn assert_error_contains(text: &str, needle: &str) {
        let message = parse_err(text).to_string();
        assert!(
            message.contains(needle),
            "{message:?} does not contain {needle:?}"
        );
    }

    fn rfc_replaced(old: &str, new: &str) -> String {
        RFC_SPEC.replacen(old, new, 1)
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    fn commands(groups: &[&[&str]]) -> Vec<Vec<String>> {
        groups
            .iter()
            .map(|group| group.iter().map(|item| (*item).to_string()).collect())
            .collect()
    }

    #[test]
    fn loads_the_rfc_spec() {
        let path = Path::new("wi.md");
        let spec = match parse_at(RFC_SPEC, path, None) {
            Ok(spec) => spec,
            Err(err) => panic!("{err}"),
        };
        assert_eq!(spec.work_item_id, "wi-001-example-fix");
        assert_eq!(spec.repo_id, "jev-ios-bridge");
        assert_eq!(spec.title, "Fix edge case in CLI argument parser");
        assert_eq!(spec.base_branch, "main");
        assert_eq!(spec.allowed_protected_paths, Vec::<String>::new());
        assert!(spec.body.starts_with("\n## Problem\n"));
        assert!(spec.body.contains("covers the failing case."));
        assert_eq!(spec.spec_path.as_path(), path);
        assert_eq!(
            spec.spec_sha256,
            "bc31e43d715f04b684e3f70c7d200812a70ec70d842b32a0fe9137ea0f72d695"
        );
        assert_eq!(spec.source, None);
        assert_eq!(
            spec.allowed_failing_base_commands,
            Vec::<Vec<String>>::new()
        );
        assert_eq!(spec.holdouts, Vec::<String>::new());
    }

    #[test]
    fn parses_optional_source_frontmatter_url() {
        for (line, expected) in [
            (
                "source: https://github.com/acme/widgets/issues/42",
                "https://github.com/acme/widgets/issues/42",
            ),
            (
                "source: \"https://github.com/Acme-Co/my.repo_v2/issues/7\"",
                "https://github.com/Acme-Co/my.repo_v2/issues/7",
            ),
        ] {
            let text = rfc_replaced(
                "base_branch: main\n",
                &format!("base_branch: main\n{line}\n"),
            );
            assert_eq!(parse_ok(&text).source.as_deref(), Some(expected));
        }
    }

    #[test]
    fn rejects_invalid_source_frontmatter_url() {
        for line in [
            "source:",
            "source: \"\"",
            "source: http://github.com/acme/widgets/issues/42",
            "source: https://gitlab.com/acme/widgets/issues/42",
            "source: https://github.com/acme/widgets/pull/42",
            "source: https://github.com/acme/widgets/issues/0",
            "source: https://github.com/acme/widgets/issues/01",
            "source: https://github.com/acme/widgets/issues/42/",
            "source: https://github.com/acme/widgets/issues/42#issuecomment-1",
            "source: https://github.com/acme/widgets/issues/42?a=1",
            "source: https://github.com/acme/widgets.git/issues/42",
            "source: https://github.com/acme/a..b/issues/42",
        ] {
            let text = rfc_replaced(
                "base_branch: main\n",
                &format!("base_branch: main\n{line}\n"),
            );
            let message = parse_err(&text).to_string();
            assert!(
                message.contains("source") || message == "wi.md:6 must not be empty",
                "{line}: {message:?}"
            );
        }
    }

    #[test]
    fn parses_allowed_failing_base_commands() {
        let cases: Vec<(String, Vec<Vec<String>>)> = vec![
            (
                rfc_replaced(
                    PATHS,
                    &format!("{PATHS}\nallowed_failing_base_commands: [\"yarn lint\"]"),
                ),
                commands(&[&["yarn", "lint"]]),
            ),
            (
                rfc_replaced(
                    PATHS,
                    &format!("{PATHS}\nallowed_failing_base_commands: [yarn lint, npm test]"),
                ),
                commands(&[&["yarn", "lint"], &["npm", "test"]]),
            ),
            (
                rfc_replaced(
                    PATHS,
                    &format!("{PATHS}\nallowed_failing_base_commands: []"),
                ),
                commands(&[]),
            ),
            (
                rfc_replaced(
                    PATHS,
                    &format!(
                        "{PATHS}\nallowed_failing_base_commands: [\"yarn   lint\", \"yarn lint\"]"
                    ),
                ),
                commands(&[&["yarn", "lint"]]),
            ),
            (
                rfc_replaced(
                    PATHS,
                    &format!(
                        "{PATHS}\nallowed_failing_base_commands: [\"sh -c 'yarn lint --quiet'\"]"
                    ),
                ),
                commands(&[&["sh", "-c", "yarn lint --quiet"]]),
            ),
            (
                rfc_replaced(
                    PATHS,
                    &format!("{PATHS}\nallowed_failing_base_commands: ['sh -c \"echo hi\"']"),
                ),
                commands(&[&["sh", "-c", "echo hi"]]),
            ),
            (
                rfc_replaced(
                    PATHS,
                    &format!(
                        "{PATHS}\nallowed_failing_base_commands:\n  - yarn lint\n  - \"./gradlew testDebugUnitTest\""
                    ),
                ),
                commands(&[&["yarn", "lint"], &["./gradlew", "testDebugUnitTest"]]),
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(parse_ok(&text).allowed_failing_base_commands, expected);
        }
    }

    #[test]
    fn rejects_bad_allowed_failing_base_commands() {
        for line in [
            "allowed_failing_base_commands: yarn lint",
            "allowed_failing_base_commands: [\"\"]",
            "allowed_failing_base_commands: ['\"\"']",
            "allowed_failing_base_commands: [\"sh -c '   '\"]",
            "allowed_failing_base_commands: [\"sh -c 'unterminated\"]",
            "allowed_failing_base_commands: [\"yarn lint\", \"\"]",
        ] {
            let text = rfc_replaced(PATHS, &format!("{PATHS}\n{line}"));
            let _ = parse_err(&text);
        }
    }

    #[test]
    fn rejects_duplicate_allowed_failing_base_commands_key() {
        let text = rfc_replaced(
            PATHS,
            "allowed_failing_base_commands: [\"yarn lint\"]\nallowed_failing_base_commands: [\"npm test\"]",
        );
        assert_error_contains(&text, "duplicate");
    }

    #[test]
    fn spec_sha256_changes_with_any_byte() {
        let first = parse_ok(RFC_SPEC).spec_sha256;
        let second = parse_ok(&format!("{RFC_SPEC}\n")).spec_sha256;
        assert_ne!(first, second);
    }

    #[test]
    fn parses_allowed_protected_paths_lists() {
        for (line, expected) in [
            (
                "allowed_protected_paths: [\"tsconfig.json\", \"scripts/**\"]",
                strings(&["tsconfig.json", "scripts/**"]),
            ),
            (
                "allowed_protected_paths: [tsconfig.json, scripts/**]",
                strings(&["tsconfig.json", "scripts/**"]),
            ),
            (
                "allowed_protected_paths: ['tsconfig.json']",
                strings(&["tsconfig.json"]),
            ),
            ("allowed_protected_paths: [ ]", strings(&[])),
            (
                "allowed_protected_paths: [\"a,b.json\"]",
                strings(&["a,b.json"]),
            ),
            (
                "allowed_protected_paths: [ 'x y/**' , \"z\" ]",
                strings(&["x y/**", "z"]),
            ),
            (
                "allowed_protected_paths:\n  - 'a,b.json'",
                strings(&["a,b.json"]),
            ),
            (
                "allowed_protected_paths:\n  - tsconfig.json\n  - \"scripts/**\"\n- .github/**",
                strings(&["tsconfig.json", "scripts/**", ".github/**"]),
            ),
        ] {
            let text = rfc_replaced(PATHS, line);
            assert_eq!(parse_ok(&text).allowed_protected_paths, expected);
        }
    }

    #[test]
    fn block_list_is_followed_by_more_keys() {
        let text = RFC_SPEC
            .replacen("allowed_protected_paths: []\n", "", 1)
            .replacen(
                "id: wi-001-example-fix\n",
                "id: wi-001-example-fix\nallowed_protected_paths:\n  - tsconfig.json\n",
                1,
            );
        let item = parse_ok(&text);
        assert_eq!(item.allowed_protected_paths, strings(&["tsconfig.json"]));
        assert_eq!(item.repo_id, "jev-ios-bridge");
    }

    #[test]
    fn optional_keys_default() {
        let text = RFC_SPEC.replacen("base_branch: main\n", "", 1).replacen(
            "allowed_protected_paths: []\n",
            "",
            1,
        );
        let item = match parse_at(&text, Path::new("wi.md"), Some("release/1.2")) {
            Ok(item) => item,
            Err(err) => panic!("{err}"),
        };
        assert_eq!(item.base_branch, "release/1.2");
        assert_eq!(item.allowed_protected_paths, Vec::<String>::new());
    }

    #[test]
    fn spec_base_branch_wins_over_default() {
        let item = match parse_at(RFC_SPEC, Path::new("wi.md"), Some("develop")) {
            Ok(item) => item,
            Err(err) => panic!("{err}"),
        };
        assert_eq!(item.base_branch, "main");
    }

    #[test]
    fn quoted_scalars_are_unquoted() {
        let text = rfc_replaced(TITLE, "title: \"Fix: parser edge case\"");
        assert_eq!(parse_ok(&text).title, "Fix: parser edge case");
    }

    #[test]
    fn parses_title_scalars() {
        for (line, expected) in [
            ("title: \"Fix \\\"--sha\\\" flag\"", "Fix \"--sha\" flag"),
            ("title: 'Don''t skip'", "Don't skip"),
            ("title: \"tab\\tand \\\\ slash\"", "tab\tand \\ slash"),
            ("title: Fix: colon in title", "Fix: colon in title"),
            ("title: Don't skip", "Don't skip"),
            ("title: Fix [bug] in parser", "Fix [bug] in parser"),
            ("title: \"  padded  \"", "  padded  "),
        ] {
            let text = rfc_replaced(TITLE, line);
            assert_eq!(parse_ok(&text).title, expected);
        }
    }

    #[test]
    fn rejects_bad_default_base_branch() {
        let text = RFC_SPEC.replacen("base_branch: main\n", "", 1);
        for default in ["   ", "-main", "main dev", "main\n"] {
            let message = match parse_at(&text, Path::new("wi.md"), Some(default)) {
                Ok(_) => panic!("expected an error for {default:?}"),
                Err(err) => err.to_string(),
            };
            assert!(message.contains("base_branch"), "{message:?}");
        }
    }

    #[test]
    fn crlf_spec_parses() {
        let text = RFC_SPEC.replace('\n', "\r\n");
        assert_eq!(
            parse_ok(&text).title,
            "Fix edge case in CLI argument parser"
        );
    }

    #[test]
    fn rejects_bad_specs() {
        let front = match RFC_SPEC.split_once("---\n\n") {
            Some((head, _)) => head,
            None => RFC_SPEC,
        };
        let without_fence = RFC_SPEC.strip_prefix("---\n").unwrap_or(RFC_SPEC);
        let cases: Vec<(String, &str)> = vec![
            (
                rfc_replaced("base_branch: main\n", "skills: [tdd]\n"),
                "unknown frontmatter key",
            ),
            (
                rfc_replaced("base_branch: main\n", "auto_merge: true\n"),
                "unknown",
            ),
            (
                rfc_replaced("base_branch: main\n", "id: wi-002\n"),
                "duplicate",
            ),
            (
                rfc_replaced("base_branch: main\n", "allowed_protected_paths: [a]\n"),
                "duplicate",
            ),
            (
                rfc_replaced("id: wi-001-example-fix\n", ""),
                "missing frontmatter key(s) id",
            ),
            (
                rfc_replaced("repo: jev-ios-bridge\n", ""),
                "missing frontmatter key(s) repo",
            ),
            (
                rfc_replaced("title: Fix edge case in CLI argument parser\n", ""),
                "title",
            ),
            (rfc_replaced(TITLE, "title:"), "empty"),
            (rfc_replaced(TITLE, "title: \"\""), "empty"),
            (format!("{front}---\n"), "body is empty"),
            (format!("{front}---\n  \n\t\n"), "body is empty"),
            (without_fence.to_string(), "must start"),
            (format!("\n{RFC_SPEC}"), "must start"),
            (
                "---\nid: wi-1\nrepo: r\ntitle: t\n".to_string(),
                "not closed",
            ),
            (String::new(), "must start"),
            (
                rfc_replaced("id: wi-001-example-fix", "id: ../escape"),
                "slug",
            ),
            (
                rfc_replaced("repo: jev-ios-bridge", "repo: Jev/Bridge"),
                "slug",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: tsconfig"),
                "must be a list",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [a,,b]"),
                "empty",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [\"../x\"]"),
                "repository-relative",
            ),
            (
                rfc_replaced("repo: jev-ios-bridge", "  repo: jev-ios-bridge"),
                "unsupported",
            ),
            (
                rfc_replaced("repo: jev-ios-bridge", "- jev-ios-bridge"),
                "unsupported",
            ),
            (
                rfc_replaced("repo: jev-ios-bridge", "repo: \"jev-ios-bridge"),
                "quotes",
            ),
            (
                rfc_replaced("repo: jev-ios-bridge", "repo: jev-ios-bridge'"),
                "quotes",
            ),
            (
                rfc_replaced(TITLE, "title: \"npm test\" fails on \"phase4\""),
                "after the closing",
            ),
            (
                rfc_replaced(TITLE, "title: 'it's broken'"),
                "after the closing",
            ),
            (rfc_replaced(TITLE, "title: \"bad \\q escape\""), "escape"),
            (rfc_replaced(TITLE, "title: \"unterminated \\\""), "quotes"),
            (rfc_replaced(TITLE, "title: nul\0byte"), "NUL"),
            (rfc_replaced(TITLE, "title: ends with quote\""), "quotes"),
            (
                rfc_replaced("base_branch: main", "base_branch: -main"),
                "base_branch",
            ),
            (
                rfc_replaced("base_branch: main", "base_branch: main dev"),
                "base_branch",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [[a]]"),
                "list",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [a] [b]"),
                "after",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [\"a\", ]"),
                "empty",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [a, b"),
                "list",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [a]]"),
                "after",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [a[b]]"),
                "list",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [a\"b]"),
                "list",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: ['a]"),
                "quotes",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [\"a\" \"b\"]"),
                "list",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: ['.']"),
                "repository-relative",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [./x]"),
                "repository-relative",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths: [\" x\"]"),
                "repository-relative",
            ),
            (
                rfc_replaced(PATHS, "allowed_protected_paths:\n  - [a]"),
                "list",
            ),
            (rfc_replaced("repo: jev-ios-bridge", "repo: \""), "quotes"),
        ];
        for (text, message) in cases {
            assert_error_contains(&text, message);
        }
    }

    #[test]
    fn missing_base_branch_without_default_fails() {
        let text = RFC_SPEC.replacen("base_branch: main\n", "", 1);
        assert_error_contains(&text, "base_branch");
    }

    #[test]
    fn rejects_non_utf8_spec() {
        let raw = b"---\nid: wi-1\nrepo: r\ntitle: \xff\n---\nbody\n";
        let message = match parse_work_item_spec(raw, Path::new("wi.md"), None) {
            Ok(_) => panic!("expected an error"),
            Err(err) => err.to_string(),
        };
        assert!(message.contains("UTF-8"), "{message:?}");
    }

    #[test]
    fn reports_frontmatter_line_numbers() {
        let message = parse_err(&rfc_replaced(TITLE, "title: \"bad \\q escape\"")).to_string();
        assert!(message.starts_with("wi.md:4:"), "{message:?}");
        assert!(message.contains("unsupported escape"), "{message:?}");

        let message =
            parse_err(&rfc_replaced("base_branch: main\n", "skills: [tdd]\n")).to_string();
        assert!(message.starts_with("wi.md:5:"), "{message:?}");
        assert!(message.contains("unknown frontmatter key"), "{message:?}");

        let message = parse_err(&rfc_replaced(PATHS, "allowed_protected_paths: [a, b")).to_string();
        assert!(message.starts_with("wi.md:6:"), "{message:?}");
        assert!(message.contains("malformed list"), "{message:?}");

        let message = parse_err(&rfc_replaced(TITLE, "title: nul\0byte")).to_string();
        assert!(message.starts_with("wi.md:4:"), "{message:?}");
        assert!(message.contains("NUL"), "{message:?}");
    }

    #[test]
    fn splitlines_understands_more_line_boundaries() {
        let front = [
            "id: wi-001-example-fix",
            "repo: jev-ios-bridge",
            "title: Fix edge case in CLI argument parser",
            "base_branch: main",
            "allowed_protected_paths: []",
        ];
        for separator in [
            "\r", "\u{000b}", "\u{000c}", "\u{001c}", "\u{001d}", "\u{001e}", "\u{0085}",
            "\u{2028}", "\u{2029}",
        ] {
            let text = format!("---\n{}\n---\n\nbody\n", front.join(separator));
            let spec = parse_ok(&text);
            assert_eq!(spec.title, "Fix edge case in CLI argument parser");
        }
        let text = rfc_replaced(TITLE, "title: a\u{001f}b");
        assert_eq!(parse_ok(&text).title, "a\u{001f}b");
    }

    #[test]
    fn python_whitespace_is_stripped_everywhere() {
        let rfc_front = "base_branch: main\n";
        for space in [
            "\u{0009}", "\u{000b}", "\u{000c}", "\u{001c}", "\u{001f}", "\u{0085}", "\u{00a0}",
            "\u{1680}", "\u{2000}", "\u{2028}", "\u{3000}",
        ] {
            let text = rfc_replaced(rfc_front, &format!("{rfc_front}{space}\n"));
            let _ = parse_ok(&text);
        }
        let message = parse_err(&rfc_replaced(TITLE, "title: \"\u{00a0}\"")).to_string();
        assert_eq!(message, "wi.md:4 must not be empty");
        assert_error_contains(
            &rfc_replaced(PATHS, "allowed_protected_paths: [\"\u{00a0}x\"]"),
            "repository-relative",
        );
        assert_error_contains(
            &rfc_replaced(PATHS, "allowed_protected_paths: [\"x\u{00a0}\"]"),
            "repository-relative",
        );
        let text = rfc_replaced(PATHS, "allowed_protected_paths:\n  - \u{00a0}a\u{00a0}");
        assert_eq!(parse_ok(&text).allowed_protected_paths, strings(&["a"]));
    }

    #[test]
    fn token_rejects_python_whitespace_and_nonprinting_chars() {
        let text = RFC_SPEC.replacen("base_branch: main\n", "", 1);
        for default in [
            "main\u{00a0}",
            "main\u{001c}",
            "main\u{200b}",
            "m\u{feff}ain",
        ] {
            let message = match parse_at(&text, Path::new("wi.md"), Some(default)) {
                Ok(_) => panic!("expected an error for {default:?}"),
                Err(err) => err.to_string(),
            };
            assert!(message.contains("base_branch"), "{message:?}");
        }
        let spec = match parse_at(&text, Path::new("wi.md"), Some("mân")) {
            Ok(spec) => spec,
            Err(err) => panic!("{err}"),
        };
        assert_eq!(spec.base_branch, "mân");
    }

    #[test]
    fn relative_path_matches_pure_posix_path() {
        for good in ["a", "a/b", "a.b", "a-b_c", "a b"] {
            match relative_path_text(good, "where") {
                Ok(value) => assert_eq!(value, good),
                Err(err) => panic!("{good:?}: {err}"),
            }
        }
        for bad in [
            "",
            ".",
            "..",
            "/",
            "//a",
            "a/",
            "a//b",
            "a/./b",
            "./a",
            "a/.",
            "a/../b",
            "a\\b",
            " x",
            "x ",
            "x\u{001c}",
            "\u{001c}x",
            "\u{00a0}x",
        ] {
            assert!(
                relative_path_text(bad, "where").is_err(),
                "{bad:?} was accepted"
            );
        }
    }

    #[test]
    fn fullmatch_and_dot_semantics() {
        assert!(match_key_line("id: x").is_some());
        assert!(match_key_line("id: x\ny").is_none());
        assert!(match_key_line("id: x\ry").is_some());
        assert!(match_item_line("- x\ny").is_none());
        assert!(match_item_line("- x\ry").is_some());

        let message =
            parse_err(&rfc_replaced("id: wi-001-example-fix", "id: \"wi-1\\n\"")).to_string();
        assert!(message.contains("slug"), "{message:?}");
        assert!(github_issue_reference("https://github.com/acme/widgets/issues/1\n").is_err());
    }

    #[test]
    fn shlex_matches_python_default_split_mode() {
        let ok_cases: &[(&str, &[&str])] = &[
            ("yarn lint", &["yarn", "lint"]),
            ("yarn   lint", &["yarn", "lint"]),
            ("sh -c \"echo hi\"", &["sh", "-c", "echo hi"]),
            (
                "sh -c 'yarn lint --quiet'",
                &["sh", "-c", "yarn lint --quiet"],
            ),
            ("a\\ b", &["a b"]),
            ("\\\nxa", &["\nxa"]),
            ("\"a\\\"b\"", &["a\"b"]),
            ("'a\\b'", &["a\\b"]),
            ("\"a\\q\"", &["a\\q"]),
            ("\"a$b\"", &["a$b"]),
            ("\"a\\$b\"", &["a\\$b"]),
            ("\"a\\\nb\"", &["a\\\nb"]),
            ("a\\\nb", &["a\nb"]),
            ("a#b", &["a#b"]),
            ("#x", &["#x"]),
            ("a\nb", &["a", "b"]),
            ("a\u{000b}b", &["a\u{000b}b"]),
            ("a'b'c", &["abc"]),
            ("a\"b\"c", &["abc"]),
            ("\"a\"b", &["ab"]),
            ("\\a", &["a"]),
            ("a\\'b", &["a'b"]),
        ];
        for (input, expected) in ok_cases {
            match spec_command(input, "where") {
                Ok(parts) => assert_eq!(parts, strings(expected)),
                Err(err) => panic!("{input:?}: {err}"),
            }
        }
        let err_cases: &[(&str, &str)] = &[
            ("", "must be a non-empty command"),
            ("   ", "must be a non-empty command"),
            ("\"\"", "must be a non-empty string"),
            ("''", "must be a non-empty string"),
            ("a\\", "No escaped character"),
            ("\"a", "No closing quotation"),
            ("'a", "No closing quotation"),
            ("sh -c '   '", "must be a non-empty string"),
        ];
        for (input, expected) in err_cases {
            let message = match spec_command(input, "where") {
                Ok(_) => panic!("expected an error for {input:?}"),
                Err(err) => err.to_string(),
            };
            assert!(
                message.contains(expected),
                "{message:?} contains {expected:?}"
            );
        }
        match shlex_split("\\\n a") {
            Ok(parts) => assert_eq!(parts, strings(&["\n", "a"])),
            Err(reason) => panic!("{reason}"),
        }
    }

    #[test]
    fn github_issue_reference_names_canonical_issue_urls() {
        for (url, expected) in [
            ("https://github.com/acme/widgets/issues/1", "acme/widgets#1"),
            (
                "https://github.com/Acme-Co/my.repo_v2/issues/420",
                "Acme-Co/my.repo_v2#420",
            ),
            ("https://github.com/a/.github/issues/9", "a/.github#9"),
        ] {
            match github_issue_reference(url) {
                Ok(reference) => assert_eq!(reference, expected),
                Err(err) => panic!("{url:?}: {err}"),
            }
        }
    }

    #[test]
    fn github_issue_reference_rejects_everything_else() {
        for url in [
            "",
            "http://github.com/acme/widgets/issues/1",
            "https://GITHUB.COM/acme/widgets/issues/1",
            "https://gitlab.com/acme/widgets/issues/1",
            "https://github.com/acme/widgets/pull/1",
            "https://github.com/acme/widgets/issues/0",
            "https://github.com/acme/widgets/issues/01",
            "https://github.com/acme/widgets/issues/-1",
            "https://github.com/acme/widgets/issues/1/",
            "https://github.com/acme/widgets/issues/1#issuecomment-2",
            "https://github.com/acme/widgets/issues/1?foo=1",
            "https://github.com/-acme/widgets/issues/1",
            "https://github.com/acme/widgets.git/issues/1",
            "https://github.com/acme/a..b/issues/1",
            "https://github.com/acme/widgets./issues/1",
            "https://user:pass@github.com/acme/widgets/issues/1",
            "https://github.com/acme/widgets/issues/1\n",
        ] {
            assert!(github_issue_reference(url).is_err(), "{url:?} was accepted");
        }
    }

    #[test]
    fn load_work_item_spec_reports_unreadable_file() {
        let message = match load_work_item_spec(Path::new("missing-spec-for-test.md"), None) {
            Ok(_) => panic!("expected an error"),
            Err(err) => err.to_string(),
        };
        assert!(message.contains("cannot read spec"), "{message:?}");
    }

    #[test]
    fn load_spec_and_repo_falls_back_to_the_repo_default_base() {
        use crate::config::test_support::{
            EnvGuard, RFC_REPO_TOML, lock_env, make_dir, replace_line, temp_root, toml_string,
            write_file,
        };
        let _guard = lock_env();
        let mut env = EnvGuard::new();
        env.remove("HSTACK_HOME");
        let (_dir, root) = temp_root();
        let home = root.join("home");
        make_dir(&home, "repos");
        let repo_text = replace_line(
            RFC_REPO_TOML,
            "default_base_branch",
            &format!("default_base_branch = {}", toml_string("release/2.0")),
        );
        write_file(&home.join("repos"), "jev-ios-bridge.toml", &repo_text);
        let spec_path = write_file(
            &root,
            "spec.md",
            &RFC_SPEC.replace("base_branch: main\n", ""),
        );
        let (spec, repo) = match load_spec_and_repo(&spec_path, Some(&home)) {
            Ok(value) => value,
            Err(err) => panic!("{err}"),
        };
        assert_eq!(repo.repo_id, "jev-ios-bridge");
        assert_eq!(spec.repo_id, "jev-ios-bridge");
        assert_eq!(spec.base_branch, "release/2.0");
        let direct = match load_work_item_spec(&spec_path, Some("release/2.0")) {
            Ok(spec) => spec,
            Err(err) => panic!("{err}"),
        };
        assert_eq!(spec, direct);
    }

    #[test]
    fn load_spec_and_repo_keeps_an_explicit_base() {
        use crate::config::test_support::{
            EnvGuard, RFC_REPO_TOML, lock_env, make_dir, replace_line, temp_root, toml_string,
            write_file,
        };
        let _guard = lock_env();
        let mut env = EnvGuard::new();
        env.remove("HSTACK_HOME");
        let (_dir, root) = temp_root();
        let home = root.join("home");
        make_dir(&home, "repos");
        let repo_text = replace_line(
            RFC_REPO_TOML,
            "default_base_branch",
            &format!("default_base_branch = {}", toml_string("release/2.0")),
        );
        write_file(&home.join("repos"), "jev-ios-bridge.toml", &repo_text);
        let spec_path = write_file(&root, "spec.md", RFC_SPEC);
        let spec = match load_spec_and_repo(&spec_path, Some(&home)) {
            Ok((spec, _)) => spec,
            Err(err) => panic!("{err}"),
        };
        assert_eq!(spec.base_branch, "main");
    }

    #[test]
    fn load_spec_and_repo_needs_the_repo_config() {
        use crate::config::test_support::{EnvGuard, lock_env, temp_root, write_file};
        let _guard = lock_env();
        let mut env = EnvGuard::new();
        env.remove("HSTACK_HOME");
        let (_dir, root) = temp_root();
        let spec_path = write_file(&root, "spec.md", RFC_SPEC);
        let message = match load_spec_and_repo(&spec_path, Some(&root.join("empty-home"))) {
            Ok(_) => panic!("expected an error"),
            Err(err) => err.to_string(),
        };
        assert!(message.contains("cannot read repo config"), "{message:?}");
    }
}
