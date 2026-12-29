//! Version 4 ledgers that move to version 5, and one that may not.

use std::fs;

use anyhow::{Context, Result, ensure};
use factory_scenarios::{Run, Scenario, World};
use rusqlite::{Connection, params};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "old_ledger_version_4_moves_with_a_copy",
        play: old_ledger_v4_moves,
    },
    Scenario {
        name: "old_ledger_version_4_with_an_open_run_is_refused",
        play: old_ledger_v4_open_refused,
    },
    Scenario {
        name: "verified_run_of_version_4_publishes_and_merges",
        play: v4_verified_publishes,
    },
];

const V4: &str = include_str!("../../fixtures/ledger-v4.sql");

fn old_ledger_v4_moves(world: &mut World) -> Result<()> {
    world.make_ledger(V4)?;
    world.expect(1, &["status", "--json"])?;
    world.expect(1, &["status", "old-run", "--json"])?;
    world.expect(0, &["status", "old-run"])?;

    let backup = world.home().join("ledger.db.v4-backup");
    ensure!(backup.is_file(), "the upgrade made no ledger.db.v4-backup");
    let version = world.query(&backup, "PRAGMA user_version")?;
    ensure!(
        version[0]["user_version"] == 4,
        "the copy has version {} instead of 4",
        version[0]["user_version"]
    );
    let query = "SELECT (SELECT COUNT(*) FROM runs) AS runs, \
                 (SELECT COUNT(*) FROM attempts) AS attempts, \
                 (SELECT COUNT(*) FROM events) AS events, \
                 (SELECT allow_same_vendor_verifier FROM runs WHERE run_id = 'old-run') AS flag \
                 FROM pragma_user_version";
    let backup_rows = world.query(&backup, query)?;
    let ledger_rows = world.query(&world.ledger(), query)?;
    ensure!(
        backup_rows == ledger_rows,
        "the copy and the upgraded ledger differ: {backup_rows} != {ledger_rows}"
    );
    ensure!(
        ledger_rows[0]["runs"] == 1
            && ledger_rows[0]["attempts"] == 2
            && ledger_rows[0]["events"] == 6
            && ledger_rows[0]["flag"] == 0,
        "the moved run lost a row or its flag: {ledger_rows}"
    );
    let version = world.query(&world.ledger(), "PRAGMA user_version")?;
    ensure!(
        version[0]["user_version"] == 5,
        "the moved ledger has version {} instead of 5",
        version[0]["user_version"]
    );
    let shown = world.expect(0, &["status", "old-run", "--json"])?.stdout;
    ensure!(
        shown.contains("\"review\": \"cross-vendor\""),
        "the old run is not cross-vendor after the upgrade:\n{shown}"
    );
    let text = world.expect(0, &["status", "old-run"])?.stdout;
    ensure!(
        !text.contains("playbook") && !text.contains("rules"),
        "a run from before 0.12.0 shows new lines:\n{text}"
    );
    Ok(())
}

fn old_ledger_v4_open_refused(world: &mut World) -> Result<()> {
    let open = V4.replace(
        "'anthropic', 'google', 'VERIFIED', NULL",
        "'anthropic', 'google', 'EXECUTING', NULL",
    );
    ensure!(open != V4, "the open run was not placed in the fixture");
    world.make_ledger(&open)?;
    let before = fs::read(world.ledger())?;
    let done = world.expect(1, &["status"])?;
    ensure!(
        done.stderr.contains("old-run"),
        "the refusal does not name old-run:\n{}",
        done.stderr
    );
    ensure!(
        done.stderr.contains("Use hStack 0.11.1 to finish each"),
        "the refusal does not name the version to finish the run with:\n{}",
        done.stderr
    );
    let after = fs::read(world.ledger()).context("cannot read the ledger after refusal")?;
    ensure!(before == after, "the refused ledger changed");
    let version = world.query(&world.ledger(), "PRAGMA user_version")?;
    ensure!(
        version[0]["user_version"] == 4,
        "the refused ledger has version {}",
        version[0]["user_version"]
    );
    let done = world.expect(1, &["status", "--json"])?;
    ensure!(
        !done.stderr.is_empty(),
        "the read-only refusal has no message"
    );
    ensure!(
        before == fs::read(world.ledger())?,
        "status --json changed the ledger"
    );
    Ok(())
}

/// Put the run of this world's current ledger into a version 4 ledger, as version 4 wrote it.
fn make_v4_with_run(world: &World, run: &Run) -> Result<()> {
    let path = world.root().join("ledger-v4.db");
    if path.exists() {
        fs::remove_file(&path)?;
    }
    let db = Connection::open(&path)?;
    db.execute_batch(V4)?;
    db.execute_batch("DELETE FROM events; DELETE FROM attempts; DELETE FROM runs;")?;
    db.execute(
        "ATTACH DATABASE ?1 AS src",
        params![world.ledger().to_string_lossy()],
    )?;
    db.execute(
        "INSERT INTO runs (
            run_id, work_item_id, repo_id, spec_path, spec_sha256, base_branch, base_sha,
            branch_name, clone_path, head_sha, builder_vendor, verifier_vendor, state,
            block_reason, pending_action, fix_rounds_used, override_sha, pr_number, pr_url,
            created_at, updated_at, allow_same_vendor_verifier
         )
         SELECT run_id, work_item_id, repo_id, spec_path, spec_sha256, base_branch, base_sha,
            branch_name, clone_path, head_sha, builder_vendor, verifier_vendor, state,
            block_reason, pending_action, fix_rounds_used, override_sha, pr_number, pr_url,
            created_at, updated_at, allow_same_vendor_verifier
         FROM src.runs WHERE run_id = ?1",
        params![run.id],
    )?;
    db.execute(
        "INSERT INTO attempts (
            attempt_id, run_id, role, driver, vendor, model, effort, head_sha, status, verdict,
            cost_usd, duration_s, artifact_dir, started_at, finished_at, pid, heartbeat_at,
            last_activity
         )
         SELECT attempt_id, run_id, role, driver, vendor, model, effort, head_sha, status, verdict,
            cost_usd, duration_s, artifact_dir, started_at, finished_at, pid, heartbeat_at,
            last_activity
         FROM src.attempts WHERE run_id = ?1",
        params![run.id],
    )?;
    db.execute(
        "INSERT INTO events (
            event_id, run_id, kind, head_sha, from_state, to_state, detail_json, created_at
         )
         SELECT event_id, run_id, kind, head_sha, from_state, to_state, detail_json, created_at
         FROM src.events WHERE run_id = ?1",
        params![run.id],
    )?;
    db.execute("DETACH DATABASE src", [])?;
    drop(db);
    world.remove_ledger()?;
    fs::rename(path, world.ledger())?;
    Ok(())
}

fn v4_verified_publishes(world: &mut World) -> Result<()> {
    let run = world.run_to("VERIFIED")?;
    make_v4_with_run(world, &run)?;
    world.expect(1, &["status", "--json"])?;
    world.expect(1, &["status", &run.id, "--json"])?;
    world.expect(0, &["status", &run.id])?;
    ensure!(
        world.home().join("ledger.db.v4-backup").is_file(),
        "the upgrade made no ledger.db.v4-backup"
    );
    let version = world.query(&world.ledger(), "PRAGMA user_version")?;
    ensure!(
        version[0]["user_version"] == 5,
        "the ledger has version {} after the upgrade",
        version[0]["user_version"]
    );
    let run = world.then(0, "publish", &run, "PR_OPENED")?;
    world.then(0, "merge", &run, "MERGED")?;
    Ok(())
}
