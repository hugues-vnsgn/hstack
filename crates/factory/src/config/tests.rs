use std::fs;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::config::holdout::{load_holdout_set_at, relative_name};
use crate::config::repo::read_only_dir_with_home;
use crate::config::{hstack_home, load_repo_config, resolve_home, resolve_repo_config};
use crate::os::testing::{another_hstack, make_link, python};
use crate::types::{HstackHome, Slug};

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

fn python_creates(script: &str, folder: &Path) {
    let status = python(script).arg(folder).status().expect("Python starts");
    assert!(status.success(), "the Python script wrote the entry");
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
    python_creates(
        "import os, sys; os.symlink(b'bad\\xff', os.path.join(sys.argv[1], 'link'))",
        &root,
    );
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
    python_creates(
        "import os, sys; os.symlink(b'bad\\xff', os.path.join(sys.argv[1], 'link'))",
        &root,
    );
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
    let status = python(
        "import os, sys; open(os.path.join(os.fsencode(sys.argv[1]), b'a\\xff.sh'), 'wb').write(b'x')",
    )
    .arg(repo.join("files"))
    .stderr(std::process::Stdio::null())
    .status()
    .expect("Python starts");
    if status.success() {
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
    let error = read_only_dir_with_home(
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
        let error = read_only_dir_with_home(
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
        quote(root.join("tools")),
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
