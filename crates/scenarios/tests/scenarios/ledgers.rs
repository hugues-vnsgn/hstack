//! Two programs on one ledger, and ledgers of older versions.

use std::fs;

use anyhow::{Result, ensure};
use factory_scenarios::{Scenario, Spec, World};
use serde_json::{Value, json};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "two_programs_want_one_repo",
        play: two_programs,
    },
    Scenario {
        name: "resume_refused",
        play: resume_refused,
    },
    Scenario {
        name: "each_state_closed_and_resumed",
        play: each_state,
    },
    Scenario {
        name: "old_ledger_version_1",
        play: |world| old_ledger(world, 1),
    },
    Scenario {
        name: "old_ledger_version_2",
        play: |world| old_ledger(world, 2),
    },
    Scenario {
        name: "old_ledger_version_3",
        play: |world| old_ledger(world, 3),
    },
    Scenario {
        name: "strange_ledgers",
        play: strange_ledgers,
    },
    Scenario {
        name: "runs_from_before_the_ledger",
        play: runs_from_before_the_ledger,
    },
    Scenario {
        name: "run_from_before_the_ledger_published",
        play: old_run_published,
    },
];

fn two_programs(world: &mut World) -> Result<()> {
    world.agy(json!({"verifier-1": {"exit": 1}}))?;
    let waiting = world.run_to("BLOCKED_VERIFIER_UNAVAILABLE")?;
    world.agy(json!({}))?;
    let spec = world.write_spec(&Spec::default())?;
    world.arm("check")?;
    let mut first = world.start(&["run", &spec])?;
    world.wait_held(&mut first)?;
    let working = world.newest_run()?;

    world.expect(1, &["run", &spec])?;
    for verb in ["resume", "close"] {
        world.then(1, verb, &working, "TIER1_CHECKING")?;
    }
    for verb in ["resume", "close", "publish", "merge"] {
        world.then(1, verb, &waiting, "BLOCKED_VERIFIER_UNAVAILABLE")?;
    }
    let sha = waiting.head().to_owned();
    let words = [
        "override-verifier",
        &waiting.id,
        "--sha",
        &sha,
        "--reason",
        "read it",
    ];
    world.expect(1, &words)?;
    world.add_hidden_set("greets", "hello world\n", &[])?;
    world.expect(1, &["check-holdout", "widgets", "greets"])?;
    world.expect(0, &["status", &working.id])?;
    world.expect(0, &["status", "--json"])?;

    world.disarm("check")?;
    world.release("check")?;
    let done = world.finish(first)?;
    ensure!(done.exit == 0, "the first program ended with {}", done.exit);
    world.then(0, "resume", &waiting, "VERIFIED")?;
    Ok(())
}

fn resume_refused(world: &mut World) -> Result<()> {
    let state = "BLOCKED_VERIFIER_UNAVAILABLE";
    world.agy(json!({"verifier-1": {"exit": 1}}))?;
    let given_up = world.run_to(state)?;
    world.then(0, "close", &given_up, "ABORTED")?;
    let run = world.run_to(state)?;
    let spec = Spec {
        title: "Greet the moon".into(),
        ..Spec::default()
    };
    world.write_spec(&spec)?;
    world.then(1, "resume", &run, state)?;
    world.write_spec(&Spec::default())?;

    let vendors = world.config["drivers"].clone();
    world.use_claude_only();
    world.write_config()?;
    world.then(1, "resume", &run, state)?;
    world.config["drivers"] = vendors;
    world.config["budgets"]["max_fix_rounds"] = json!(-1);
    world.write_config()?;
    world.then(1, "resume", &run, state)?;
    world.config["budgets"]["max_fix_rounds"] = json!(1);
    world.write_config()?;
    world.expect(1, &["resume", "no-such-run"])?;
    world.then(0, "resume", &run, "VERIFIED")?;
    world.then(0, "resume", &run, "VERIFIED")?;
    world.then(0, "close", &run, "ABORTED")?;
    for verb in ["resume", "close", "publish"] {
        world.then(1, verb, &run, "ABORTED")?;
    }
    Ok(())
}

/// `status`, `close` and `resume` for a run in each state. A copy of one run stands in for each.
fn each_state(world: &mut World) -> Result<()> {
    let run = world.run_to("VERIFIED")?;
    let moves = [
        "INTAKE",
        "BASELINE_CHECKING",
        "EXECUTING",
        "DIFF_GATE",
        "TIER1_CHECKING",
        "TIER3_REVIEWING",
        "VERIFIED",
        "BLOCKED_BUILDER_QUOTA",
        "BLOCKED_VERIFIER_UNAVAILABLE",
    ];
    let ended = [
        "MERGED",
        "ABORTED",
        "FAILED_WORKER",
        "BLOCKED_BASELINE",
        "BLOCKED_DIFF_GATE",
        "BLOCKED_CIRCUIT_BREAKER",
        "BLOCKED_PR_DRIFTED",
    ];
    let mut copies = Vec::new();
    for state in moves.iter().chain(&ended) {
        copies.push(world.copy_run(&run, &format!(", state = '{state}'"))?);
    }
    world.expect(0, &["status", "--json"])?;
    let reason = " replaced by wi-2, see ghp_Heron0123456789abcdefABCDEF012345 ";
    for (copy, state) in copies.iter().zip(moves) {
        world.expect(0, &["close", &copy.id, "--reason", reason])?;
        let closed = world.run(&copy.id)?;
        ensure!(
            closed.state == "ABORTED",
            "{state} is closed as {}",
            closed.state
        );
    }
    for (copy, state) in copies.iter().skip(moves.len()).zip(ended) {
        world.then(1, "close", copy, state)?;
        // To resume a merged run is no fault.
        world.then(i32::from(state != "MERGED"), "resume", copy, state)?;
    }
    world.expect(0, &["status", "--json"])?;
    Ok(())
}

fn schema(version: u8) -> &'static str {
    match version {
        1 => include_str!("../../fixtures/ledger-v1.sql"),
        2 => include_str!("../../fixtures/ledger-v2.sql"),
        _ => include_str!("../../fixtures/ledger-v3.sql"),
    }
}

fn old_ledger(world: &mut World, version: u8) -> Result<()> {
    world.make_ledger(schema(version))?;
    // The board opens the ledger read-only, so it only says what to do.
    world.expect(1, &["status", "--json"])?;
    world.expect(1, &["status", "old-run", "--json"])?;
    world.expect(1, &["status", "--watch"])?;
    world.expect(0, &["status", "old-run"])?;
    world.expect(0, &["status"])?;
    let backup = world.home().join(format!("ledger.db.v{version}-backup"));
    let query = "SELECT (SELECT COUNT(*) FROM runs) AS runs, (SELECT COUNT(*) FROM attempts) AS \
                 attempts, (SELECT COUNT(*) FROM events) AS events, user_version FROM \
                 pragma_user_version, pragma_integrity_check WHERE integrity_check = 'ok'";
    let kept = world.query(&backup, query)?;
    world.notes.insert("backup".into(), kept);
    let now = world.query(&world.home().join("ledger.db"), query)?;
    world.notes.insert("ledger".into(), now);
    world.expect(
        0,
        &["close", "old-run", "--reason", "replaced by a new run"],
    )?;
    world.run_to("VERIFIED")?;
    Ok(())
}

fn strange_ledgers(world: &mut World) -> Result<()> {
    let ledger = world.home().join("ledger.db");
    let status = |world: &mut World| -> Result<()> {
        world.expect(1, &["status"])?;
        world.expect(1, &["status", "--json"])?;
        world.remove_ledger()
    };
    world.make_ledger("PRAGMA user_version = 9;")?;
    status(world)?;
    world.make_ledger(&format!("{}DROP TRIGGER trg_attempt_vendor;", schema(3)))?;
    status(world)?;
    // An older hStack began this run, and only that one can go on with it.
    let unfinished = "UPDATE runs SET state = 'EXECUTING';";
    world.make_ledger(&format!("{}{unfinished}", schema(3)))?;
    status(world)?;
    fs::write(
        &ledger,
        "this is no database, only a long enough text\n".repeat(20),
    )?;
    world.expect(1, &["status"])?;
    world.remove_ledger()?;
    let elsewhere = world.write_file("elsewhere.db", "")?;
    link(&elsewhere, &ledger)?;
    world.expect(1, &["status"])?;
    fs::remove_file(ledger)?;
    Ok(())
}

#[cfg(unix)]
fn link(from: &str, to: &std::path::Path) -> Result<()> {
    Ok(std::os::unix::fs::symlink(from, to)?)
}

/// The JSON file that the first factory wrote, made from the rows of a real run.
fn status_file(world: &World) -> Result<String> {
    let rows = |table: &str, without: &[&str]| -> Result<Vec<Value>> {
        let found = world.query(
            &world.ledger(),
            &format!("SELECT * FROM {table} ORDER BY 1"),
        )?;
        let mut rows = found.as_array().cloned().unwrap_or_default();
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            for column in without {
                row.remove(*column);
            }
            if let Some(Value::String(detail)) = row.remove("detail_json") {
                row.insert("detail".into(), serde_json::from_str(&detail)?);
            }
        }
        Ok(rows)
    };
    let run = rows(
        "runs",
        &["allow_same_vendor_verifier", "playbook", "step", "step_sha"],
    )?;
    let attempts = rows(
        "attempts",
        &[
            "pid",
            "heartbeat_at",
            "last_activity",
            "step",
            "hstack_version",
            "rules_sha256",
        ],
    )?;
    Ok(json!({"format": 1, "run": run[0], "attempts": attempts,
        "events": rows("events", &[])?})
    .to_string())
}

fn old_run_published(world: &mut World) -> Result<()> {
    let run = world.run_to("VERIFIED")?;
    let status = status_file(world)?;
    world.write_file(
        &format!("home/.hstack/runs/{}/status.json", run.id),
        &status,
    )?;
    world.remove_ledger()?;
    world.expect(0, &["status", &run.id])?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    world.then(0, "merge", &run, "MERGED")?;
    Ok(())
}

fn runs_from_before_the_ledger(world: &mut World) -> Result<()> {
    let old = include_str!("../../fixtures/status.json");
    let folder = "home/.hstack/runs/old-run";
    world.write_file(&format!("{folder}/status.json"), old)?;
    world.expect(0, &["status"])?;
    world.expect(0, &["status", "old-run"])?;
    world.write_file("home/.hstack/runs/bad-run/status.json", "{\"format\": 2}")?;
    world.expect(1, &["status"])?;
    fs::remove_dir_all(world.root().join("home/.hstack/runs/bad-run"))?;
    world.expect(0, &["status"])?;
    Ok(())
}
