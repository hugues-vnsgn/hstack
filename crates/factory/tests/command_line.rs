//! The built `hstack` program at its command line.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::{Command, Output};

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hstack"))
        .args(args)
        .env("HOME", home)
        .env_remove("HSTACK_HOME")
        .output()
        .unwrap()
}

#[test]
fn version_prints_the_package_version() {
    let folder = tempfile::tempdir().unwrap();
    let done = run(folder.path(), &["--version"]);
    assert_eq!(done.status.code(), Some(0));
    assert_eq!(done.stderr, b"");
    assert_eq!(
        String::from_utf8(done.stdout).unwrap(),
        format!("hstack {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn invalid_arguments_exit_two() {
    let folder = tempfile::tempdir().unwrap();
    let long_sha = "a".repeat(40);
    let long_issue = format!("1{}", "0".repeat(10));
    let cases: Vec<Vec<&str>> = vec![
        vec![],
        vec!["auto-merge", "run1"],
        vec!["init-repo", "widgets"],
        vec!["run"],
        vec!["status", "../escape"],
        vec!["status", "a/b"],
        vec!["publish", "run1"],
        vec!["publish", "run1", "--sha", "abc123"],
        vec!["publish", "../escape", "--sha", &long_sha],
        vec!["doctor", "--repo", "../escape"],
        vec!["resume"],
        vec!["resume", "../escape"],
        vec!["override-verifier", "run1"],
        vec!["override-verifier", "run1", "--sha", &long_sha],
        vec![
            "override-verifier",
            "run1",
            "--sha",
            "short",
            "--reason",
            "ok",
        ],
        vec![
            "override-verifier",
            "run1",
            "--sha",
            &long_sha,
            "--reason",
            "   ",
        ],
        vec![
            "override-verifier",
            "run1",
            "--sha",
            &long_sha,
            "--reason",
            "a\nb",
        ],
        vec!["close"],
        vec!["close", "run1"],
        vec!["close", "../escape", "--reason", "ok"],
        vec!["close", "run1", "--reason", "   "],
        vec!["close", "run1", "--reason", "a\nb"],
        vec!["merge", "run1"],
        vec!["merge", "run1", "--sha", "abc123"],
        vec!["merge", "../escape", "--sha", &long_sha],
        vec!["ingest"],
        vec!["ingest", "gitlab", "widgets", "1"],
        vec!["ingest", "gh"],
        vec!["ingest", "gh", "widgets"],
        vec!["ingest", "gh", "../escape", "1"],
        vec!["ingest", "gh", "widgets", "0"],
        vec!["ingest", "gh", "widgets", "-1"],
        vec!["ingest", "gh", "widgets", "01"],
        vec!["ingest", "gh", "widgets", "abc"],
        vec!["ingest", "gh", "widgets", &long_issue],
        vec!["status", "--bogus"],
        vec!["status", "--json", "--watch"],
        vec!["status", "run1", "--watch"],
    ];
    for argv in cases {
        let home = folder.path().join("home");
        let mut args = argv.clone();
        if !argv.is_empty() {
            args.extend(["--home", home.to_str().unwrap()]);
        }
        let done = run(folder.path(), &args);
        assert_eq!(done.status.code(), Some(2), "{argv:?}");
        let said = String::from_utf8(done.stderr).unwrap().to_ascii_lowercase();
        assert!(
            said.contains("error:") || said.contains("usage: hstack"),
            "{argv:?}: {said}"
        );
        assert!(!home.join("runs").exists(), "{argv:?}");
        assert!(!home.join("ledger.db").exists(), "{argv:?}");
    }
}

#[test]
fn help_exits_zero() {
    let folder = tempfile::tempdir().unwrap();
    let done = run(folder.path(), &["--help"]);
    assert_eq!(done.status.code(), Some(0));
    assert_eq!(done.stderr, b"");
    let said = String::from_utf8(done.stdout).unwrap();
    let lower = said.to_ascii_lowercase();
    assert!(lower.contains("usage: hstack"), "{said}");
    assert!(said.contains("Commands:"), "{said}");
}

#[test]
fn lists_the_exact_eleven_commands() {
    let folder = tempfile::tempdir().unwrap();
    let done = run(folder.path(), &["--help"]);
    assert_eq!(done.status.code(), Some(0));
    let said = String::from_utf8(done.stdout).unwrap();
    let mut in_commands = false;
    let mut commands = Vec::new();
    for line in said.lines() {
        if line == "Commands:" {
            in_commands = true;
            continue;
        }
        if !in_commands {
            continue;
        }
        if line.is_empty() {
            break;
        }
        let rest = line
            .strip_prefix("  ")
            .unwrap_or_else(|| panic!("{line:?}"));
        let name = rest
            .split_whitespace()
            .next()
            .unwrap_or_else(|| panic!("{line:?}"));
        // clap adds a `help` subcommand of its own; Python's parser has none.
        if name != "help" {
            commands.push(name);
        }
    }
    assert_eq!(
        commands,
        [
            "run",
            "status",
            "publish",
            "doctor",
            "resume",
            "override-verifier",
            "merge",
            "close",
            "ingest",
            "mcp",
            "check-holdout",
        ]
    );
}
