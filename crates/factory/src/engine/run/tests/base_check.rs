use std::path::Path;

use serde_json::{Value, json};

use crate::engine::run::tests::rig::{APP, BAD, File, GOOD, Item, Repo, Rig, argv};
use crate::engine::run::tests::workers::{Builder, Review, Verifier, edit};
use crate::gates::run_tier1_commands;
use crate::git::testing::{shell, write};
use crate::os::testing::set_mode;
use crate::types::{
    Argv, CommandResult, CommitId, Ended, EventKind, EventRecord, GateName, RunRecord, RunState,
};

/// Each step fails if the app file names it after `bad-`, and hangs after `hang-`.
const STEP: File = (
    "step.sh",
    "if grep -q \"hang-$1\" src/app.txt; then sleep 60; fi\n! grep -q \"bad-$1\" src/app.txt\n",
);

fn step(name: &str) -> Vec<String> {
    argv(&["sh", "step.sh", name])
}

fn rig_with_steps() -> Option<Rig> {
    let rig = Rig::new()?;
    rig.push_upstream(STEP);
    rig.configure(&Repo {
        tier1: ["format", "lint", "tests"].map(step).to_vec(),
        ..Repo::default()
    });
    Some(rig)
}

fn builds(heads: &[&'static str]) -> Builder<'static> {
    let builds = heads.iter().map(|text| edit(&[(APP, *text)]));
    builds.fold(Builder::new(), Builder::edits)
}

/// The commit and the commands of each check of the base, and those that failed on each red head.
fn checks(rig: &Rig, run: &RunRecord) -> (Vec<Value>, Vec<Value>) {
    let base = rig.results(run, GateName::BaselineTier1);
    assert!(
        base.iter()
            .all(|(sha, _)| *sha == Some(run.base_sha.clone()))
    );
    let base = base
        .into_iter()
        .map(|(_, detail)| detail["commands"].clone());
    let heads = rig.details(run, GateName::HeadTier1).into_iter();
    let heads = heads.filter_map(|mut detail| detail.get_mut("failed_commands").map(Value::take));
    (base.collect(), heads.collect())
}

#[test]
fn a_green_base_is_checked_once_however_many_heads_are_red() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.run(
        &builds(&["BROKEN 0\n", "BROKEN 1\n", "BROKEN 2\n"]),
        &Verifier::new(),
    );
    assert_eq!(run.state, RunState::BlockedCircuitBreaker);
    assert_eq!(
        run.block_reason.as_deref(),
        Some("Tier 1 is red after 2 of 2 fix rounds")
    );
    let head = run.head_sha.clone().unwrap();
    let before = |count: usize| rig.git(&["rev-parse", &format!("{head}~{count}")]);
    let ran: Vec<_> = rig
        .events(&run)
        .into_iter()
        .filter(|event| {
            matches!(
                event.gate(),
                Some(GateName::HeadTier1 | GateName::BaselineTier1)
            )
        })
        .map(|event| event.head_sha.unwrap().to_string())
        .collect();
    let base = run.base_sha.to_string();
    assert_eq!(ran, [before(2), base, before(1), head.to_string()]);
}

/// The next command runs into nothing if the one before it did not end.
#[test]
fn a_command_that_runs_out_of_time_counts_as_failed_and_ends_the_list() {
    let Some(rig) = rig_with_steps() else { return };
    rig.configure(&Repo {
        tier1: ["format", "lint", "tests"].map(step).to_vec(),
        timeout_s: 3,
        ..Repo::default()
    });
    let run = rig.run(&builds(&["hang-lint\n", GOOD.1]), &Verifier::passes());
    assert_eq!((run.state, run.fix_rounds_used), (RunState::Verified, 1));
    let up_to_lint = json!(["sh step.sh format", "sh step.sh lint"]);
    assert_eq!(
        checks(&rig, &run),
        (vec![up_to_lint.clone()], vec![json!(["sh step.sh lint"])])
    );

    rig.push_upstream((APP, "hang-lint\n"));
    let run = rig.run(&builds(&["bad-tests\n"]), &Verifier::new());
    assert_eq!(
        (run.state, run.fix_rounds_used),
        (RunState::BlockedBaseline, 0)
    );
    assert_eq!(
        checks(&rig, &run),
        (vec![up_to_lint], vec![json!(["sh step.sh tests"])])
    );
    assert_eq!(
        rig.details(&run, GateName::BaselineTier1)[0]["passed"],
        false
    );
}

#[test]
fn a_test_command_counts_as_failed_only_if_its_rerun_fails() {
    let Some(rig) = Rig::new() else { return };
    let pytest = "grep -q test-is-red src/app.txt || { grep -q flaky src/app.txt && ! test -e ran; } || exit 0
touch ran
echo 'FAILED tests/test_a.py::test_a'
exit 1
";
    write(&rig.upstream(), "pytest", shell(pytest));
    set_mode(&rig.upstream().join("pytest"), 0o755);
    rig.push_upstream(("tests/test_a.py", ""));
    rig.push_upstream(STEP);
    let pytest = argv(&["./pytest", "-q"]);
    rig.configure(&Repo {
        tier1: vec![step("build"), step("lint"), pytest, step("docs")],
        ..Repo::default()
    });
    for (head, failed, on_base) in [
        ("bad-lint flaky\n", json!(["sh step.sh lint"]), 2),
        (
            "bad-lint test-is-red\n",
            json!(["sh step.sh lint", "./pytest -q"]),
            3,
        ),
    ] {
        let run = rig.run(&builds(&[head, GOOD.1]), &Verifier::passes());
        assert_eq!(run.state, RunState::Verified);
        let all = ["sh step.sh build", "sh step.sh lint", "./pytest -q"];
        let expected = (vec![json!(all[..on_base])], vec![failed]);
        assert_eq!(checks(&rig, &run), expected, "{head}");
        let summary = rig.details(&run, GateName::HeadTier1)[0]["summary"].to_string();
        assert!(summary.contains("1x flake rerun after tests/test_a.py failed"));
    }
}

#[test]
fn a_timeout_counts_as_failed_and_a_rerun_that_passed_does_not() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("test_a.py"), "").unwrap();
    let command = |words: &[&str]| Argv::try_from(argv(words)).unwrap();
    let flaky = command(&["pytest"]);
    let commands = [
        flaky.clone(),
        command(&["lint", "a b"]),
        command(&["slow"]),
        command(&["never"]),
    ];
    let mut ends = [
        (Ended::Exited(1), "FAILED test_a.py::test_a\n"),
        (Ended::Exited(0), ""),
        (Ended::Exited(1), ""),
        (Ended::TimedOut, ""),
    ]
    .into_iter();
    let checkout: &Path = folder.path();
    let result = run_tier1_commands(&commands, &[], checkout, |command| {
        let (end, stdout) = ends.next().expect("no command follows a timeout");
        Ok(CommandResult {
            command: command.clone(),
            end,
            stdout: stdout.to_owned(),
            stderr: String::new(),
            duration_s: 0.1,
        })
    })
    .unwrap();
    assert!(!result.passed());
    assert_eq!(result.commands, ["pytest", "lint 'a b'", "slow"]);
    assert_eq!(result.failed_commands, ["lint 'a b'", "slow"]);
}

/// Commands stand in events, briefs and the pull request as a shell takes them, with each secret
/// hidden, also one between quotes.
#[test]
fn a_secret_in_a_command_reaches_no_record_brief_or_draft() {
    let Some(rig) = Rig::new() else { return };
    let secret = "Qk3vTz8mWp1xLr6dNb4s";
    let script = format!("export PASSWORD='{secret}'; sh step.sh lint");
    let last = format!("it's {secret}");
    let lint = argv(&["sh", "-c", &script, "lint", "--password", &last]);
    let build = argv(&["sh", "step.sh", "two words", "$HOME"]);
    rig.push_upstream(STEP);
    rig.push_upstream((APP, "bad-lint\n"));
    rig.configure(&Repo {
        tier1: vec![build, lint.clone(), step("tests")],
        ..Repo::default()
    });
    let item = Item {
        allowed_failing_base_commands: vec![crate::pystr::shell_join(
            lint.iter().map(String::as_str),
        )],
        ..Item::default()
    };
    let (builder, verifier) = (builds(&["bad-tests\n", GOOD.1]), Verifier::passes());
    let run = rig.try_run(&item, &builder, &verifier).unwrap();
    assert_eq!((run.state, run.fix_rounds_used), (RunState::Verified, 1));

    let (base, heads) = checks(&rig, &run);
    assert_eq!(base.len(), 1);
    assert_eq!(base[0][0], "sh step.sh 'two words' '$HOME'");
    assert!(base[0][1].to_string().contains("sh step.sh lint"));
    assert_eq!(heads, [json!(["sh step.sh tests"])]);
    let mut texts = [builder.briefs(), verifier.briefs()].concat();
    texts.push(rig.draft(&run).unwrap());
    assert_eq!(texts.len(), 4);
    for text in &texts {
        assert!(
            text.contains("sh step.sh lint") && !text.contains(secret),
            "{text}"
        );
    }
    // The config itself names the command.
    let config = rig.home.repo_config(&"widgets".parse().unwrap());
    assert_eq!(rig.traces(secret), [config]);

    // A red head names the command too, and the base check still finds it by that name.
    rig.push_upstream((APP, "hello\n"));
    let builder = builds(&["bad-lint\n", "bad-lint again\n", GOOD.1]);
    let run = rig.run(&builder, &Verifier::passes());
    assert_eq!((run.state, run.fix_rounds_used), (RunState::Verified, 2));
    let (base, heads) = checks(&rig, &run);
    assert_eq!(base.len(), 1);
    assert_eq!(base[0].as_array().unwrap().len(), 2);
    assert_eq!(heads, [json!([base[0][1]]), json!([base[0][1]])]);
}

/// A head that is red on record stays red, and only the base is checked.
#[test]
fn a_kill_during_the_base_check_buys_no_second_try() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.run(
        &builds(&[BAD.1]).acts(|request| Ok(edit(&[]).make(request))),
        &Verifier::new(),
    );
    assert_eq!(run.state, RunState::BlockedCircuitBreaker);
    let events = rig.events(&run);
    let red = events
        .iter()
        .position(|event| event.gate() == Some(GateName::HeadTier1))
        .unwrap();
    rig.rewind(&run, red + 1, 1);
    let builder = builds(&[GOOD.1]);
    let resumed = rig.resume(&run.run_id, &builder, &Verifier::new().says(Review::pass()));
    let resumed = resumed.unwrap();
    assert_eq!(
        (resumed.state, resumed.fix_rounds_used),
        (RunState::Verified, 1)
    );
    assert!(builder.briefs()[0].contains("src/app.txt is BROKEN"));
    assert_eq!(rig.results(&run, GateName::BaselineTier1).len(), 1);
    let heads = rig.results(&run, GateName::HeadTier1);
    let heads: Vec<_> = heads.iter().map(|(sha, _)| sha.clone()).collect();
    assert_eq!(heads, [run.head_sha, resumed.head_sha]);
}

/// The spec lets a command fail on the base. The change must still make it pass.
#[test]
fn a_command_that_may_fail_on_the_base_may_not_fail_on_the_head() {
    let Some(rig) = rig_with_steps() else { return };
    rig.push_upstream((APP, "bad-lint\n"));
    let item = Item {
        allowed_failing_base_commands: vec!["sh step.sh lint".to_owned()],
        ..Item::default()
    };
    let builder = builds(&["bad-lint again\n", GOOD.1]);
    let run = rig.try_run(&item, &builder, &Verifier::passes()).unwrap();
    assert_eq!((run.state, run.fix_rounds_used), (RunState::Verified, 1));
    let (_, heads) = checks(&rig, &run);
    assert_eq!(heads, [json!(["sh step.sh lint"])]);
}

/// Makes the run what a kill before its first check of a head would leave.
fn stop_before_tier1(rig: &Rig, run: &RunRecord) -> CommitId {
    let events = rig.events(run);
    let mut states = events.iter().map(|event| event.to_state);
    let checking = states.position(|state| state == Some(RunState::Tier1Checking));
    rig.rewind(run, checking.unwrap() + 1, 1);
    let stopped = rig.last_run();
    assert_eq!(stopped.state, RunState::Tier1Checking);
    stopped.head_sha.unwrap()
}

/// Writes down a result as the hStack of a version did, which may leave out fields.
fn note(rig: &Rig, run: &RunRecord, gate: GateName, on: &CommitId, passed: bool, more: &Value) {
    let result = json!({"gate": gate, "passed": passed, "summary": "Tier 1 as it was"});
    let mut detail = result.as_object().unwrap().clone();
    detail.extend(more.as_object().unwrap().clone());
    let ledger = rig.ledger();
    ledger
        .record_event(&run.run_id, EventKind::GateResult, Some(on), detail)
        .unwrap();
}

#[test]
fn a_resume_reads_from_the_ledger_how_far_the_base_check_goes() {
    let Some(rig) = rig_with_steps() else { return };
    let run = rig.run(&builds(&["bad-lint\n", GOOD.1]), &Verifier::passes());
    let names = |names: &[&str]| names.iter().map(|&name| step(name).join(" ")).collect();
    let all: Vec<String> = names(&["format", "lint", "tests"]);
    let up_to_lint: Vec<String> = names(&["format", "lint"]);
    let nothing = Vec::new();

    let older = json!({});
    let full = json!({"commands": all});
    let part = json!({"commands": up_to_lint});
    // The config has lost this command since.
    let gone = json!({"failed_commands": ["sh gone.sh", "sh step.sh format"]});
    let linted = json!({"failed_commands": ["sh step.sh lint"]});
    for (head, base, still_to_check) in [
        (Some(&older), None, &all),
        (Some(&older), Some((true, &part)), &all),
        (Some(&older), Some((true, &full)), &nothing),
        (Some(&older), Some((true, &older)), &nothing),
        (Some(&gone), None, &all),
        (Some(&gone), Some((true, &part)), &all),
        (Some(&gone), Some((true, &full)), &nothing),
        (Some(&linted), None, &up_to_lint),
        (Some(&linted), Some((true, &part)), &nothing),
        (Some(&linted), Some((false, &part)), &up_to_lint),
        (Some(&linted), Some((true, &older)), &nothing),
        (Some(&linted), Some((false, &older)), &up_to_lint),
        // Versions before 0.2 checked the base before the builder began.
        (None, Some((true, &older)), &nothing),
    ] {
        let case = format!("{head:?} {base:?}");
        let red = stop_before_tier1(&rig, &run);
        if let Some((passed, more)) = base {
            note(
                &rig,
                &run,
                GateName::BaselineTier1,
                &run.base_sha,
                passed,
                more,
            );
        }
        if let Some(more) = head {
            note(&rig, &run, GateName::HeadTier1, &red, false, more);
        }
        let resumed = rig
            .resume(&run.run_id, &builds(&[GOOD.1]), &Verifier::passes())
            .unwrap();
        assert_eq!(
            (resumed.state, resumed.fix_rounds_used),
            (RunState::Verified, 1),
            "{case}"
        );
        let on_base = rig.details(&run, GateName::BaselineTier1);
        let checked: Vec<_> = on_base[usize::from(base.is_some())..]
            .iter()
            .map(|detail| detail["commands"].clone())
            .collect();
        let expected = if still_to_check.is_empty() {
            vec![]
        } else {
            vec![json!(still_to_check)]
        };
        assert_eq!(checked, expected, "{case}");
        // What is on record about a head stands.
        let heads = rig.results(&run, GateName::HeadTier1).into_iter();
        let heads: Vec<_> = heads.map(|(sha, _)| sha.unwrap()).collect();
        assert_eq!(heads, [red, resumed.head_sha.unwrap()], "{case}");
    }
}

/// A check without a list of commands counts for each red head that follows.
#[test]
fn a_base_check_of_an_older_hstack_counts_for_the_whole_run() {
    let Some(rig) = rig_with_steps() else { return };
    let run = rig.run(&builds(&["bad-lint\n", GOOD.1]), &Verifier::passes());
    for old_base in [true, false] {
        let red = stop_before_tier1(&rig, &run);
        note(&rig, &run, GateName::HeadTier1, &red, false, &json!({}));
        if old_base {
            note(
                &rig,
                &run,
                GateName::BaselineTier1,
                &run.base_sha,
                true,
                &json!({}),
            );
        }
        let builder = builds(&["bad-tests\n", GOOD.1]);
        let resumed = rig
            .resume(&run.run_id, &builder, &Verifier::passes())
            .unwrap();
        assert_eq!(
            (resumed.state, resumed.fix_rounds_used),
            (RunState::Verified, 2)
        );
        assert!(builder.briefs()[0].contains("Tier 1 as it was"));
        let on_base = rig.details(&run, GateName::BaselineTier1);
        assert_eq!(on_base.len(), 1);
        let whole = json!(["format", "lint", "tests"].map(|name| step(name).join(" ")));
        let expected = if old_base { Value::Null } else { whole };
        assert_eq!(on_base[0]["commands"], expected);
    }
}

/// Their secrets differ and are masked, so the ledger holds the same text for both.
#[test]
fn of_two_commands_with_the_same_recorded_form_the_later_one_counts() {
    let Some(rig) = rig_with_steps() else { return };
    let secrets = [
        "ghp_FirstBaseCheck0123456789abcdefghi",
        "ghp_OtherBaseCheck0123456789abcdefghi",
    ];
    let [first, second] = secrets.map(|secret| {
        let token = format!("--token={secret}");
        argv(&["sh", "step.sh", "lint", &token])
    });
    rig.configure(&Repo {
        tier1: vec![first, step("tests"), second, step("format")],
        ..Repo::default()
    });
    let builder = builds(&["bad-tests\n", "bad-lint\n", "still bad-lint\n"]);
    let run = rig.run(&builder, &Verifier::new());
    assert_eq!(run.state, RunState::BlockedCircuitBreaker);
    let (base, _) = checks(&rig, &run);
    let lint = "sh step.sh lint '--token=[REDACTED]'";
    let tests = "sh step.sh tests";
    assert_eq!(base, [json!([lint, tests]), json!([lint, tests, lint])]);
    let config = rig.home.repo_config(&"widgets".parse().unwrap());
    for secret in secrets {
        assert_eq!(rig.traces(secret), std::slice::from_ref(&config));
    }
}

/// The spec lets the lint fail, so the builder has to see how it fails there.
#[test]
fn a_command_that_the_config_gained_checks_the_whole_base_of_a_listed_spec() {
    let Some(rig) = rig_with_steps() else { return };
    rig.push_upstream((APP, "bad-lint\n"));
    let item = Item {
        allowed_failing_base_commands: vec!["sh step.sh lint".to_owned()],
        ..Item::default()
    };
    let run = rig.try_run(&item, &builds(&["bad-late\n"]), &Verifier::passes());
    let run = run.unwrap();
    assert_eq!(run.state, RunState::Verified);
    stop_before_tier1(&rig, &run);
    let steps = ["late", "format", "lint", "tests"].map(step);
    rig.configure(&Repo {
        tier1: steps.to_vec(),
        ..Repo::default()
    });
    let builder = builds(&[GOOD.1]);
    let resumed = rig
        .resume(&run.run_id, &builder, &Verifier::passes())
        .unwrap();
    assert_eq!(
        (resumed.state, resumed.fix_rounds_used),
        (RunState::Verified, 1)
    );
    let (base, heads) = checks(&rig, &run);
    let steps = steps.map(|step| step.join(" "));
    assert_eq!(base, [json!(steps[1..]), json!(steps)]);
    assert_eq!(heads, [json!([steps[0]])]);
    assert!(builder.briefs()[0].contains("### `sh step.sh lint`"));
}

/// A kill comes after the result of a green head. Before the review starts nothing has used that
/// result yet, so the commands of today run. The review takes what is on record.
#[test]
fn a_green_head_on_record_is_checked_again_until_its_review_has_started() {
    let Some(rig) = rig_with_steps() else { return };
    let run = rig.run(&builds(&["bad-late\n"]), &Verifier::passes());
    assert_eq!(run.state, RunState::Verified);
    let events = rig.events(&run);
    let mut gates = events.iter().map(EventRecord::gate);
    let green = gates.position(|gate| gate == Some(GateName::HeadTier1));
    let green = green.unwrap() + 1;
    rig.configure(&Repo {
        tier1: ["format", "lint", "tests", "late"].map(step).to_vec(),
        ..Repo::default()
    });
    let heads = || {
        let heads = rig.results(&run, GateName::HeadTier1).into_iter();
        let heads = heads.map(|(sha, detail)| (sha, detail["passed"].clone()));
        heads.collect::<Vec<_>>()
    };
    let first = (run.head_sha.clone(), json!(true));

    rig.rewind(&run, green + 1, 1);
    assert_eq!(rig.last_run().state, RunState::Tier3Reviewing);
    let verifier = Verifier::passes();
    let resumed = rig.resume(&run.run_id, &Builder::new(), &verifier).unwrap();
    assert_eq!(
        (resumed.state, &resumed.head_sha),
        (RunState::Verified, &run.head_sha)
    );
    assert_eq!(heads(), std::slice::from_ref(&first));
    let summary = rig.details(&run, GateName::HeadTier1).remove(0)["summary"].take();
    assert!(verifier.briefs()[0].contains(summary.as_str().unwrap()));

    rig.rewind(&run, green, 1);
    assert_eq!(rig.last_run().state, RunState::Tier1Checking);
    let resumed = rig
        .resume(&run.run_id, &builds(&[GOOD.1]), &Verifier::passes())
        .unwrap();
    assert_eq!(
        (resumed.state, resumed.fix_rounds_used),
        (RunState::Verified, 1)
    );
    let red = (run.head_sha.clone(), json!(false));
    assert_eq!(heads(), [first, red, (resumed.head_sha, json!(true))]);
}
