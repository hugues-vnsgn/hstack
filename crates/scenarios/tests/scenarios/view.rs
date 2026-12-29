//! What `status` and a chat show for a run of 0.12.0, and for a run from before it.

use anyhow::{Context, Result, ensure};
use factory_scenarios::{Scenario, Spec, World};
use serde_json::Value;

use crate::steps_support::{
    feature_design_spec, install_test_repo, mcp_board, mcp_detail, status_text,
};

pub const ALL: &[Scenario] = &[Scenario {
    name: "status_and_mcp_show_playbook_step_and_rules",
    play: status_and_mcp,
}];

const V4: &str = include_str!("../../fixtures/ledger-v4.sql");

fn empty_or_missing(value: &Value, field: &str) -> bool {
    match value.get(field) {
        None | Some(Value::Null) => true,
        Some(_) => false,
    }
}

fn run_entry<'a>(board: &'a Value, run_id: &str) -> Result<&'a Value> {
    board["runs"]
        .as_array()
        .context("the board has no runs array")?
        .iter()
        .find(|entry| entry["run_id"] == run_id)
        .with_context(|| format!("the board has no run {run_id}"))
}

fn status_and_mcp(world: &mut World) -> Result<()> {
    world.make_ledger(V4)?;
    world.expect(0, &["status", "old-run"])?;

    let version = env!("CARGO_PKG_VERSION");
    let checksum = hstack_factory::rules::checksum();
    let short = &checksum[..12];

    world.claude(serde_json::json!({}))?;
    world.agy(serde_json::json!({}))?;
    let feature = world
        .run_spec_to(&feature_design_spec(), "VERIFIED")
        .context("the feature run did not reach VERIFIED")?;

    let text = status_text(world, &feature)?;
    ensure!(
        text.contains("playbook") && text.contains("feature, step build"),
        "status does not show the feature playbook and build step:\n{text}"
    );
    ensure!(
        text.contains("builder (design)") && text.contains("builder (build)"),
        "status does not show the builder's steps:\n{text}"
    );
    let rules = format!("hStack {version} ({short})");
    ensure!(
        text.contains("rules") && text.contains(&rules),
        "status does not show the rules line {rules:?}:\n{text}"
    );
    let detail = mcp_detail(world, &feature.id)?;
    ensure!(
        detail["playbook"] == "feature" && detail["step"] == "build",
        "mcp detail does not show playbook feature and step build: {detail}"
    );
    ensure!(
        detail.get("step_sha").is_some() && detail["step_sha"].is_null(),
        "mcp detail of a feature run has no null step_sha: {detail}"
    );
    let attempts = detail["attempts"]
        .as_array()
        .context("mcp detail has no attempts")?;
    for step in ["design", "build"] {
        let attempt = attempts
            .iter()
            .find(|attempt| attempt["step"] == step)
            .with_context(|| format!("mcp detail has no {step} attempt: {detail}"))?;
        ensure!(
            attempt["hstack_version"] == version,
            "the {step} attempt has version {} instead of {version}",
            attempt["hstack_version"]
        );
        ensure!(
            attempt["rules_sha256"] == checksum,
            "the {step} attempt has rules checksum {} instead of {checksum}",
            attempt["rules_sha256"]
        );
    }
    let board = mcp_board(world)?;
    let entry = run_entry(&board, &feature.id)?;
    ensure!(
        entry["playbook"] == "feature" && entry["step"] == "build",
        "the board does not show feature and build: {entry}"
    );

    install_test_repo(world, None)?;
    world.claude(serde_json::json!({
        "test-1": {"edits": {"tests/new.test.txt": "hello world\n"}},
    }))?;
    world.agy(serde_json::json!({}))?;
    let spec = Spec {
        id: "wi-bugfix".into(),
        front: vec!["base_branch: main".into(), "playbook: bug-fix".into()],
        ..Spec::default()
    };
    let bugfix = world
        .run_spec_to(&spec, "VERIFIED")
        .context("the bug-fix run did not reach VERIFIED")?;

    let text = status_text(world, &bugfix)?;
    ensure!(
        text.contains("playbook") && text.contains("bug-fix, step build"),
        "status does not show the bug-fix playbook and build step:\n{text}"
    );
    ensure!(
        text.contains("builder (test)") && text.contains("builder (build)"),
        "status does not show the bug-fix builder's steps:\n{text}"
    );
    let detail = mcp_detail(world, &bugfix.id)?;
    let step_sha = detail["step_sha"]
        .as_str()
        .context("mcp detail of a bug-fix run has no step_sha")?;
    ensure!(
        step_sha.len() == 40 && step_sha.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "the bug-fix step_sha is not a commit id: {step_sha:?}"
    );
    let attempts = detail["attempts"]
        .as_array()
        .context("mcp detail has no attempts")?;
    let test_attempt = attempts
        .iter()
        .find(|attempt| attempt["step"] == "test")
        .context("mcp detail has no test attempt")?;
    ensure!(
        test_attempt["head_sha"] == step_sha,
        "step_sha is not the test attempt's head: {detail}"
    );
    let board = mcp_board(world)?;
    let entry = run_entry(&board, &bugfix.id)?;
    ensure!(
        entry["playbook"] == "bug-fix" && entry["step"] == "build",
        "the board does not show bug-fix and build: {entry}"
    );

    let events = world.query(
        &world.ledger(),
        "SELECT run_id, kind, detail_json FROM events ORDER BY event_id",
    )?;
    let mut saw_design = false;
    let mut saw_first_step = false;
    for event in events.as_array().context("events is not an array")? {
        let detail: Value = serde_json::from_str(
            event["detail_json"]
                .as_str()
                .context("an event has no detail_json")?,
        )?;
        if event["run_id"] == feature.id && detail["gate"] == "design" {
            saw_design = true;
        }
        if event["run_id"] == bugfix.id && detail["gate"] == "first_step" {
            ensure!(
                detail["passed"] == true
                    && detail["playbook"] == "bug-fix"
                    && detail["summary"].is_string(),
                "the first_step event is wrong: {detail}"
            );
            saw_first_step = true;
        }
    }
    ensure!(saw_design, "the ledger has no design gate event");
    ensure!(saw_first_step, "the ledger has no first_step gate event");

    let old_text = status_text(world, &world.run("old-run")?)?;
    ensure!(
        !old_text.contains("playbook")
            && !old_text.contains("rules")
            && !old_text.contains("builder ("),
        "a run from before 0.12.0 shows new status lines:\n{old_text}"
    );
    let old_detail = mcp_detail(world, "old-run")?;
    for field in ["playbook", "step", "step_sha"] {
        ensure!(
            empty_or_missing(&old_detail, field),
            "an old run's mcp detail has {field}: {old_detail}"
        );
    }
    for attempt in old_detail["attempts"]
        .as_array()
        .context("mcp detail has no attempts")?
    {
        for field in ["step", "hstack_version", "rules_sha256"] {
            ensure!(
                empty_or_missing(attempt, field),
                "an old attempt's mcp detail has {field}: {old_detail}"
            );
        }
    }
    let board = mcp_board(world)?;
    let old_entry = run_entry(&board, "old-run")?;
    for field in ["playbook", "step"] {
        ensure!(
            empty_or_missing(old_entry, field),
            "the board shows {field} for an old run: {old_entry}"
        );
    }
    Ok(())
}
