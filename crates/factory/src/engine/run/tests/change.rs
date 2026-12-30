use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::json;

use crate::engine::run::tests::rig::{APP, GOOD, Item, Repo, Rig, SECRET, argv};
use crate::engine::run::tests::workers::{Builder, Verifier, edit};
use crate::git::testing::git;
use crate::os::testing::SHARED_TMP;
use crate::types::{GateName, RunState};

/// A formatter that takes the spaces at the end of a line away, and notes that it ran in a file of
/// its own.
const TIDY: &str = "sed 's/ *$//' src/app.txt > new && cat new > src/app.txt && rm new";

fn with_formatter(script: &str) -> Repo {
    Repo {
        format: vec![argv(&["sh", "-c", script])],
        ..Repo::default()
    }
}

#[test]
fn a_tidy_change_keeps_the_commit_of_the_builder() {
    let Some(rig) = Rig::new() else { return };
    rig.configure(&with_formatter(TIDY));
    let run = rig.run(&Builder::new().edits(edit(&[GOOD])), &Verifier::passes());
    assert_eq!(run.state, RunState::Verified);
    assert_eq!(run.head_sha, rig.attempts(&run)[0].head_sha);
    let format = rig.results(&run, GateName::Format);
    assert_eq!(format.len(), 1);
    assert_eq!(format[0].0, run.head_sha);
    assert_eq!(format[0].1["passed"], true);
    assert_eq!(format[0].1["files"], json!([]));
    assert_eq!(rig.results(&run, GateName::DiffGate).len(), 1);
}

/// What the formatter made is what every later step sees: the Diff Gate, Tier 1, the verifier and
/// the branch.
#[test]
fn a_formatted_commit_takes_the_place_of_that_of_the_builder() {
    let Some(rig) = Rig::new() else { return };
    rig.configure(&with_formatter(TIDY));
    let builder = Builder::new().edits(edit(&[(APP, "hello world   \n")]));
    let verifier = Verifier::passes();
    let run = rig.run(&builder, &verifier);
    assert_eq!(run.state, RunState::Verified);
    let head = run.head_sha.clone().unwrap();
    let built = rig.attempts(&run)[0].head_sha.clone().unwrap();
    assert_eq!(rig.git(&["rev-parse", &format!("{head}^")]), built.as_str());
    let shown = rig.git(&["show", "-s", "--format=%B", head.as_str()]);
    assert_eq!(
        shown,
        format!(
            "Format the change\n\nhStack run {}, work item wi-1, round 1.",
            run.run_id
        )
    );
    let gates = rig.results(&run, GateName::DiffGate);
    let gates: Vec<_> = gates.into_iter().map(|(sha, _)| sha.unwrap()).collect();
    assert_eq!(gates, [built, head.clone()]);
    for gate in [GateName::Format, GateName::HeadTier1, GateName::Tier3] {
        assert_eq!(rig.results(&run, gate)[0].0.as_ref(), Some(&head), "{gate}");
    }
    let branch = format!("refs/heads/{}", run.branch_name);
    assert_eq!(rig.git(&["rev-parse", &branch]), head.as_str());
    let clone = run.clone_path.as_ref();
    assert_eq!(git(clone, &["rev-parse", "HEAD"]), head.as_str());
    let brief = &verifier.briefs()[0];
    assert!(brief.contains(&format!("review of commit {head}")));
    assert!(brief.contains("+hello world\n"));
}

#[test]
fn no_formatter_runs_on_a_change_that_the_diff_gate_refuses() {
    let Some(rig) = Rig::new() else { return };
    rig.configure(&with_formatter(TIDY));
    let builder = Builder::new().edits(edit(&[("config/settings.yml", "level: 9\n")]));
    let run = rig.run(&builder, &Verifier::new());
    assert_eq!(run.state, RunState::BlockedDiffGate);
    assert_eq!(
        run.block_reason.as_deref(),
        Some("protected_path config/settings.yml: path is protected")
    );
    assert!(rig.results(&run, GateName::Format).is_empty());
    assert!(rig.results(&run, GateName::HeadTier1).is_empty());
}

#[test]
fn a_repo_without_a_formatter_has_no_format_step() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new().edits(edit(&[(APP, "hello world   \n")]));
    let run = rig.run(&builder, &Verifier::passes());
    assert_eq!(run.state, RunState::Verified);
    assert_eq!(run.head_sha, rig.attempts(&run)[0].head_sha);
    assert!(rig.results(&run, GateName::Format).is_empty());
    assert_eq!(rig.results(&run, GateName::DiffGate).len(), 1);
}

/// A tool of the owner's repo said it, so the summary can hold a secret.
#[test]
fn what_a_formatter_prints_is_kept_without_secrets() {
    let Some(rig) = Rig::new() else { return };
    let script = format!("echo 'cannot format, {SECRET}'; exit 3");
    rig.configure(&with_formatter(&script));
    let run = rig.run(&Builder::new().edits(edit(&[GOOD])), &Verifier::passes());
    assert_eq!(run.state, RunState::Verified);
    let detail = rig.details(&run, GateName::Format).remove(0);
    assert_eq!(detail["passed"], false);
    let summary = detail["summary"].as_str().unwrap();
    assert!(
        summary.starts_with(
            "the formatter failed, so the change stays as the builder left it\n- `sh -c"
        )
    );
    assert!(summary.contains("cannot format, [REDACTED]"), "{summary}");
    // The config itself holds the command.
    let config = rig.home.repo_config(&"widgets".parse().unwrap());
    assert_eq!(rig.traces(SECRET), [config]);
}

#[test]
fn a_protected_name_that_is_no_text_blocks_the_diff_gate() {
    let Some(rig) = Rig::new() else { return };
    let name = b"config/raw\xff.txt";
    let upstream = rig.upstream();
    let blob = git(&upstream, &["rev-parse", "HEAD:src/app.txt"]);
    let mut index = Command::new("git")
        .args(["update-index", "-z", "--index-info"])
        .current_dir(&upstream)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = index.stdin.take().unwrap();
    stdin
        .write_all(format!("100644 {blob}\t").as_bytes())
        .unwrap();
    stdin.write_all(name).unwrap();
    stdin.write_all(b"\0").unwrap();
    drop(stdin);
    assert!(index.wait().unwrap().success());
    git(&upstream, &["commit", "-q", "--no-verify", "-m", "add it"]);
    rig.publish_upstream();
    let builder = Builder::new().acts(|request| {
        // macOS never wrote the file, because its disk refuses the name.
        delete(request.cwd, name);
        Ok(edit(&[GOOD]).make(request))
    });
    let run = rig
        .try_run(&Item::default(), &builder, &Verifier::new())
        .unwrap();
    assert_eq!(run.state, RunState::BlockedDiffGate);
    assert_eq!(
        run.block_reason.as_deref(),
        Some("protected_path config/raw\u{fffd}.txt: path is protected")
    );
}

/// `rm` takes a name in bytes that Rust has only on some systems.
fn delete(folder: &std::path::Path, name: &[u8]) {
    let mut shell = Command::new("sh")
        .arg("-s")
        .current_dir(folder)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut script = b"rm -f '".to_vec();
    script.extend_from_slice(name);
    script.extend_from_slice(b"'\n");
    shell.stdin.take().unwrap().write_all(&script).unwrap();
    assert!(shell.wait().is_ok());
}

/// What a repo opens for its checks stays closed for its formatter, whose result is published.
#[test]
fn a_formatter_gets_none_of_what_the_checks_may_do() {
    let Some(rig) = Rig::new() else { return };
    if !crate::os::testing::on_macos() {
        crate::os::testing::not_run("a check has its own temporary folder on Linux");
        return;
    }
    let leave = format!(": > {SHARED_TMP}/hstack-rig-$$ && rm {SHARED_TMP}/hstack-rig-$$");
    rig.configure(&Repo {
        tier1: vec![argv(&["sh", "-c", &format!("{leave} && sh check.sh")])],
        sandbox_allow: &["private_tmp_write"],
        ..with_formatter(&format!(
            "if {leave}; then echo open >> src/app.txt; fi; true"
        ))
    });
    let run = rig.run(&Builder::new().edits(edit(&[GOOD])), &Verifier::passes());
    assert_eq!(run.state, RunState::Verified, "{:?}", run.block_reason);
    let format = rig.details(&run, GateName::Format);
    assert_eq!(format[0]["passed"], true);
    assert_eq!(format[0]["files"], json!([]));
}
