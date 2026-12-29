//! What a review shows of a finding whose rule is one of hStack's, and one that is not.

use anyhow::{Context, Result, ensure};
use factory_scenarios::{Scenario, World};
use serde_json::json;

use crate::steps_support::{
    app_edit, brief, draft_body, ensure_attempts, playbook_spec, status_text,
};

pub const ALL: &[Scenario] = &[Scenario {
    name: "review_known_rule_shown_unknown_rule_quiet",
    play: review_rules,
}];

fn finding(severity: &str, message: &str, rule: &str) -> serde_json::Value {
    json!({
        "severity": severity,
        "path": "src/app.txt",
        "line": 1,
        "message": message,
        "rule": rule,
    })
}

fn review_rules(world: &mut World) -> Result<()> {
    let known = "boundary-discipline";
    let unknown = "not-a-real-hstack-rule";
    let known_fail = "known finding marker 55c1";
    let unknown_fail = "unknown finding marker 7a2e";
    let known_pass = "known pass marker 99f0";
    let unknown_pass = "unknown pass marker 44d2";

    world.claude(json!({
        "builder-1": app_edit("hello world\n"),
        "builder-2": app_edit("hello world fixed\n"),
    }))?;
    world.agy(json!({
        "verifier-1": {
            "verdict": {
                "verdict": "FAIL",
                "findings": [
                    finding("blocking", known_fail, known),
                    finding("blocking", unknown_fail, unknown),
                ]
            }
        },
        "verifier-2": {
            "verdict": {
                "verdict": "PASS",
                "findings": [
                    finding("non-blocking", known_pass, known),
                    finding("non-blocking", unknown_pass, unknown),
                ],
                "unchecked": []
            }
        }
    }))?;

    let run = world
        .run_spec_to(&playbook_spec("feature"), "VERIFIED")
        .context("the review run with known and unknown rules did not reach VERIFIED")?;

    let builders = ensure_attempts(world, &run, "builder", 2)?;
    let feedback = brief(world, &run, &builders[1])?;
    let shown = format!("`{known}`.");
    ensure!(
        feedback.contains(&shown),
        "the next builder brief does not show {shown:?}:\n{feedback}"
    );
    ensure!(
        feedback.contains(known_fail),
        "the next builder brief lacks the known-rule finding:\n{feedback}"
    );
    ensure!(
        feedback.contains(unknown_fail),
        "the next builder brief lacks the unknown-rule finding:\n{feedback}"
    );
    ensure!(
        !feedback.contains(unknown),
        "the builder brief kept the unknown rule:\n{feedback}"
    );

    let status = status_text(world, &run)?;
    ensure!(
        status.contains(&shown),
        "status does not show {shown:?}:\n{status}"
    );
    ensure!(
        status.contains(known_pass),
        "status lacks the known-rule finding:\n{status}"
    );
    ensure!(
        status.contains(unknown_pass),
        "status lacks the unknown-rule finding:\n{status}"
    );
    ensure!(
        !status.contains(known_fail) && !status.contains(unknown_fail),
        "status shows findings of the review before the last one:\n{status}"
    );
    ensure!(
        !status.contains(unknown),
        "status kept the unknown rule:\n{status}"
    );

    let body = draft_body(world, &run)?;
    ensure!(
        body.contains(&shown),
        "the pull request body does not show {shown:?}:\n{body}"
    );
    ensure!(
        body.contains(known_pass),
        "the pull request body lacks the known-rule finding:\n{body}"
    );
    ensure!(
        body.contains(unknown_pass),
        "the pull request body lacks the unknown-rule finding:\n{body}"
    );
    ensure!(
        !body.contains(unknown),
        "the pull request body kept the unknown rule:\n{body}"
    );
    Ok(())
}
