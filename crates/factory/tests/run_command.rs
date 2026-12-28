//! `hstack run` as a program, up to the point where it needs a repository. The scenarios show the
//! rest.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

const SPEC: &str = "---
id: wi-1
repo: widgets
title: Greet the whole world
base_branch: main
---

## Acceptance Criteria

- [ ] It greets.
";
const TOKEN: &str = concat!("ghp", "_abcdefghijklmnopqrstuvwxyz0123456789");

/// The exit code and what it printed as an error. The user's home folder and the current one are
/// `user`.
fn run(user: &Path, args: &[&str]) -> (Option<i32>, String) {
    let done = Command::new(env!("CARGO_BIN_EXE_hstack"))
        .args(args)
        .current_dir(user)
        .env("HOME", user)
        .env_remove("HSTACK_HOME")
        .output()
        .unwrap();
    assert_eq!(done.stdout, b"");
    (done.status.code(), String::from_utf8(done.stderr).unwrap())
}

fn user() -> (tempfile::TempDir, std::path::PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let user = folder.path().canonicalize().unwrap();
    fs::write(user.join("wi-1.md"), SPEC).unwrap();
    (folder, user)
}

#[test]
fn a_run_that_cannot_start_says_why_in_one_line_without_secrets() {
    let (_folder, user) = user();
    let (code, said) = run(&user, &["run", "missing.md"]);
    assert_eq!(code, Some(1));
    assert!(
        said.starts_with("hstack: ") && said.contains("cannot read spec"),
        "{said}"
    );
    assert_eq!(said.lines().count(), 1);

    let leaky = format!("token={TOKEN}/wi-1.md");
    let (code, said) = run(&user, &["run", &leaky]);
    assert_eq!(code, Some(1));
    assert!(said.contains("token=[REDACTED]"), "{said}");
    assert!(!said.contains(TOKEN), "{said}");

    // The system refuses to read a folder as a file.
    fs::create_dir_all(user.join(format!("{TOKEN}/repos/widgets.toml"))).unwrap();
    let (code, said) = run(&user, &["run", "wi-1.md", "--home", TOKEN]);
    assert_eq!(code, Some(1));
    assert!(
        said.starts_with("hstack: ") && said.contains("[REDACTED]"),
        "{said}"
    );
    assert!(!said.contains(TOKEN), "{said}");
    assert!(!user.join(".hstack").exists());
}

#[test]
fn a_run_takes_its_home_before_and_after_the_command_and_knows_the_folder_of_the_user() {
    let (_folder, user) = user();
    let config = |home: &str| user.join(home).join("repos/widgets.toml");
    for (args, home) in [
        (vec!["--home", "~/mine", "run", "wi-1.md"], "mine"),
        (vec!["run", "wi-1.md", "--home", "~/mine"], "mine"),
        (
            vec!["--home", "/nowhere", "run", "wi-1.md", "--home", "~/mine"],
            "mine",
        ),
        (vec!["run", "wi-1.md"], ".hstack"),
    ] {
        let (code, said) = run(&user, &args);
        assert_eq!(code, Some(1));
        assert!(
            said.contains(&config(home).display().to_string()),
            "{args:?}: {said}"
        );
        assert!(!user.join("~").exists());
    }
}

#[test]
fn a_message_that_nobody_can_read_does_not_change_the_exit_code() {
    let (_folder, user) = user();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let done = Command::new(env!("CARGO_BIN_EXE_hstack"))
        .args(["run", "missing.md"])
        .current_dir(&user)
        .env("HOME", &user)
        .env_remove("HSTACK_HOME")
        .stderr(writer)
        .status()
        .unwrap();
    assert_eq!(done.code(), Some(1));
}
