use std::fs;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::config::holdout::{load_holdout_set_at, relative_name};
use crate::config::repo::checked_folder_with_home;
use crate::config::{
    hstack_home, load_repo_config, parse_work_item_spec, resolve_home, resolve_repo_config,
};
use crate::gates::repo_path_matches;
use crate::os::testing::{another_hstack, make_link, no_text};
use crate::types::{HstackHome, Language, Playbook, RepoPath, Slug, ToolDir};

fn slug(text: &str) -> Slug {
    text.parse().expect("a slug")
}

fn canonical_tempdir() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = folder.path().canonicalize().expect("a canonical path");
    (folder, path)
}

fn write(file: &Path, text: &str) {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).expect("a folder");
    }
    fs::write(file, text).expect("a file");
}

fn assert_no_eight_piece(file_text: &str, shown: &str) {
    let chars: Vec<char> = file_text.chars().collect();
    for window in chars.windows(8) {
        let piece: String = window.iter().collect();
        assert!(!shown.contains(&piece), "leaked {piece:?} in {shown}");
    }
}

#[test]
fn broken_toml_errors_do_not_leak_file_text() {
    let (_folder, root) = canonical_tempdir();
    let home = root.join("home");
    let repo = home.join("holdouts").join("widgets").join("shout");
    fs::create_dir_all(repo.join("files")).expect("holdout folders");
    write(&repo.join("files").join("a.sh"), "x\n");
    let marker = "SECRET-MANIFEST-LINE-9f2a";
    let manifest = format!("files = [\"a.sh\"]\ncommands = [[\"sh\", \"{marker}\"\n");
    write(&repo.join("holdout.toml"), &manifest);
    let error = load_holdout_set_at(
        &HstackHome::new(home.clone()),
        &home,
        &slug("widgets"),
        &slug("shout"),
    )
    .expect_err("broken manifest is refused");
    let message = error.to_string();
    let debug = format!("{error:?}");
    assert!(
        !message.contains(marker),
        "message leaked manifest: {message}"
    );
    assert!(!debug.contains(marker), "Debug leaked manifest: {debug}");
    assert_no_eight_piece(&manifest, &message);
    assert_no_eight_piece(&manifest, &debug);

    let repo_marker = "SECRET-REPO-LINE-7c3b";
    let config_path = root.join("widgets.toml");
    let repo_text = format!("repo_id = \"{repo_marker}\n");
    write(&config_path, &repo_text);
    let error = load_repo_config(&config_path, &HstackHome::new(home))
        .expect_err("broken repo config is refused");
    let message = error.to_string();
    let debug = format!("{error:?}");
    assert!(
        !message.contains(repo_marker),
        "message leaked repo config: {message}"
    );
    assert!(
        !debug.contains(repo_marker),
        "Debug leaked repo config: {debug}"
    );
    assert_no_eight_piece(&repo_text, &message);
    assert_no_eight_piece(&repo_text, &debug);
}

#[test]
fn toml_error_columns_count_characters() {
    let error = super::parse_toml("x = \"é\" = 1\n").expect_err("broken TOML");
    assert!(
        error.contains("(at line 1, column 9)"),
        "column counts characters: {error}"
    );
}

#[test]
fn toml_error_does_not_echo_a_long_key() {
    let text = "SECRET-KEY-12345678 = 1\nSECRET-KEY-12345678 = 2\n";
    let error = super::parse_toml(text).expect_err("duplicate key");
    for piece in text.chars().collect::<Vec<_>>().windows(8) {
        let piece: String = piece.iter().collect();
        assert!(!error.contains(&piece), "error leaked {piece:?}: {error}");
    }
}

#[test]
fn home_expansion_uses_the_system_user_and_named_users() {
    let name = crate::os::user::name().expect("the current user has a name");
    let named = PathBuf::from(format!("~{name}/a/./b"));
    let expected = crate::os::user::expand_home(&named).expect("the current user has a home");
    assert_eq!(
        hstack_home(Some(&named)).expect("expands the user"),
        expected
    );
    let unknown = PathBuf::from("~no-such-user-u5d-9f3a/hs");
    assert!(hstack_home(Some(&unknown)).is_err());
}

#[test]
#[ignore = "another test starts it as a process of its own"]
fn says_home_without_home() {
    if let Some(file) = std::env::var_os("U5D_HOME_FILE") {
        let said = match hstack_home(None) {
            Ok(path) => format!("ok {}", path.display()),
            Err(error) => format!("err {error}"),
        };
        fs::write(file, said).expect("write the outcome");
    }
}

#[test]
fn an_unset_home_does_not_panic() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let file = folder.path().join("said");
    let mut child = another_hstack(module_path!(), "says_home_without_home");
    child
        .env_remove("HOME")
        .env_remove("HSTACK_HOME")
        .env("U5D_HOME_FILE", &file);
    let status = child.status().expect("the child test starts");
    assert!(status.success(), "the child test did not panic");
    let said = fs::read_to_string(&file).expect("the child wrote its outcome");
    assert!(said.starts_with("ok "), "{said}");
    assert!(said.ends_with("/.hstack"), "{said}");
}

#[test]
fn non_utf8_hstack_home_is_kept() {
    let (_folder, root) = canonical_tempdir();
    make_link(Path::new(&no_text("bad?")), &root.join("link"));
    let target = fs::read_link(root.join("link")).expect("the link target");
    assert!(target.to_str().is_none());
    assert_eq!(
        super::hstack_home_with(None, Some(target.as_os_str())).expect("keeps non-UTF-8 bytes"),
        PathBuf::from(&target)
    );
}

#[test]
fn non_utf8_file_in_files_is_refused_even_when_a_lossy_name_is_named() {
    let (_folder, root) = canonical_tempdir();
    make_link(Path::new(&no_text("bad?")), &root.join("link"));
    let target = fs::read_link(root.join("link")).expect("the link target");
    let name = relative_name(target.as_os_str());
    assert_ne!(name, "bad\u{fffd}");
    assert!(name.starts_with('\0'));

    let home = root.join("home");
    let repo = home.join("holdouts").join("widgets").join("shout");
    fs::create_dir_all(repo.join("files")).expect("holdout folders");
    write(
        &repo.join("holdout.toml"),
        "files = [\"a\u{fffd}.sh\"]\ncommands = [[\"sh\", \"a.sh\"]]\n",
    );
    // macOS refuses such a name.
    let is_made = fs::write(repo.join("files").join(no_text("a?.sh")), "x").is_ok();
    if is_made {
        let error = load_holdout_set_at(
            &HstackHome::new(home.clone()),
            &home,
            &slug("widgets"),
            &slug("shout"),
        )
        .expect_err("a non-UTF-8 file name is not the lossy name");
        assert!(
            error
                .to_string()
                .contains("files/ holds 1 file(s); it must hold exactly the 1 the manifest names"),
            "{error}"
        );
    }
}

#[test]
fn files_link_that_leads_nowhere_or_to_a_file_has_pythons_words() {
    let (_folder, root) = canonical_tempdir();
    let home = root.join("home");
    for (name, target_kind, expected_reason) in [
        ("dangling", "missing", "No such file or directory"),
        ("tofile", "file", "Not a directory"),
    ] {
        let repo = home.join("holdouts").join("widgets").join(name);
        fs::create_dir_all(&repo).expect("holdout folder");
        write(
            &repo.join("holdout.toml"),
            "files = [\"a.sh\"]\ncommands = [[\"sh\", \"a.sh\"]]\n",
        );
        let target = root.join(format!("{name}-target"));
        if target_kind == "file" {
            write(&target, "x\n");
        }
        make_link(&target, &repo.join("files"));
        let error = load_holdout_set_at(
            &HstackHome::new(home.clone()),
            &home,
            &slug("widgets"),
            &slug(name),
        )
        .expect_err("a linked files entry is refused");
        let expected = format!(
            "holdout set {} at {}: cannot read: {expected_reason}",
            crate::pystr::repr(name),
            repo.display()
        );
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn a_private_place_in_another_case_is_refused() {
    let (_folder, root) = canonical_tempdir();
    let owner = root.join("owner");
    fs::create_dir_all(owner.join(".ssh")).expect("private folder");
    if fs::metadata(owner.join(".SSH")).is_err() {
        return;
    }
    let folder = owner.join(".SSH");
    let error = checked_folder_with_home(
        &toml::Value::String(folder.to_string_lossy().into_owned()),
        "read_only_dirs[0]",
        &root.join("repo"),
        &root.join("data").join("hstack"),
        &owner,
    )
    .expect_err("another case is the same folder");
    assert!(error.contains("must not hold or lie in"), "{error}");
}

#[test]
fn a_read_only_dir_may_not_reach_a_private_place_that_is_a_symlink() {
    let (_folder, root) = canonical_tempdir();
    let owner = root.join("owner");
    fs::create_dir_all(&owner).expect("owner home");
    let keys = root.join("dotfiles").join("ssh");
    fs::create_dir_all(keys.join("sub")).expect("private target");
    make_link(&keys, &owner.join(".ssh"));
    for folder in [
        keys.clone(),
        keys.parent().expect("parent").to_path_buf(),
        keys.join("sub"),
    ] {
        let error = checked_folder_with_home(
            &toml::Value::String(folder.to_string_lossy().into_owned()),
            "read_only_dirs[0]",
            &root.join("repo"),
            &root.join("data").join("hstack"),
            &owner,
        )
        .expect_err("a read only dir may not reach a private symlink");
        assert!(error.contains("must not hold or lie in"), "{error}");
    }
}

#[test]
#[ignore = "another test starts it as a process of its own"]
fn says_resolve_with_hstack_home() {
    if let Some(file) = std::env::var_os("U5D_RESOLVE_FILE") {
        let said = match hstack_home(None) {
            Ok(home) => match resolve_repo_config(&slug("widgets"), &HstackHome::new(home)) {
                Ok(config) => format!("ok {}", config.repo_id.as_str()),
                Err(error) => format!("err {error}"),
            },
            Err(error) => format!("err {error}"),
        };
        fs::write(file, said).expect("write the outcome");
    }
}

#[test]
fn resolve_repo_config_uses_hstack_home_env() {
    let (_folder, root) = canonical_tempdir();
    let quote = |path: PathBuf| serde_json::to_string(&path.to_string_lossy()).expect("quoted");
    let config = format!(
        "repo_id = \"widgets\"\nrepo_path = {}\ndefault_base_branch = \"main\"\n\
forge_account = \"octo\"\ntoolchain_path = {}\n\n\
[drivers]\nbuilder_driver = \"claude\"\nbuilder_model = \"claude-opus-5-5\"\n\
builder_effort = \"high\"\nverifier_driver = \"agy\"\nverifier_model = \"gemini-4-neon\"\n\
verifier_effort = \"high\"\n\n[budgets]\nmax_fix_rounds = 2\nmax_builder_turns = 30\n\
max_builder_budget_usd = 5.0\nmax_worker_timeout_s = 600\n\n[setup]\n\
deps_cache_dir = {}\nlockfiles = [\"package-lock.json\"]\ninstall_commands = [[\"npm\", \"ci\"]]\n\n\
[verification]\ntier1_commands = [[\"npm\", \"test\"]]\nprotected_paths = []\n\
protected_existing_paths = []\nprotected_package_json_keys = []\nsandbox_allow = []\n",
        quote(root.join("repo")),
        quote("/opt/tools/bin".into()),
        quote(root.join("deps")),
    );
    write(&root.join("repos").join("widgets.toml"), &config);
    let file = root.join("said");
    let mut child = another_hstack(module_path!(), "says_resolve_with_hstack_home");
    child
        .env("HSTACK_HOME", &root)
        .env("U5D_RESOLVE_FILE", &file);
    let status = child.status().expect("the child test starts");
    assert!(status.success(), "the child test did not panic");
    assert_eq!(fs::read_to_string(file).expect("outcome"), "ok widgets");
}

#[test]
fn hstack_home_given_and_resolve_home_follow_the_path_rules() {
    let (_folder, root) = canonical_tempdir();
    assert_eq!(
        hstack_home(Some(Path::new("./a/./b"))).expect("normalizes"),
        PathBuf::from("a").join("b")
    );
    let real = root.join("real");
    fs::create_dir_all(&real).expect("real folder");
    let link = root.join("link");
    make_link(&real, &link);
    assert_eq!(resolve_home(&link).root(), crate::os::fs::resolve(&real));
}

fn repo_config_text(root: &Path, top: &str, verification: &str) -> String {
    let quote = |path: PathBuf| serde_json::to_string(&path.to_string_lossy()).expect("quoted");
    format!(
        "repo_id = \"widgets\"\nrepo_path = {}\ndefault_base_branch = \"main\"\n\
forge_account = \"octo\"\ntoolchain_path = {}\n{top}\n\
[drivers]\nbuilder_driver = \"claude\"\nbuilder_model = \"claude-opus-5-5\"\n\
builder_effort = \"high\"\nverifier_driver = \"agy\"\nverifier_model = \"gemini-4-neon\"\n\
verifier_effort = \"high\"\n\n[budgets]\nmax_fix_rounds = 2\nmax_builder_turns = 30\n\
max_builder_budget_usd = 5.0\nmax_worker_timeout_s = 600\n\n[setup]\n\
deps_cache_dir = {}\nlockfiles = [\"package-lock.json\"]\ninstall_commands = [[\"npm\", \"ci\"]]\n\n\
[verification]\ntier1_commands = [[\"npm\", \"test\"]]\nprotected_paths = []\n\
protected_existing_paths = []\nprotected_package_json_keys = []\nsandbox_allow = []\n{verification}",
        quote(root.join("repo")),
        quote(root.join("tools")),
        quote(root.join("deps")),
    )
}

fn load_config(
    root: &Path,
    top: &str,
    verification: &str,
) -> Result<crate::types::RepoConfig, String> {
    let path = root.join("widgets.toml");
    write(&path, &repo_config_text(root, top, verification));
    load_repo_config(&path, &HstackHome::new(root.join("home"))).map_err(|error| error.to_string())
}

fn quoted(path: &Path) -> String {
    serde_json::to_string(&path.to_string_lossy()).expect("quoted")
}

#[test]
fn tool_dirs_is_optional_and_keeps_resolved_folders() {
    let (_folder, root) = canonical_tempdir();
    let before = load_config(&root, "", "").expect("a config without tool_dirs");
    assert!(before.tool_dirs.is_empty());
    let real = root.join("tools").join("real");
    fs::create_dir_all(&real).expect("a tool folder");
    let link = root.join("tools").join("link");
    make_link(&real, &link);
    let config = load_config(&root, &format!("tool_dirs = [{}]", quoted(&link)), "")
        .expect("tool_dirs is read");
    let kept = [ToolDir {
        folder: crate::os::fs::resolve(&real),
        name_in_home: None,
    }];
    assert_eq!(config.tool_dirs, kept);
    let empty = load_config(&root, "tool_dirs = []", "").expect("an empty tool_dirs");
    assert!(empty.tool_dirs.is_empty());
}

#[test]
fn a_tool_folder_keeps_the_name_that_the_config_gives_it_below_the_home_folder() {
    let (_folder, root) = canonical_tempdir();
    let (home, link) = (root.join("home"), root.join("link"));
    fs::create_dir(&home).expect("a home folder");
    make_link(&home, &link);
    let name = |path: PathBuf, home: &Path| super::repo::name_in_home(&path, home);
    let rustup = Some(PathBuf::from("dev/.rustup"));
    assert_eq!(name(home.join("dev/.rustup"), &home), rustup);
    // `~` stands for the name of the home folder, and a user can write its real path too.
    assert_eq!(name(link.join("dev/.rustup"), &link), rustup);
    assert_eq!(name(home.join("dev/.rustup"), &link), rustup);
    assert_eq!(name(root.join("home-2/.rustup"), &home), None);
}

#[test]
fn tool_dirs_refuses_bad_entries_duplicates_and_nesting() {
    let (_folder, root) = canonical_tempdir();
    let tools = root.join("tools");
    let first = tools.join("first");
    let second = tools.join("second");
    let inside = first.join("inside");
    let missing = tools.join("missing");
    for folder in [&first, &second, &inside] {
        fs::create_dir_all(folder).expect("a tool folder");
    }
    let link = tools.join("first-link");
    make_link(&first, &link);
    let list = |paths: &[&Path]| {
        let shown: Vec<String> = paths.iter().map(|path| quoted(path)).collect();
        format!("tool_dirs = [{}]", shown.join(", "))
    };
    let relative = Path::new("relative");
    let accepted = load_config(&root, &list(&[&first, &second]), "")
        .expect("two separate folders are accepted");
    let kept: Vec<PathBuf> = accepted
        .tool_dirs
        .into_iter()
        .map(|dir| dir.folder)
        .collect();
    assert_eq!(
        kept,
        [
            crate::os::fs::resolve(&first),
            crate::os::fs::resolve(&second)
        ]
    );
    for (top, expected) in [
        ("tool_dirs = \"x\"".to_owned(), "tool_dirs must be a list"),
        (list(&[relative]), "tool_dirs[0] must be an absolute path"),
        (
            list(&[&missing]),
            "tool_dirs[0] must be an existing folder, not a glob",
        ),
        (
            list(&[&first, &first]),
            "tool_dirs[1] must not repeat another folder of the list",
        ),
        (
            list(&[&first, &link]),
            "tool_dirs[1] must not repeat another folder of the list",
        ),
        (
            list(&[&first, &inside]),
            "tool_dirs[1] must not lie inside or hold another folder of the list",
        ),
        (
            list(&[&inside, &first]),
            "tool_dirs[1] must not lie inside or hold another folder of the list",
        ),
    ] {
        let error = load_config(&root, &top, "").expect_err(expected);
        assert!(error.contains(expected), "{error:?} lacks {expected:?}");
    }
}

#[test]
fn tool_dirs_refuse_new_private_places_and_their_links() {
    let (_folder, root) = canonical_tempdir();
    let owner = root.join("owner");
    for relative in [
        ".cargo/bin",
        ".cargo/registry/src",
        ".local/share/mise",
        ".nvm/versions",
        ".rustup/toolchains",
    ] {
        fs::create_dir_all(owner.join(relative)).expect("a tool folder");
    }
    fs::create_dir_all(owner.join(".docker")).expect("a private folder");
    let repo = root.join("repo");
    let hstack_home = root.join("data").join("hstack");
    let check = |folder: &Path, where_: &str| {
        checked_folder_with_home(
            &toml::Value::String(folder.to_string_lossy().into_owned()),
            where_,
            &repo,
            &hstack_home,
            &owner,
        )
    };
    for allowed in [
        ".cargo/bin",
        ".cargo/registry/src",
        ".local/share/mise",
        ".nvm/versions",
        ".rustup/toolchains",
    ] {
        let folder = owner.join(allowed);
        assert_eq!(check(&folder, "tool_dirs[0]"), Ok(folder.clone()));
    }
    for refused in [".cargo", ".local", ".local/share"] {
        let error = check(&owner.join(refused), "tool_dirs[0]")
            .expect_err("a parent of a missing private place is refused");
        assert!(error.contains("must not hold or lie in"), "{error}");
    }
    let link = root.join("innocent");
    make_link(&owner.join(".docker"), &link);
    let error = check(&link, "tool_dirs[0]").expect_err("a link to a private place is refused");
    assert!(error.contains("must not hold or lie in"), "{error}");
}

#[test]
fn test_paths_have_their_default_patterns_and_each_one_matches_its_own_paths() {
    let (_folder, root) = canonical_tempdir();
    let config = load_config(&root, "", "").expect("the old config is accepted");
    assert!(config.skills.is_none());
    assert_eq!(
        config.verification.test_paths,
        [
            "**/tests/**",
            "**/test/**",
            "**/__tests__/**",
            "**/spec/**",
            "**/*.test.*",
            "**/*_test.*",
            "**/*.spec.*",
            "**/test_*.*",
            "**/*Test.*",
            "**/*Tests.*",
        ]
    );
    let path = |text: &str| RepoPath::new(text.as_bytes().to_vec());
    for (pattern, good, close) in [
        ("**/tests/**", "tests/login.rs", "src/tests.rs"),
        ("**/test/**", "src/test/app.rs", "src/test.rs"),
        (
            "**/__tests__/**",
            "src/__tests__/app.ts",
            "src/__tests__.ts",
        ),
        ("**/spec/**", "spec/app.rb", "src/spec.rb"),
        ("**/*.test.*", "src/app.test.ts", "src/contest.ts"),
        ("**/*_test.*", "src/app_test.rs", "src/contest.rs"),
        ("**/*.spec.*", "src/app.spec.ts", "src/inspect.ts"),
        ("**/test_*.*", "src/test_app.py", "src/latest_news.py"),
        ("**/*Test.*", "src/AppTest.java", "src/contest.rs"),
        ("**/*Tests.*", "src/AppTests.java", "src/contests.rs"),
    ] {
        let one = [pattern.to_owned()];
        assert!(
            repo_path_matches(&path(good), &one),
            "{pattern} must match {good}"
        );
        assert!(
            !repo_path_matches(&path(close), &one),
            "{pattern} must leave out {close}"
        );
    }
    for close in ["src/contest.rs", "src/latest_news.py"] {
        assert!(
            !repo_path_matches(&path(close), &config.verification.test_paths),
            "the defaults must leave out {close}"
        );
    }
}

#[test]
fn skills_and_test_paths_are_read_and_bad_values_are_refused() {
    let (_folder, root) = canonical_tempdir();
    let config = load_config(
        &root,
        "skills = [\"rust\", \"typescript\", \"kotlin\", \"swift\", \"sql\"]",
        "test_paths = [\"tests/**\", \"**/*_test.rs\"]\n",
    )
    .expect("explicit values are accepted");
    assert_eq!(
        config.skills,
        Some(vec![
            Language::Rust,
            Language::TypeScript,
            Language::Kotlin,
            Language::Swift,
            Language::Sql,
        ])
    );
    assert_eq!(config.verification.test_paths, ["tests/**", "**/*_test.rs"]);
    let config = load_config(&root, "skills = []", "").expect("no language is allowed");
    assert_eq!(config.skills, Some(Vec::new()));

    for (top, verification, expected) in [
        ("skills = [\"python\"]", "", "skills[0] must be one of"),
        (
            "skills = [\"rust\", \"rust\"]",
            "",
            "skills must not repeat a language",
        ),
        ("skills = \"rust\"", "", "skills must be a list"),
        (
            "",
            "test_paths = []\n",
            "test_paths must list at least one pattern",
        ),
        (
            "",
            "test_paths = [\".\"]\n",
            "test_paths[0] must be a repository-relative path",
        ),
        (
            "",
            "test_paths = [\" config\"]\n",
            "test_paths[0] must be a repository-relative path",
        ),
        (
            "",
            "test_paths = [\"/tests/**\"]\n",
            "test_paths[0] must be a repository-relative path",
        ),
        (
            "",
            "test_paths = \"tests/**\"\n",
            "test_paths must be a list",
        ),
    ] {
        let error = load_config(&root, top, verification).expect_err(expected);
        assert!(error.contains(expected), "{error:?} lacks {expected:?}");
        if top.starts_with("skills = [\"python\"]") {
            for word in Language::ALL.iter().map(|language| language.as_str()) {
                assert!(error.contains(word), "{error:?} lacks {word}");
            }
        }
    }
}

#[test]
fn design_defaults_to_false_and_checks_its_word_and_playbook() {
    let path = Path::new("/specs/wi-1.md");
    let spec = |front: &str| {
        format!(
            "---\nid: wi-1\nrepo: widgets\ntitle: Greet\nbase_branch: main\n{front}---\nBecause.\n"
        )
    };
    let old = parse_work_item_spec(spec("").as_bytes(), path, None).expect("old spec");
    assert!(!old.design);
    assert_eq!(old.playbook, Playbook::Feature);
    for (front, playbook, design) in [
        ("playbook: feature\ndesign: true\n", Playbook::Feature, true),
        ("design: true\nplaybook: feature\n", Playbook::Feature, true),
        (
            "design: false\nplaybook: feature\n",
            Playbook::Feature,
            false,
        ),
        (
            "playbook: bug-fix\ndesign: false\n",
            Playbook::BugFix,
            false,
        ),
        (
            "design: false\nplaybook: refactoring\n",
            Playbook::Refactoring,
            false,
        ),
        ("playbook: bug-fix\n", Playbook::BugFix, false),
        ("playbook: refactoring\n", Playbook::Refactoring, false),
    ] {
        let parsed = parse_work_item_spec(spec(front).as_bytes(), path, None)
            .unwrap_or_else(|error| panic!("{front}: {error}"));
        assert_eq!(
            (parsed.playbook, parsed.design),
            (playbook, design),
            "{front}"
        );
    }
    for playbook in ["bug-fix", "refactoring"] {
        for front in [
            format!("playbook: {playbook}\ndesign: true\n"),
            format!("design: true\nplaybook: {playbook}\n"),
        ] {
            let error = parse_work_item_spec(spec(&front).as_bytes(), path, None)
                .expect_err("design is only for a feature");
            let message = error.to_string();
            assert!(message.contains("/specs/wi-1.md:"), "{message}");
            assert!(
                message.contains(&format!(
                    "design is only for playbook feature, and this spec has playbook {playbook}"
                )),
                "{message}"
            );
        }
    }
    for word in ["yes", "TRUE", "1", ""] {
        let front = format!("design: {word}\n");
        let error = parse_work_item_spec(spec(&front).as_bytes(), path, None)
            .expect_err("a design word other than true or false is refused");
        let message = error.to_string();
        assert!(message.contains("/specs/wi-1.md:6"), "{message}");
        assert!(
            message.contains("design must be true or false"),
            "{message}"
        );
        assert!(message.contains(&format!("'{word}'")), "{message}");
    }
    let error = parse_work_item_spec(spec("design: true\ndesign: true\n").as_bytes(), path, None)
        .expect_err("design twice is refused")
        .to_string();
    assert!(error.contains("/specs/wi-1.md:7"), "{error}");
    assert!(
        error.contains("duplicate frontmatter key 'design'"),
        "{error}"
    );
}

#[test]
fn playbook_defaults_to_feature_and_a_wrong_word_names_the_place_and_choices() {
    let path = Path::new("/specs/wi-1.md");
    let spec = |playbook: &str| {
        format!(
            "---\nid: wi-1\nrepo: widgets\ntitle: Greet\nbase_branch: main\n\
{playbook}---\nBecause.\n"
        )
    };
    let old = parse_work_item_spec(spec("").as_bytes(), path, None).expect("old spec");
    assert_eq!(old.playbook, Playbook::Feature);
    for (word, expected) in [
        ("feature", Playbook::Feature),
        ("bug-fix", Playbook::BugFix),
        ("refactoring", Playbook::Refactoring),
    ] {
        let line = format!("playbook: {word}\n");
        let parsed = parse_work_item_spec(spec(&line).as_bytes(), path, None).expect("playbook");
        assert_eq!(parsed.playbook, expected);
    }
    let error = parse_work_item_spec(spec("playbook: ship-it\n").as_bytes(), path, None)
        .expect_err("an unknown playbook is refused")
        .to_string();
    assert!(error.contains("/specs/wi-1.md:6"), "{error}");
    for allowed in ["feature", "bug-fix", "refactoring"] {
        assert!(error.contains(allowed), "{error}");
    }
    assert!(error.contains("'ship-it'"), "{error}");
}
