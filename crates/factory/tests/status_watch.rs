#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use hstack_factory::config::resolve_home;
use hstack_factory::store::Ledger;
use hstack_factory::types::{CommitId, RunId, RunRecord, RunState, Timestamp, Vendor};

fn home_with_run() -> (tempfile::TempDir, std::path::PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("home");
    let ledger = Ledger::new(resolve_home(&path));
    let created = "2026-12-18T10:00:00.000000+00:00"
        .parse::<Timestamp>()
        .unwrap();
    let run = RunRecord {
        run_id: "live0001".parse::<RunId>().unwrap(),
        work_item_id: "wi-1".parse().unwrap(),
        repo_id: "widgets".parse().unwrap(),
        spec_path: "/specs/wi-1.md".to_owned(),
        spec_sha256: "c".repeat(64),
        base_branch: "main".to_owned(),
        base_sha: "a".repeat(40).parse::<CommitId>().unwrap(),
        branch_name: "hstack/wi-1-live0001".to_owned(),
        clone_path: "/home/.hstack/work/live0001".to_owned(),
        head_sha: None,
        builder_vendor: Vendor::Anthropic,
        verifier_vendor: Vendor::Google,
        state: RunState::Executing,
        block_reason: None,
        pending_action: None,
        fix_rounds_used: 0,
        override_sha: None,
        pr_number: None,
        pr_url: None,
        created_at: created.clone(),
        updated_at: created,
        allow_same_vendor_verifier: false,
        progress: None,
    };
    ledger.create_run(&run).unwrap();
    (folder, path)
}

#[test]
fn ctrl_c_ends_a_real_watch_with_no_traceback() {
    let (_folder, home) = home_with_run();
    let mut child = Command::new(env!("CARGO_BIN_EXE_hstack"))
        .args(["--home", home.to_str().unwrap(), "status", "--watch"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(line.contains("active runs at"), "{line}");
    let pid = child.id().to_string();
    let status = Command::new("kill").args(["-INT", &pid]).status().unwrap();
    assert!(status.success());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
}

fn start(home: &Path, args: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_hstack"))
        .arg("--home")
        .arg(home)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn end_with(mut child: Child, signal: &str) -> Option<i32> {
    let pid = child.id().to_string();
    let sent = Command::new("kill").args([signal, &pid]).status().unwrap();
    assert!(sent.success());
    let limit = Instant::now() + Duration::from_secs(10);
    while Instant::now() < limit {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    panic!("{signal} does not end an hstack that nobody reads");
}

#[test]
fn a_signal_ends_a_status_that_nobody_reads() {
    let (_folder, home) = home_with_run();
    let ledger = Ledger::new(resolve_home(&home));
    for number in 0..500 {
        let mut run = another_run(&format!("r{number:07}"));
        run.work_item_id = "long-".repeat(30).trim_end_matches('-').parse().unwrap();
        ledger.create_run(&run).unwrap();
    }
    let cases = [
        (&["status", "--watch"][..], "-INT", 0),
        (&["status", "--watch"], "-TERM", 143),
        (&["status"], "-INT", 130),
        (&["status"], "-HUP", 129),
        (&["mcp"], "-INT", 0),
    ];
    let started = cases.map(|(args, ..)| start(&home, args));
    // Until then each has filled its pipe, or waits for its input.
    std::thread::sleep(Duration::from_secs(1));
    for ((args, signal, code), child) in cases.into_iter().zip(started) {
        assert_eq!(end_with(child, signal), Some(code), "{args:?} {signal}");
    }
}

#[test]
fn status_and_mcp_work_through_the_binary() {
    let (_folder, home) = home_with_run();
    let home = home.to_str().unwrap();
    let listed = Command::new(env!("CARGO_BIN_EXE_hstack"))
        .args(["--home", home, "status"])
        .output()
        .unwrap();
    assert_eq!(listed.status.code(), Some(0));
    let stdout = String::from_utf8(listed.stdout).unwrap();
    assert!(stdout.starts_with("RUN "), "{stdout}");
    assert!(stdout.contains("live0001"), "{stdout}");

    let mut child = Command::new(env!("CARGO_BIN_EXE_hstack"))
        .args(["--home", home, "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"board\",\"arguments\":{}}}\n",
        )
        .unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let reply: serde_json::Value =
        serde_json::from_slice(output.stdout.split(|byte| *byte == b'\n').next().unwrap()).unwrap();
    assert_eq!(reply["id"], 1);
    assert_eq!(
        reply["result"]["structuredContent"]["runs"][0]["run_id"],
        "live0001"
    );
}

fn another_run(run_id: &str) -> RunRecord {
    let created = "2026-12-18T10:00:00.000000+00:00"
        .parse::<Timestamp>()
        .unwrap();
    RunRecord {
        run_id: run_id.parse().unwrap(),
        work_item_id: "wi-1".parse().unwrap(),
        repo_id: "widgets".parse().unwrap(),
        spec_path: "/specs/wi-1.md".to_owned(),
        spec_sha256: "c".repeat(64),
        base_branch: "main".to_owned(),
        base_sha: "a".repeat(40).parse::<CommitId>().unwrap(),
        branch_name: format!("hstack/wi-1-{run_id}"),
        clone_path: format!("/home/.hstack/work/{run_id}"),
        head_sha: None,
        builder_vendor: Vendor::Anthropic,
        verifier_vendor: Vendor::Google,
        state: RunState::Intake,
        block_reason: None,
        pending_action: None,
        fix_rounds_used: 0,
        override_sha: None,
        pr_number: None,
        pr_url: None,
        created_at: created.clone(),
        updated_at: created,
        allow_same_vendor_verifier: false,
        progress: None,
    }
}

#[test]
fn mcp_sees_a_ledger_that_grows_while_it_runs() {
    let (_folder, home) = home_with_run();
    let mut child = Command::new(env!("CARGO_BIN_EXE_hstack"))
        .args(["--home", home.to_str().unwrap(), "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let request = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"board\",\"arguments\":{}}}\n";
    let mut line = String::new();
    stdin.write_all(request).unwrap();
    stdin.flush().unwrap();
    reader.read_line(&mut line).unwrap();
    let first: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        first["result"]["structuredContent"]["runs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    Ledger::new(resolve_home(&home))
        .create_run(&another_run("late0001"))
        .unwrap();
    line.clear();
    stdin.write_all(request).unwrap();
    stdin.flush().unwrap();
    reader.read_line(&mut line).unwrap();
    let second: serde_json::Value = serde_json::from_str(&line).unwrap();
    let ids: Vec<&str> = second["result"]["structuredContent"]["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["run_id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"late0001"), "{ids:?}");
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
}

#[test]
fn mcp_waits_for_a_client_that_reads_late() {
    const REQUESTS: usize = 3;
    let (_folder, home) = home_with_run();
    let ledger = Ledger::new(resolve_home(&home));
    for number in 0..200 {
        ledger
            .create_run(&another_run(&format!("many{number:04}")))
            .unwrap();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_hstack"))
        .args(["--home", home.to_str().unwrap(), "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let request = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"board\",\"arguments\":{}}}\n";
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(&request.repeat(REQUESTS)).unwrap();
    drop(stdin);
    std::thread::sleep(Duration::from_millis(1200));
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let replies = String::from_utf8(output.stdout).unwrap();
    assert_eq!(replies.lines().count(), REQUESTS);
    for reply in replies.lines() {
        let reply: serde_json::Value = serde_json::from_str(reply).unwrap();
        let runs = &reply["result"]["structuredContent"]["runs"];
        assert_eq!(runs.as_array().unwrap().len(), 201);
    }
}
