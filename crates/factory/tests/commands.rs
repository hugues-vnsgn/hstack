//! The commands `doctor`, `close` and `check-holdout` as programs, where they need no repository.

#![allow(clippy::unwrap_used)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const TOKEN: &str = "opaque_commands_token_0123";

fn shell() -> PathBuf {
    let path = env::var_os("PATH").expect("PATH is set");
    env::split_paths(&path)
        .map(|folder| folder.join("sh"))
        .find(|file| file.is_file())
        .expect("sh is on PATH")
}

fn program(path: &Path, script: &str) {
    let text = format!("#!{}\n{script}\n", shell().display());
    fs::write(path, text).unwrap();
    let done = Command::new("chmod")
        .args(["755", &path.to_string_lossy()])
        .status()
        .unwrap();
    assert!(done.success());
}

fn site() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let home = root.join("hstack-home");
    let user = root.join("user-home");
    let toolchain = root.join("toolchain");
    for path in [
        home.join("repos"),
        user.join(".local/bin"),
        toolchain.clone(),
        root.join("tmp"),
        root.join("owner"),
    ] {
        fs::create_dir_all(path).unwrap();
    }
    program(
        &toolchain.join("claude"),
        "printf 'claude 2.1.348\\n'\nexit 0",
    );
    program(
        &toolchain.join("agy"),
        "if [ \"$1\" = \"--version\" ]; then printf 'agy 1.6.0\\n'; exit 0; fi\n\
         if [ \"$1\" = \"usage\" ]; then printf '%s\\n' \
         '{\"command\":{\"data\":{\"groups\":[{\"name\":\"Gemini Models\",\"buckets\":[{\"id\":\"weekly\",\"remaining_fraction\":1.0,\"reset_time\":\"2026-12-20T00:00:00Z\"}]},{\"name\":\"Claude and GPT models\",\"buckets\":[{\"id\":\"weekly\",\"remaining_fraction\":1.0,\"reset_time\":\"2026-12-20T00:00:00Z\"}]}]}}}'; \
         exit 0; fi\n\
         exit 2",
    );
    program(
        &toolchain.join("gh"),
        &format!(
            "if [ \"$1\" = \"auth\" ] && [ \"$2\" = \"token\" ]; then printf '%s\\n' '{TOKEN}'; exit 0; fi\n\
             exit 9"
        ),
    );
    let config = format!(
        "repo_id = \"widgets\"\n\
         repo_path = \"{}\"\n\
         default_base_branch = \"main\"\n\
         forge_account = \"octo\"\n\
         toolchain_path = \"{}\"\n\
         \n[drivers]\n\
         builder_driver = \"claude\"\n\
         builder_model = \"claude-opus-5-6\"\n\
         builder_effort = \"high\"\n\
         verifier_driver = \"agy\"\n\
         verifier_model = \"gemini-4-neon\"\n\
         verifier_effort = \"high\"\n\
         \n[budgets]\n\
         max_fix_rounds = 2\n\
         max_builder_turns = 30\n\
         max_builder_budget_usd = 5.0\n\
         max_worker_timeout_s = 120\n\
         \n[setup]\n\
         deps_cache_dir = \"{}\"\n\
         lockfiles = []\n\
         install_commands = []\n\
         \n[verification]\n\
         tier1_commands = [[\"true\"]]\n\
         protected_paths = []\n\
         protected_existing_paths = []\n\
         protected_package_json_keys = []\n\
         sandbox_allow = []\n",
        root.join("owner").display(),
        toolchain.display(),
        home.join("deps-cache").display(),
    );
    fs::write(home.join("repos/widgets.toml"), config).unwrap();
    (folder, root, home, user)
}

fn doctor(root: &Path, user: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let done = Command::new(env!("CARGO_BIN_EXE_hstack"))
        .args(args)
        .current_dir(root)
        .env("HOME", user)
        .env("TMPDIR", root.join("tmp"))
        .env("USER", "owner")
        .env_remove("HSTACK_HOME")
        .output()
        .unwrap();
    (
        done.status.code(),
        String::from_utf8(done.stdout).unwrap(),
        String::from_utf8(done.stderr).unwrap(),
    )
}

#[test]
fn doctor_command_exits_zero_when_healthy_and_one_when_failing() {
    let (_folder, root, home, user) = site();
    let home_text = home.to_string_lossy().into_owned();
    let (code, out, err) = doctor(
        &root,
        &user,
        &["--home", &home_text, "doctor", "--repo", "widgets"],
    );
    assert_eq!(
        code,
        Some(i32::from(!hstack_factory::os::cage::IS_SUPPORTED))
    );
    assert_eq!(err, "");
    if hstack_factory::os::cage::IS_SUPPORTED {
        assert!(out.contains("doctor: PASS\n"), "{out}");
        assert!(out.contains("PASS  repo:widgets"), "{out}");
        assert!(out.contains("PASS  sqlite_ledger"), "{out}");
    } else {
        assert!(out.contains("FAIL  sandbox "), "{out}");
    }

    let no_repos = root.join("no-repos");
    let (code, out, err) = doctor(
        &root,
        &user,
        &["--home", &no_repos.to_string_lossy(), "doctor"],
    );
    assert_eq!(code, Some(1));
    assert_eq!(err, "");
    assert!(out.contains("doctor: FAIL\n"), "{out}");
    assert!(out.contains("FAIL  repos"), "{out}");

    let toolchain = root.join("toolchain");
    program(
        &toolchain.join("gh"),
        "printf 'no token=hunter2secret for octo\\n' >&2\nexit 1",
    );
    let (code, out, err) = doctor(
        &root,
        &user,
        &["--home", &home_text, "doctor", "--repo", "widgets"],
    );
    assert_eq!(code, Some(1));
    assert_eq!(err, "");
    assert!(out.contains("FAIL  forge:octo"), "{out}");
    assert!(out.contains("[REDACTED]"), "{out}");
    assert!(!out.contains("hunter2secret"), "{out}");
}

/// Python looks for another folder then. `publish` needs one in the middle of its work.
#[test]
fn a_temporary_folder_that_is_gone_stops_nothing() {
    let (_folder, root, home, user) = site();
    let gone = root.join("gone");
    for (named, home) in [(&gone, &home), (&PathBuf::new(), &home), (&gone, &gone)] {
        let done = Command::new(env!("CARGO_BIN_EXE_hstack"))
            .args(["doctor", "--home", &home.to_string_lossy()])
            .current_dir(&root)
            .env("HOME", &user)
            .env("TMPDIR", named)
            .env_remove("TEMP")
            .env_remove("TMP")
            .env_remove("HSTACK_HOME")
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(done.stderr).unwrap(), "", "{named:?}");
        let said = String::from_utf8(done.stdout).unwrap();
        assert!(said.contains("PASS  sqlite_ledger"), "{said}");
        let is_caged = said.contains("PASS  sandbox_exec");
        assert_eq!(is_caged, hstack_factory::os::cage::IS_SUPPORTED, "{said}");
        // A home that is not there has no config, so nothing names the tools of this test.
        if home != &gone {
            assert!(said.contains("PASS  agy_quota:"), "{said}");
        }
    }
}
