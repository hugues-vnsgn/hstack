//! What an owner and a chat see: `status`, `mcp` and `doctor`.

use std::fs;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use factory_scenarios::{Scenario, Spec, World, alive};
use serde_json::{Value, json};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "status_of_a_working_run",
        play: working_run,
    },
    Scenario {
        name: "status_of_a_dead_run",
        play: dead_run,
    },
    Scenario {
        name: "mcp_session",
        play: mcp_session,
    },
    Scenario {
        name: "mcp_without_a_ledger",
        play: mcp_without_a_ledger,
    },
    Scenario {
        name: "doctor_is_content",
        play: doctor_is_content,
    },
    Scenario {
        name: "doctor_finds_faults",
        play: doctor_finds_faults,
    },
];

const INTERRUPT: i32 = 2;

/// Watch the board, stop it as Ctrl-C does, and note the first picture.
fn watch(world: &mut World, label: &str) -> Result<()> {
    let watching = world.start(&["status", "--watch"])?;
    sleep(Duration::from_millis(1500));
    watching.signal(INTERRUPT)?;
    let done = watching.finish()?;
    ensure!(done.exit == 0, "status --watch ended with {}", done.exit);
    let first: Vec<&str> = done
        .stdout
        .split("active runs at ")
        .nth(1)
        .context("no picture")?
        .lines()
        .collect();
    world.notes.insert(label.into(), json!(first));
    Ok(())
}

fn working_run(world: &mut World) -> Result<()> {
    watch(world, "an empty board")?;
    world.claude(json!({"builder-1": {"tool": "Edit", "hold": true}}))?;
    let spec = world.write_spec(&Spec::default())?;
    let mut started = world.start(&["run", &spec])?;
    let held = world.wait_held(&mut started)?;
    let run = world.newest_run()?;
    // hStack writes down what the worker does with each sign of life, every ten seconds.
    let begun = Instant::now();
    loop {
        let shown = world.start(&["status", &run.id, "--json"])?.finish()?;
        let shown: Value = serde_json::from_str(&shown.stdout)?;
        // The builder comes after the worker of the design.
        if shown["attempts"][1]["last_activity"].is_string() {
            break;
        }
        let waited = begun.elapsed();
        ensure!(
            waited < Duration::from_secs(40),
            "no activity in {waited:?}"
        );
        sleep(Duration::from_millis(250));
    }
    world.expect(0, &["status"])?;
    world.expect(0, &["status", &run.id])?;
    world.expect(0, &["status", "--json"])?;
    world.expect(0, &["status", &run.id, "--json"])?;
    watch(world, "a board with a working run")?;
    held.release()?;
    let done = world.finish(started)?;
    ensure!(done.exit == 0, "the run ended with {}", done.exit);
    Ok(())
}

fn dead_run(world: &mut World) -> Result<()> {
    world.claude(json!({"builder-1": {"hold": true}}))?;
    let spec = world.write_spec(&Spec::default())?;
    let held = world.kill_in_step_after_beat(&["run", &spec])?;
    let run = world.newest_run()?;
    world.expect(0, &["status", "--json"])?;
    // The worker still runs, and its last sign of life is old.
    let beat = "SELECT heartbeat_at FROM attempts WHERE status = 'running'";
    let last = world.query(&world.ledger(), beat)?[0]["heartbeat_at"].clone();
    let set = |time: &str| {
        format!("UPDATE attempts SET heartbeat_at = '{time}' WHERE status = 'running'")
    };
    world.change_ledger(&set("2026-01-02T03:04:05.000000+00:00"))?;
    world.expect(0, &["status", "--json"])?;
    world.change_ledger(&set(last.as_str().context("no sign of life")?))?;
    held.release()?;
    held.check_stopped()?;
    ensure!(!alive(held.pid), "the worker still runs");
    world.expect(0, &["status", &run.id, "--json"])?;
    world.expect(1, &["status", "no-such-run", "--json"])?;
    watch(world, "a board with a dead run")
}

fn call(id: u64, tool: &str, arguments: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments}})
    .to_string()
}

/// Read an answer. The text of a tool holds the same JSON as `structuredContent`.
fn read(answer: &str) -> Result<Value> {
    let mut answer: Value = serde_json::from_str(answer)?;
    let whole = answer["result"]["structuredContent"].clone();
    if !whole.is_null() {
        let text = &mut answer["result"]["content"][0]["text"];
        let same: Value = serde_json::from_str(text.as_str().context("no text")?)?;
        ensure!(same == whole, "the text and the structured content differ");
        *text = json!("<structuredContent>");
    }
    let info = "io.modelcontextprotocol/serverInfo";
    for place in [
        "/result/serverInfo",
        &format!("/result/_meta/{}", info.replace('/', "~1")),
    ] {
        if let Some(server) = answer.pointer_mut(place) {
            ensure!(server["version"].is_string(), "the server names no version");
            server["version"] = json!("<version>");
        }
    }
    Ok(answer)
}

fn mcp_session(world: &mut World) -> Result<()> {
    world.agy(json!({"verifier-1": {"exit": 1}}))?;
    world.run_to("BLOCKED_VERIFIER_UNAVAILABLE")?;
    world.agy(json!({}))?;
    let run = world.run_to("VERIFIED")?;
    let run = world.then(0, "publish", &run, "PR_OPENED")?;
    let closed = world.run_to("VERIFIED")?;
    world.then(0, "close", &closed, "ABORTED")?;

    let ask = |id: u64, method: &str, params: Value| {
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
    };
    let meta = |version: &str, capabilities: Value| {
        json!({"_meta": {"io.modelcontextprotocol/protocolVersion": version,
            "io.modelcontextprotocol/clientCapabilities": capabilities}})
    };
    let mut modern_call = meta("2026-07-28", json!({}));
    modern_call["name"] = json!("events_since");
    modern_call["arguments"] = json!({"cursor": 1_000_000});
    let asked = [
        ask(
            1,
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}}),
        ),
        ask(2, "initialize", json!({"protocolVersion": "1999-01-01"})),
        ask(3, "ping", json!({})),
        ask(4, "tools/list", json!({})),
        call(5, "board", json!({})),
        call(6, "run_detail", json!({"run_id": run.id})),
        call(7, "run_detail", json!({"run_id": "no-such-run"})),
        call(8, "run_detail", json!({"run_id": "../x"})),
        call(9, "run_detail", json!({})),
        call(10, "events_since", json!({"cursor": 0})),
        call(11, "events_since", json!({"cursor": 3})),
        call(12, "events_since", json!({"cursor": -1})),
        call(13, "events_since", json!({"cursor": true})),
        call(14, "events_since", json!({"cursor": 1, "limit": 2})),
        call(15, "merge", json!({})),
        ask(16, "resources/list", json!({})),
        ask(17, "ping", json!([])),
        ask(18, "server/discover", meta("2026-07-28", json!({}))),
        ask(19, "server/discover", json!({})),
        ask(20, "server/discover", meta("2030-01-01", json!({}))),
        ask(21, "tools/list", meta("2026-07-28", json!({}))),
        ask(22, "tools/list", meta("2026-07-28", Value::Null)),
        ask(23, "tools/call", modern_call),
        ask(24, "initialize", meta("2026-07-28", json!({}))),
        json!({"jsonrpc": "2.0", "id": "a-text", "method": "ping"}).to_string(),
        json!({"jsonrpc": "2.0", "id": null, "method": "ping"}).to_string(),
        json!({"jsonrpc": "2.0", "id": true, "method": "ping"}).to_string(),
        json!({"jsonrpc": "1.0", "id": 1, "method": "ping"}).to_string(),
        "[]".to_owned(),
        "not JSON".to_owned(),
        String::new(),
    ];
    let mut lines: Vec<(&str, bool)> = asked.iter().map(|line| (line.as_str(), true)).collect();
    // A notification wants no answer.
    lines.insert(
        1,
        (
            r#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#,
            false,
        ),
    );
    let answers = world.converse(&["mcp"], &lines)?;
    let session = asked.iter().zip(&answers).map(|(asked, answer)| {
        let asked: Value = serde_json::from_str(asked).unwrap_or_else(|_| json!(asked));
        Ok(json!({"asked": asked, "answer": read(answer)?}))
    });
    let session = session.collect::<Result<Vec<_>>>()?;
    world.notes.insert("session".into(), json!(session));
    Ok(())
}

/// The server starts before the first run, and later answers see the run.
fn mcp_without_a_ledger(world: &mut World) -> Result<()> {
    let board = call(1, "board", json!({}));
    let answers = world.converse(&["mcp"], &[(&board, true)])?;
    world.notes.insert("no ledger".into(), read(&answers[0])?);
    ensure!(!world.ledger().exists(), "the server made a ledger");
    world.make_ledger(include_str!("../../fixtures/ledger-v3.sql"))?;
    let answers = world.converse(&["mcp"], &[(&board, true)])?;
    world
        .notes
        .insert("an old ledger".into(), read(&answers[0])?);
    Ok(())
}

fn doctor_is_content(world: &mut World) -> Result<()> {
    world.expect(0, &["doctor"])?;
    world.expect(0, &["doctor", "--repo", "widgets"])?;
    world.use_claude_only();
    world.write_config()?;
    world.expect(0, &["doctor", "--repo", "widgets"])?;
    Ok(())
}

fn doctor_finds_faults(world: &mut World) -> Result<()> {
    for state in [
        json!({"quota": 0.0}),
        json!({"quota": -1.0}),
        json!({"version": {"exit": 1}}),
    ] {
        world.set_agy(&state)?;
        world.expect(1, &["doctor", "--repo", "widgets"])?;
    }
    world.set_agy(&json!({}))?;
    world.set_claude(&json!({"version": {"exit": 3}}))?;
    let refused = json!({"exit": 1, "stderr": "no token=hunter2secret for octo\n"});
    world.plan(json!({"gh auth token": refused}))?;
    world.expect(1, &["doctor"])?;
    world.plan(json!({}))?;
    world.set_claude(&json!({}))?;

    for model in ["gemini-4-neon-low", "gemini-high"] {
        world.config["drivers"]["verifier_model"] = json!(model);
        world.write_config()?;
        world.expect(1, &["doctor"])?;
    }
    world.config["drivers"]["verifier_model"] = json!("gemini-4-neon");
    let toolchain = world.config["toolchain_path"].clone();
    world.config["toolchain_path"] = json!("/opt/a:/opt/b");
    world.write_config()?;
    world.expect(1, &["doctor", "--repo", "widgets"])?;
    world.config["toolchain_path"] = toolchain;
    world.write_config()?;

    world.write_file("home/.hstack/repos/broken.toml", "repo_id = \"broken\"\n")?;
    world.expect(1, &["doctor"])?;
    world.expect(1, &["doctor", "--repo", "missing"])?;
    fs::remove_dir_all(world.home().join("repos"))?;
    world.remove_ledger()?;
    world.write_file(
        "home/.hstack/ledger.db",
        &"no database, only text\n".repeat(50),
    )?;
    world.expect(1, &["doctor"])?;
    world.expect(1, &["--home", "/no/such/home", "doctor"])?;
    world.remove_ledger()
}
