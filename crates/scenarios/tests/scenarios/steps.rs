//! Bug fixes, refactorings, feature designs, and kills in their steps.

use anyhow::{Context, Result, ensure};
use factory_scenarios::{Run, Scenario, Spec, World};
use serde_json::{Value, json};

use crate::steps_support::{
    app_edit, block_reason, brief, design_with_file, ensure_attempts, feature_design_spec,
    head_files, install_test_repo, playbook_spec, status_json, test_edit,
};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "bug_fix_whole_way_to_merged",
        play: bug_fix_whole_way,
    },
    Scenario {
        name: "bug_fix_test_green_repeats_test_with_feedback",
        play: bug_fix_test_green_repeats,
    },
    Scenario {
        name: "bug_fix_test_fix_rounds_run_out",
        play: bug_fix_test_rounds_run_out,
    },
    Scenario {
        name: "bug_fix_test_step_changes_source",
        play: bug_fix_test_changes_source,
    },
    Scenario {
        name: "bug_fix_test_step_changes_source_each_time",
        play: bug_fix_test_changes_source_each_time,
    },
    Scenario {
        name: "bug_fix_build_edits_locked_test",
        play: bug_fix_build_edits_locked_test,
    },
    Scenario {
        name: "bug_fix_build_deletes_locked_test",
        play: bug_fix_build_deletes_locked_test,
    },
    Scenario {
        name: "bug_fix_red_base",
        play: bug_fix_red_base,
    },
    Scenario {
        name: "bug_fix_green_test_fix_round_repeats_build",
        play: bug_fix_fix_round_repeats_build,
    },
    Scenario {
        name: "refactoring_whole_way_to_merged",
        play: refactoring_whole_way,
    },
    Scenario {
        name: "refactoring_test_of_today_is_red",
        play: refactoring_test_red,
    },
    Scenario {
        name: "refactoring_build_breaks_tests",
        play: refactoring_build_breaks,
    },
    Scenario {
        name: "feature_design_in_build_not_review_brief",
        play: feature_design_reaches_build,
    },
    Scenario {
        name: "feature_design_not_json_repeats",
        play: feature_design_not_json,
    },
    Scenario {
        name: "feature_design_edits_missing_file_repeats",
        play: feature_design_missing_file,
    },
    Scenario {
        name: "feature_design_adds_existing_file_repeats",
        play: feature_design_existing_file,
    },
    Scenario {
        name: "feature_design_protected_path_repeats",
        play: feature_design_protected_path,
    },
    Scenario {
        name: "feature_design_fix_rounds_run_out",
        play: feature_design_rounds_out,
    },
    Scenario {
        name: "feature_design_worker_write_changes_nothing",
        play: feature_design_write_ignored,
    },
    Scenario {
        name: "feature_killed_in_design_and_build_resumes",
        play: feature_kills,
    },
    Scenario {
        name: "feature_design_killed_in_build_after_refusal",
        play: feature_design_killed_after_refusal,
    },
    Scenario {
        name: "bug_fix_killed_in_test_and_build_resumes",
        play: bug_fix_kills,
    },
    Scenario {
        name: "refactoring_killed_in_test_and_build_resumes",
        play: refactoring_kills,
    },
];

fn bug_fix_whole_way(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    world.claude(json!({"test-1": test_edit("hello world\n")}))?;
    let run = world
        .run_spec_to(&playbook_spec("bug-fix"), "VERIFIED")
        .context("the bug-fix run did not reach VERIFIED")?;
    ensure_attempts(world, &run, "test", 1)?;
    ensure_attempts(world, &run, "builder", 1)?;
    let run = world.then(0, "publish", &run, "PR_OPENED")?;
    world.then(0, "merge", &run, "MERGED")?;
    Ok(())
}

fn bug_fix_test_green_repeats(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    world.claude(json!({
        "test-1": test_edit("hello\n"),
        "test-2": test_edit("hello world\n"),
    }))?;
    let run = world
        .run_spec_to(&playbook_spec("bug-fix"), "VERIFIED")
        .context("a test that stayed green did not repeat the test step")?;
    let tests = ensure_attempts(world, &run, "test", 2)?;
    let first = brief(world, &run, &tests[0])?;
    let second = brief(world, &run, &tests[1])?;
    ensure!(
        first != second,
        "the second test attempt got no feedback:\n{second}"
    );
    let status = status_json(world, &run)?;
    ensure!(
        status["fix_rounds_used"] == 1,
        "the failed test step used {} fix rounds, expected 1",
        status["fix_rounds_used"]
    );
    Ok(())
}

fn bug_fix_test_rounds_run_out(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    world.config["budgets"]["max_fix_rounds"] = json!(1);
    world.claude(json!({
        "test-1": test_edit("hello\n"),
        // The same bytes again would be no commit, and end the run for that.
        "test-2": test_edit("hell\n"),
    }))?;
    let run = world
        .run_spec_to(&playbook_spec("bug-fix"), "BLOCKED_CIRCUIT_BREAKER")
        .context("a failing bug-fix test step did not end after all fix rounds")?;
    let tests = ensure_attempts(world, &run, "test", 2)?;
    let status = status_json(world, &run)?;
    let reason = block_reason(&status).to_ascii_lowercase();
    ensure!(
        reason.contains("step test") && reason.contains("after 1 of 1 fix rounds"),
        "the blocker does not name the step and the limit: {reason}"
    );
    ensure!(
        tests.iter().all(|name| name.starts_with("test-")),
        "unexpected test attempts {tests:?}"
    );
    Ok(())
}

fn bug_fix_test_changes_source(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    world.claude(json!({
        "test-1": app_edit("hello world\n"),
        "test-2": test_edit("hello world\n"),
    }))?;
    let run = world
        .run_spec_to(&playbook_spec("bug-fix"), "VERIFIED")
        .context("a test step that changed a source file did not repeat")?;
    let tests = ensure_attempts(world, &run, "test", 2)?;
    let second = brief(world, &run, &tests[1])?;
    ensure!(
        second.contains("src/app.txt"),
        "the test step feedback does not name src/app.txt:\n{second}"
    );
    Ok(())
}

fn bug_fix_test_changes_source_each_time(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    world.config["budgets"]["max_fix_rounds"] = json!(1);
    world.claude(json!({
        "test-1": app_edit("hello world\n"),
        "test-2": app_edit("hello world\n"),
    }))?;
    let run = world
        .run_spec_to(&playbook_spec("bug-fix"), "BLOCKED_CIRCUIT_BREAKER")
        .context("a test step that changes source files each time did not end")?;
    ensure_attempts(world, &run, "test", 2)?;
    let status = status_json(world, &run)?;
    let reason = block_reason(&status);
    ensure!(
        reason.contains("test") && reason.contains("1 of 1 fix rounds"),
        "the blocker does not name the step and the rounds: {reason}"
    );
    Ok(())
}

fn build_touches_locked_test(world: &mut World, edits: Value, label: &str) -> Result<()> {
    install_test_repo(world, None)?;
    world.claude(json!({
        "test-1": test_edit("hello world\n"),
        "builder-1": {"edits": edits},
    }))?;
    let run = world
        .run_spec_to(&playbook_spec("bug-fix"), "BLOCKED_DIFF_GATE")
        .with_context(|| format!("{label}: the build step did not fail the Diff Gate"))?;
    ensure_attempts(world, &run, "test", 1)?;
    ensure_attempts(world, &run, "builder", 1)?;
    let status = status_json(world, &run)?;
    let reason = block_reason(&status);
    ensure!(
        reason.contains("locked_test"),
        "{label}: the blocker does not name locked_test: {reason}"
    );
    ensure!(
        reason.contains("tests/new.test.txt"),
        "{label}: the blocker does not name tests/new.test.txt: {reason}"
    );
    Ok(())
}

fn bug_fix_build_edits_locked_test(world: &mut World) -> Result<()> {
    build_touches_locked_test(
        world,
        json!({"tests/new.test.txt": "weaker\n"}),
        "editing the locked test",
    )
}

fn bug_fix_build_deletes_locked_test(world: &mut World) -> Result<()> {
    build_touches_locked_test(
        world,
        json!({"tests/new.test.txt": null}),
        "deleting the locked test",
    )
}

fn bug_fix_red_base(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    world.config["verification"]["tier1_commands"] = json!([["sh", "-c", "exit 1"]]);
    world.claude(json!({"test-1": test_edit("hello world\n")}))?;
    let run = world
        .run_spec_to(&playbook_spec("bug-fix"), "BLOCKED_BASELINE")
        .context("a red base did not block the bug-fix run")?;
    let status = status_json(world, &run)?;
    ensure!(
        status["playbook"] == "bug-fix",
        "status does not show the bug-fix playbook: {status}"
    );
    ensure!(
        status["step"] == "test",
        "a bug-fix run that stops in its first step does not show step test: {status}"
    );
    ensure!(
        status["fix_rounds_used"] == 0,
        "the red base used {} fix rounds, expected 0",
        status["fix_rounds_used"]
    );
    // The base is checked before a builder costs something.
    ensure_attempts(world, &run, "test", 0)?;
    Ok(())
}

fn bug_fix_fix_round_repeats_build(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    world.claude(json!({
        "test-1": test_edit("hello world\n"),
        "builder-1": app_edit("hello world\n"),
        "builder-2": {"edits": {"src/extra.txt": "fixed\n"}},
    }))?;
    let finding = json!({
        "severity": "blocking", "path": "src/app.txt", "line": 1,
        "message": "the build is wrong"
    });
    world.agy(json!({
        "verifier-1": {"verdict": {"verdict": "FAIL", "findings": [finding]}},
        "verifier-2": {"verdict": {"verdict": "PASS", "findings": [], "unchecked": []}},
    }))?;
    let run = world
        .run_spec_to(&playbook_spec("bug-fix"), "VERIFIED")
        .context("the fix round after a green test did not finish")?;
    ensure_attempts(world, &run, "test", 1)?;
    ensure_attempts(world, &run, "builder", 2)?;
    let status = status_json(world, &run)?;
    ensure!(
        status["fix_rounds_used"] == 1,
        "the wrong build used {} fix rounds, expected 1",
        status["fix_rounds_used"]
    );
    Ok(())
}

fn refactoring_whole_way(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    world.claude(json!({
        "test-1": test_edit("hello\n"),
        "builder-1": app_edit("hello refactored\n"),
    }))?;
    let run = world
        .run_spec_to(&playbook_spec("refactoring"), "VERIFIED")
        .context("the refactoring run did not reach VERIFIED")?;
    ensure_attempts(world, &run, "test", 1)?;
    ensure_attempts(world, &run, "builder", 1)?;
    let run = world.then(0, "publish", &run, "PR_OPENED")?;
    world.then(0, "merge", &run, "MERGED")?;
    Ok(())
}

fn refactoring_test_red(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    world.claude(json!({
        "test-1": test_edit("goodbye\n"),
        "test-2": test_edit("hello\n"),
        "builder-1": app_edit("hello refactored\n"),
    }))?;
    let run = world
        .run_spec_to(&playbook_spec("refactoring"), "VERIFIED")
        .context("a red refactoring test did not repeat the test step")?;
    let tests = ensure_attempts(world, &run, "test", 2)?;
    let first = brief(world, &run, &tests[0])?;
    let second = brief(world, &run, &tests[1])?;
    ensure!(
        first != second,
        "the repeated refactoring test attempt got no feedback:\n{second}"
    );
    let status = status_json(world, &run)?;
    ensure!(
        status["fix_rounds_used"] == 1,
        "the red refactoring test used {} fix rounds, expected 1",
        status["fix_rounds_used"]
    );
    Ok(())
}

fn refactoring_build_breaks(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    world.claude(json!({
        "test-1": test_edit("hello\n"),
        "builder-1": app_edit("refactor broken\n"),
        "builder-2": app_edit("hello refactored\n"),
    }))?;
    let run = world
        .run_spec_to(&playbook_spec("refactoring"), "VERIFIED")
        .context("the refactoring build did not repair its broken tests")?;
    ensure_attempts(world, &run, "test", 1)?;
    ensure_attempts(world, &run, "builder", 2)?;
    let status = status_json(world, &run)?;
    ensure!(
        status["fix_rounds_used"] == 1,
        "the broken refactoring build used {} fix rounds, expected 1",
        status["fix_rounds_used"]
    );
    Ok(())
}

const DESIGN_SENTENCE: &str = "This is the plan of an earlier step. Leave it where the code shows \
    that it is wrong, and say why in a code comment only if a reader needs it.";

fn feature_design_reaches_build(world: &mut World) -> Result<()> {
    let design = json!({
        "files": [{
            "path": "src/planned.txt",
            "change": "add",
            "why": "Add the planned greeting behavior."
        }],
        "data": "No new tables; marker planned-data-7c2a.",
        "tests": [{
            "path": "tests/planned.test.txt",
            "proves": "Checks marker planned-test-4e9b."
        }],
        "risks": "none"
    });
    world.claude(json!({"design-1": {"design": design}}))?;
    let run = world
        .run_spec_to(&feature_design_spec(), "VERIFIED")
        .context("the feature run with a design did not reach VERIFIED")?;
    let builders = ensure_attempts(world, &run, "builder", 1)?;
    let build_brief = brief(world, &run, &builders[0])?;
    for part in [
        "## Design",
        DESIGN_SENTENCE,
        "src/planned.txt",
        "planned-data-7c2a",
        "planned-test-4e9b",
    ] {
        ensure!(
            build_brief.contains(part),
            "the build brief lacks {part:?}:\n{build_brief}"
        );
    }
    let verifiers = ensure_attempts(world, &run, "verifier", 1)?;
    let review_brief = brief(world, &run, &verifiers[0])?;
    for part in ["## Design", "planned-data-7c2a", "planned-test-4e9b"] {
        ensure!(
            !review_brief.contains(part),
            "the reviewer brief must not hold {part:?}:\n{review_brief}"
        );
    }
    Ok(())
}

fn design_repeats(
    world: &mut World,
    invalid: Value,
    hint: Option<&str>,
    label: &str,
) -> Result<()> {
    world.claude(json!({"design-1": {"design": invalid}}))?;
    let run = world
        .run_spec_to(&feature_design_spec(), "VERIFIED")
        .with_context(|| format!("{label}: a valid design after the refusal did not finish"))?;
    let designs = ensure_attempts(world, &run, "design", 2)
        .with_context(|| format!("{label}: the invalid design was not repeated with feedback"))?;
    let first = brief(world, &run, &designs[0])?;
    let second = brief(world, &run, &designs[1])?;
    ensure!(
        first != second,
        "{label}: the second design attempt got no feedback:\n{second}"
    );
    if let Some(hint) = hint {
        ensure!(
            second.contains(hint),
            "{label}: the second design attempt's feedback does not name {hint:?}:\n{second}"
        );
    }
    Ok(())
}

fn feature_design_not_json(world: &mut World) -> Result<()> {
    design_repeats(world, json!("not JSON"), None, "a design that is no JSON")
}

fn feature_design_missing_file(world: &mut World) -> Result<()> {
    design_repeats(
        world,
        design_with_file("src/missing.txt", "edit"),
        Some("src/missing.txt"),
        "a design that edits a missing file",
    )
}

fn feature_design_existing_file(world: &mut World) -> Result<()> {
    design_repeats(
        world,
        design_with_file("src/app.txt", "add"),
        Some("src/app.txt"),
        "a design that adds an existing file",
    )
}

fn feature_design_protected_path(world: &mut World) -> Result<()> {
    design_repeats(
        world,
        design_with_file("config/new.yml", "add"),
        Some("config/new.yml"),
        "a design that names a protected path",
    )
}

fn feature_design_rounds_out(world: &mut World) -> Result<()> {
    world.config["budgets"]["max_fix_rounds"] = json!(1);
    world.claude(json!({
        "design-1": {"design": "not JSON"},
        "design-2": {"design": "not JSON"},
    }))?;
    let run = world
        .run_spec_to(&feature_design_spec(), "BLOCKED_CIRCUIT_BREAKER")
        .context("invalid feature designs did not end after all fix rounds")?;
    ensure_attempts(world, &run, "design", 2)?;
    let status = status_json(world, &run)?;
    let reason = block_reason(&status).to_ascii_lowercase();
    ensure!(
        reason.contains("design"),
        "the blocker does not name the design step: {reason}"
    );
    Ok(())
}

fn feature_design_write_ignored(world: &mut World) -> Result<()> {
    world.claude(json!({
        "design-1": {"probes": {"the checkout": {"write": "src/design_wrote.txt"}}},
    }))?;
    let run = world
        .run_spec_to(&feature_design_spec(), "VERIFIED")
        .context("a design attempt that wrote a file stopped the feature run")?;
    let builders = ensure_attempts(world, &run, "builder", 1)?;
    let build_brief = brief(world, &run, &builders[0])?;
    ensure!(
        build_brief.contains("## Design"),
        "the feature run did not keep a design after the design attempt wrote:\n{build_brief}"
    );
    let designs = ensure_attempts(world, &run, "design", 1)?;
    let probes = world.attempt(&run, &designs[0]).join("tmp/probes.json");
    let probes: Value = serde_json::from_str(&std::fs::read_to_string(probes)?)?;
    ensure!(
        probes == json!({"the checkout": "denied"}),
        "the cage let the worker of a design write: {probes}"
    );
    let files = head_files(world, &run)?;
    ensure!(
        !files.iter().any(|path| path == "src/design_wrote.txt"),
        "the design step left src/design_wrote.txt in the branch: {files:?}"
    );
    Ok(())
}

/// Run a spec and kill hStack while the first worker of `step` waits.
fn kill_first_step(
    world: &mut World,
    spec: &Spec,
    step: &str,
) -> Result<(Run, factory_scenarios::Held)> {
    world.write_config()?;
    let path = world.write_spec(spec)?;
    let held = world.kill_in_step_after_beat(&["run", &path])?;
    let run = world.newest_run()?;
    ensure!(
        run.state == "EXECUTING",
        "killed in the {step} step, but the run is {}",
        run.state
    );
    let status = status_json(world, &run)?;
    ensure!(
        status["step"] == step,
        "killed in the {step} step, but status shows step {}",
        status["step"]
    );
    let folder = if step == "build" { "builder" } else { step };
    ensure_attempts(world, &run, folder, 1)?;
    Ok((run, held))
}

fn feature_design_killed_after_refusal(world: &mut World) -> Result<()> {
    let spec = feature_design_spec();
    world.claude(json!({
        "design-1": {"design": design_with_file("src/missing.txt", "edit")},
        "builder-1": {"hold": true},
    }))?;
    let (run, held) = kill_first_step(world, &spec, "build")?;
    ensure_attempts(world, &run, "design", 2)?;
    ensure_attempts(world, &run, "builder", 1)?;
    let status = status_json(world, &run)?;
    ensure!(
        status["fix_rounds_used"] == 1,
        "the refused design used {} fix rounds, expected 1",
        status["fix_rounds_used"]
    );
    world.claude(json!({}))?;
    let run = world.then(0, "resume", &run, "VERIFIED")?;
    held.check_stopped()?;
    ensure_attempts(world, &run, "design", 2)?;
    ensure_attempts(world, &run, "builder", 2)?;
    let brief = brief(world, &run, "builder-2")?;
    ensure!(
        brief.contains("## Design"),
        "the builder after resume did not receive the accepted design:\n{brief}"
    );
    Ok(())
}

fn feature_kills(world: &mut World) -> Result<()> {
    let spec = feature_design_spec();
    world.claude(json!({"design-1": {"hold": true}}))?;
    let (run, held) = kill_first_step(world, &spec, "design")?;
    world.claude(json!({}))?;
    let run = world.then(0, "resume", &run, "VERIFIED")?;
    held.check_stopped()?;
    ensure_attempts(world, &run, "design", 2)?;
    ensure_attempts(world, &run, "builder", 1)?;

    world.claude(json!({"builder-1": {"hold": true}}))?;
    let (run, held) = kill_first_step(world, &spec, "build")?;
    ensure_attempts(world, &run, "design", 1)?;
    ensure_attempts(world, &run, "builder", 1)?;
    world.claude(json!({}))?;
    let run = world.then(0, "resume", &run, "VERIFIED")?;
    held.check_stopped()?;
    ensure_attempts(world, &run, "design", 1)?;
    ensure_attempts(world, &run, "builder", 2)?;
    Ok(())
}

fn refactoring_kills(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    let spec = playbook_spec("refactoring");
    world.claude(json!({
        "test-1": {"edits": {"tests/new.test.txt": "hello\n"}, "hold": true},
        "test-2": {"edits": {"tests/new.test.txt": "hello\n"}},
    }))?;
    let (run, held) = kill_first_step(world, &spec, "test")?;
    world.claude(json!({"test-2": {"edits": {"tests/new.test.txt": "hello\n"}}}))?;
    let run = world.then(0, "resume", &run, "VERIFIED")?;
    held.check_stopped()?;
    ensure_attempts(world, &run, "test", 2)?;
    ensure_attempts(world, &run, "builder", 1)?;

    world.claude(json!({
        "test-1": {"edits": {"tests/new.test.txt": "hello\n"}},
        "builder-1": {"hold": true},
    }))?;
    let (run, held) = kill_first_step(world, &spec, "build")?;
    ensure_attempts(world, &run, "test", 1)?;
    ensure_attempts(world, &run, "builder", 1)?;
    world.claude(json!({}))?;
    let run = world.then(0, "resume", &run, "VERIFIED")?;
    held.check_stopped()?;
    ensure_attempts(world, &run, "test", 1)?;
    ensure_attempts(world, &run, "builder", 2)?;
    Ok(())
}

fn bug_fix_kills(world: &mut World) -> Result<()> {
    install_test_repo(world, None)?;
    let spec = playbook_spec("bug-fix");
    world.claude(json!({
        "test-1": {"edits": {"tests/new.test.txt": "hello world\n"}, "hold": true},
        "test-2": {"edits": {"tests/new.test.txt": "hello world\n"}},
    }))?;
    let (run, held) = kill_first_step(world, &spec, "test")?;
    world.claude(json!({"test-2": {"edits": {"tests/new.test.txt": "hello world\n"}}}))?;
    let run = world.then(0, "resume", &run, "VERIFIED")?;
    held.check_stopped()?;
    ensure_attempts(world, &run, "test", 2)?;
    ensure_attempts(world, &run, "builder", 1)?;

    world.claude(json!({
        "test-1": {"edits": {"tests/new.test.txt": "hello world\n"}},
        "builder-1": {"hold": true},
    }))?;
    let (run, held) = kill_first_step(world, &spec, "build")?;
    ensure_attempts(world, &run, "test", 1)?;
    ensure_attempts(world, &run, "builder", 1)?;
    world.claude(json!({}))?;
    let run = world.then(0, "resume", &run, "VERIFIED")?;
    held.check_stopped()?;
    ensure_attempts(world, &run, "test", 1)?;
    ensure_attempts(world, &run, "builder", 2)?;
    Ok(())
}
