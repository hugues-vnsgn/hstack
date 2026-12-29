//! A bug fix and a refactoring begin with a test, which the later builder cannot change.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::drivers::{BuilderRequest, DriverError};
use crate::engine::run::tests::rig::{
    APP, BAD, File, GOOD, HALF, Item, Repo, Rig, argv, ends_first_step,
};
use crate::engine::run::tests::workers::{Builder, Edit, Review, Verifier, edit, workers};
use crate::engine::run_work_item;
use crate::git::testing::{files_in, write};
use crate::os::testing::make_link;
use crate::rules::{self, Rules};
use crate::types::{
    BuilderEnd, CommitId, DriverName, EventRecord, GateName, Language, Playbook, Progress,
    RulesStamp, RunRecord, RunState, Step, Vendor, VerifierEnd,
};

/// Runs every test of the repository. One fails if it ends with another code than 0.
const RUN_TESTS: File = (
    "run-tests.sh",
    "for test in tests/*.test.sh; do\n  sh \"$test\" || { echo \"$test failed\" >&2; exit 1; }\ndone\n",
);
const OLD_TEST: File = ("tests/old.test.sh", "test -f src/app.txt\n");

/// Red on the base, and green with [`GOOD`].
const WANTS_WORLD: File = ("tests/world.test.sh", "grep -q 'hello world' src/app.txt\n");
/// Green on the base and with [`GOOD`].
const WANTS_HELLO: File = ("tests/hello.test.sh", "grep -q 'hello' src/app.txt\n");
const NO_TEST: File = ("tests/none.test.sh", "false\n");

const TESTS: &str = "sh run-tests.sh";

fn repo() -> Repo {
    Repo {
        tier1: vec![argv(&["sh", "check.sh"]), argv(&["sh", "run-tests.sh"])],
        ..Repo::default()
    }
}

fn rig() -> Option<Rig> {
    let rig = Rig::new()?;
    rig.push_upstream(OLD_TEST);
    rig.push_upstream(RUN_TESTS);
    rig.configure(&repo());
    Some(rig)
}

fn item(playbook: Playbook) -> Item {
    Item {
        playbook,
        design: playbook == Playbook::Feature,
        ..Item::default()
    }
}

fn builds(edits: &[Edit]) -> Builder<'static> {
    edits.iter().cloned().fold(Builder::new(), Builder::edits)
}

impl Rig {
    fn play(
        &self,
        playbook: Playbook,
        builder: &Builder<'_>,
        verifier: &Verifier<'_>,
    ) -> RunRecord {
        self.try_run(&item(playbook), builder, verifier).unwrap()
    }

    /// The `first_step` events, without the text of each summary.
    fn first_steps(&self, run: &RunRecord) -> Vec<(Option<CommitId>, bool)> {
        let results = self.results(run, GateName::FirstStep).into_iter();
        results
            .map(|(sha, detail)| (sha, detail["passed"].as_bool().unwrap()))
            .collect()
    }

    /// The folder names of the attempts, in the order in which they ran.
    fn folders(&self, run: &RunRecord) -> Vec<String> {
        let attempts = self.attempts(run).into_iter();
        attempts
            .map(|attempt| attempt.artifact_dir.rsplit('/').next().unwrap().to_owned())
            .collect()
    }

    fn parent(&self, commit: &CommitId) -> String {
        self.git(&["rev-parse", &format!("{commit}^")])
    }
}

use RunState::{
    BaselineChecking, BlockedBaseline, BlockedBuilderQuota, BlockedCircuitBreaker, BlockedDiffGate,
    DiffGate, Executing, FailedWorker, Intake, Tier1Checking, Tier3Reviewing, Verified,
};

#[test]
fn a_bug_fix_starts_with_a_test_that_shows_the_bug() {
    let Some(rig) = rig() else { return };
    let builder = builds(&[edit(&[WANTS_WORLD]), edit(&[GOOD])]);
    let verifier = Verifier::passes();
    let run = rig.play(Playbook::BugFix, &builder, &verifier);
    assert_eq!(run.state, Verified, "{:?}", run.block_reason);
    assert_eq!(
        rig.path(&run),
        [
            Intake,
            BaselineChecking,
            Executing,
            DiffGate,
            Tier1Checking,
            Executing,
            DiffGate,
            Tier1Checking,
            Tier3Reviewing,
            Verified
        ]
    );
    assert_eq!(run.fix_rounds_used, 0);
    let attempts = rig.attempts(&run);
    let (step_sha, head) = (attempts[0].head_sha.clone().unwrap(), run.head_sha.clone());
    assert_eq!(
        run.progress,
        Some(Progress::BuildBugFix {
            step_sha: step_sha.clone()
        })
    );
    assert_eq!(rig.folders(&run), ["test-1", "builder-1", "verifier-1"]);
    let steps: Vec<_> = attempts.iter().map(|attempt| attempt.step).collect();
    assert_eq!(steps, [Some(Step::Test), Some(Step::Build), None]);

    // The commit of the test stays in the branch, below that of the fix.
    assert_eq!(rig.parent(&head.unwrap()), step_sha.as_str());
    assert_eq!(rig.parent(&step_sha), run.base_sha.as_str());
    let briefs = builder.briefs();
    let lines = |brief: &str, line: &str| brief.lines().any(|found| found == line);
    assert!(
        briefs[0].contains("must fail on the code as it is") && briefs[0].contains("`**/tests/**`")
    );
    // That sentence would let it make the whole change.
    assert!(!briefs[0].contains("Leave only the edits the spec needs"));
    assert!(
        lines(&briefs[1], "- `tests/world.test.sh`"),
        "{}",
        briefs[1]
    );
    assert!(briefs[1].contains("Leave only the edits the spec needs"));
    let diff = &verifier.briefs()[0];
    assert!(diff.contains("tests/world.test.sh") && diff.contains("+hello world"));

    let base = rig.results(&run, GateName::BaselineTier1);
    assert_eq!(base.len(), 1);
    assert_eq!(base[0].0.as_ref(), Some(&run.base_sha));
    assert_eq!(base[0].1["commands"], json!(["sh check.sh", TESTS]));
    let shown = rig.results(&run, GateName::FirstStep);
    assert_eq!(shown.len(), 1);
    let (sha, mut detail) = shown[0].clone();
    assert_eq!(sha, Some(step_sha));
    let summary = detail["summary"].take();
    let summary = summary.as_str().unwrap();
    assert_eq!(
        detail,
        json!({"gate": "first_step", "passed": true, "playbook": "bug-fix", "summary": null})
    );
    let (first, _) = summary.split_once('\n').unwrap();
    assert!(
        first.contains("`sh run-tests.sh`") && !first.contains("check.sh"),
        "{first}"
    );
    assert!(summary.contains("tests/world.test.sh failed"), "{summary}");
}

#[test]
fn a_refactoring_starts_with_a_test_that_already_passes() {
    let Some(rig) = rig() else { return };
    let builder = builds(&[edit(&[WANTS_HELLO]), edit(&[GOOD])]);
    let run = rig.play(Playbook::Refactoring, &builder, &Verifier::passes());
    assert_eq!(run.state, Verified, "{:?}", run.block_reason);
    let step_sha = rig.attempts(&run)[0].head_sha.clone().unwrap();
    assert_eq!(
        run.progress,
        Some(Progress::BuildRefactoring {
            step_sha: step_sha.clone()
        })
    );
    assert_eq!(rig.folders(&run), ["test-1", "builder-1", "verifier-1"]);
    let shown = rig.results(&run, GateName::FirstStep);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].0, Some(step_sha));
    assert_eq!(shown[0].1["passed"], true);
    assert_eq!(shown[0].1["playbook"], "refactoring");
    assert!(
        shown[0].1["summary"]
            .as_str()
            .unwrap()
            .contains("Tier 1 PASS")
    );
    let briefs = builder.briefs();
    assert!(
        briefs[0].contains("must pass on the code as it is"),
        "{}",
        briefs[0]
    );
    assert!(
        briefs[1].contains("\n- `tests/hello.test.sh`\n"),
        "{}",
        briefs[1]
    );
    // A green commit says enough about the base.
    assert!(rig.results(&run, GateName::BaselineTier1).is_empty());
}

/// A green test does not show a bug, and a red one does not say what the code does.
#[test]
fn a_test_that_does_not_show_what_it_must_goes_back_to_its_builder() {
    let Some(rig) = rig() else { return };
    for (playbook, wrong, right, said, state) in [
        (
            Playbook::BugFix,
            WANTS_HELLO,
            WANTS_WORLD,
            "Tier 1 PASS",
            "Step test does not show the bug",
        ),
        (
            Playbook::Refactoring,
            WANTS_WORLD,
            WANTS_HELLO,
            "tests/world.test.sh failed",
            "Tier 1 is red in step test",
        ),
    ] {
        // The second attempt goes on from the commit of the first one.
        let repaired = edit(&[(wrong.0, right.1)]);
        let builder = builds(&[
            edit(&[wrong]),
            repaired.clone(),
            edit(&[BAD]),
            edit(&[GOOD]),
        ]);
        let run = rig.play(playbook, &builder, &Verifier::passes());
        assert_eq!(run.state, Verified, "{:?}", run.block_reason);
        assert_eq!(run.fix_rounds_used, 2);
        assert_eq!(
            rig.folders(&run),
            ["test-1", "test-2", "builder-1", "builder-2", "verifier-1"]
        );
        let commits: Vec<_> = rig.attempts(&run).into_iter().map(|a| a.head_sha).collect();
        assert_eq!(
            rig.first_steps(&run),
            [(commits[0].clone(), false), (commits[1].clone(), true)]
        );
        assert_eq!(
            run.progress.as_ref().unwrap().step_sha(),
            commits[1].as_ref()
        );
        let briefs = builder.briefs();
        assert!(!briefs[0].contains("## Fix round"));
        let failed = format!(
            "The step `test` failed on `{}`.",
            commits[0].as_ref().unwrap()
        );
        assert!(briefs[1].contains(&failed), "{}", briefs[1]);
        assert!(briefs[1].contains(said), "{}", briefs[1]);
        // Else the rules of the step would forbid the repair.
        let own_files = "The files that it added are in your checkout. You may change them.";
        assert!(briefs[1].contains(own_files), "{}", briefs[1]);
        // The build is a new step, so it does not hear of the rounds before it.
        assert!(!briefs[2].contains("## Fix round"), "{}", briefs[2]);
        assert!(briefs[3].contains("Tier 1 failed on `"), "{}", briefs[3]);

        let builder = builds(&[
            edit(&[wrong]),
            edit(&[(wrong.0, wrong_again(wrong.1, 1))]),
            edit(&[(wrong.0, wrong_again(wrong.1, 2))]),
        ]);
        let run = rig.play(playbook, &builder, &Verifier::new());
        assert_eq!((run.state, run.fix_rounds_used), (BlockedCircuitBreaker, 2));
        assert_eq!(
            run.block_reason,
            Some(format!("{state} after 2 of 2 fix rounds"))
        );
        assert_eq!(run.progress, Some(Progress::First(playbook)));
        assert_eq!(rig.folders(&run), ["test-1", "test-2", "test-3"]);
    }
}

/// The same test with other text.
fn wrong_again(test: &str, round: usize) -> &'static str {
    format!("# round {round}\n{test}").leak()
}

/// The builder has neither Git nor a tool that deletes, so it could not take such a change back.
#[test]
fn a_first_step_that_changes_more_than_new_tests_starts_again_from_the_base() {
    let Some(rig) = rig() else { return };
    rig.push_upstream(("src/gone.txt", "gone\n"));
    rig.push_upstream(("src/kept.test.sh", "true\n"));
    // Upper and lower case count, so this is no file of the pattern `**/*Test.*`.
    let contest: File = ("src/contest.rs", "contest\n");
    let weaker: File = ("src/kept.test.sh", "\n");
    let first = edit(&[WANTS_WORLD, GOOD, contest, weaker]).deletes("src/gone.txt");
    let found = std::cell::RefCell::default();
    let builder = Builder::new()
        .edits(first)
        .acts(|request| {
            *found.borrow_mut() = files_in(request.cwd);
            Ok(edit(&[WANTS_WORLD]).make(request))
        })
        .edits(edit(&[GOOD]));
    let run = rig.play(Playbook::BugFix, &builder, &Verifier::passes());
    assert_eq!(run.state, Verified, "{:?}", run.block_reason);
    assert_eq!(run.fix_rounds_used, 1);
    assert_eq!(*found.borrow(), files_in(&rig.upstream()));
    let first = rig.attempts(&run)[0].head_sha.clone();
    let steps = rig.first_steps(&run);
    assert_eq!(steps[0], (first, false));
    assert_eq!(steps.len(), 2);
    let brief = &builder.briefs()[1];
    for named in [
        "src/app.txt was edited",
        "src/contest.rs was added",
        "src/gone.txt was deleted",
        "src/kept.test.sh was edited",
    ] {
        assert!(brief.contains(named), "{named}: {brief}");
    }
    let feedback = brief.split_once("## Fix round").unwrap().1;
    assert!(
        feedback.contains("hStack took the whole commit back")
            && !feedback.contains("You may change"),
        "{feedback}"
    );
    assert!(!feedback.contains("tests/world.test.sh"), "{feedback}");
    // Tier 1 never ran on it.
    assert_eq!(rig.results(&run, GateName::HeadTier1).len(), 2);

    let more = |round: &'static str| edit(&[WANTS_WORLD, ("notes.md", round)]);
    let builder = builds(&[more("1\n"), more("2\n"), more("3\n")]);
    let run = rig.play(Playbook::Refactoring, &builder, &Verifier::new());
    assert_eq!((run.state, run.fix_rounds_used), (BlockedCircuitBreaker, 2));
    assert_eq!(
        run.block_reason.as_deref(),
        Some("Step test changed more than new test files after 2 of 2 fix rounds")
    );
    assert_eq!(rig.attempts(&run)[2].head_sha, run.head_sha);
}

/// What it shows is the text of another file, which any later step may change.
#[test]
fn a_link_is_no_test() {
    let Some(rig) = rig() else { return };
    let links = |request: &BuilderRequest<'_>| {
        make_link(
            Path::new("../src/app.txt"),
            &request.cwd.join("tests/link.test.sh"),
        );
        Ok(edit(&[WANTS_WORLD]).make(request))
    };
    let builder = Builder::new()
        .acts(links)
        .edits(edit(&[WANTS_WORLD]))
        .edits(edit(&[GOOD]));
    let run = rig.play(Playbook::BugFix, &builder, &Verifier::passes());
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 1));
    let brief = &builder.briefs()[1];
    assert!(
        brief.contains("\n- tests/link.test.sh was added as a link\n"),
        "{brief}"
    );
    assert!(!brief.contains("tests/world.test.sh"), "{brief}");
}

#[test]
fn the_repo_config_says_where_tests_are() {
    let Some(rig) = rig() else { return };
    rig.configure(&Repo {
        verification: r#"test_paths = ["checks/**"]"#,
        tier1: vec![argv(&[
            "sh",
            "-c",
            "! test -f checks/world.sh || sh checks/world.sh",
        ])],
        ..Repo::default()
    });
    let builder = builds(&[
        edit(&[WANTS_WORLD]),
        edit(&[("checks/world.sh", WANTS_WORLD.1)]),
        edit(&[GOOD]),
    ]);
    let run = rig.play(Playbook::BugFix, &builder, &Verifier::passes());
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 1));
    let briefs = builder.briefs();
    assert!(briefs[0].contains("`checks/**`"), "{}", briefs[0]);
    assert!(briefs[1].contains("tests/world.test.sh was added"));
}

#[test]
fn what_the_diff_gate_refuses_ends_a_first_step_too() {
    let Some(rig) = rig() else { return };
    let builder = builds(&[edit(&[WANTS_WORLD, ("tests/existing.test.txt", "other\n")])]);
    let run = rig.play(Playbook::BugFix, &builder, &Verifier::new());
    assert_eq!(run.state, BlockedDiffGate);
    assert_eq!(
        run.block_reason.as_deref(),
        Some("protected_existing_path tests/existing.test.txt: existing file is protected")
    );
    assert!(rig.first_steps(&run).is_empty());
}

#[test]
fn a_red_base_blocks_the_run_and_uses_no_fix_round() {
    let Some(rig) = rig() else { return };
    // Only the second command is red there.
    rig.push_upstream(NO_TEST);
    for (playbook, builder, path) in [
        // hStack looks before a builder costs something.
        (
            Playbook::BugFix,
            Builder::new(),
            &[Intake, BaselineChecking, BlockedBaseline][..],
        ),
        (
            Playbook::Refactoring,
            builds(&[edit(&[WANTS_HELLO])]),
            &[
                Intake,
                BaselineChecking,
                Executing,
                DiffGate,
                Tier1Checking,
                BlockedBaseline,
            ],
        ),
    ] {
        let run = rig.play(playbook, &builder, &Verifier::new());
        assert_eq!((run.state, run.fix_rounds_used), (BlockedBaseline, 0));
        let reason = format!("Tier 1 is red on {}", run.base_sha);
        assert_eq!(run.block_reason, Some(reason));
        assert!(rig.first_steps(&run).is_empty());
        assert_eq!(rig.path(&run), path);
    }
}

/// A kill came between the result of the base check and the next state of the run.
#[test]
fn a_base_check_on_record_does_not_run_again() {
    let Some(rig) = rig() else { return };
    let green = rig.play(
        Playbook::BugFix,
        &builds(&[edit(&[]).ends(BuilderEnd::Failed)]),
        &Verifier::new(),
    );
    rig.push_upstream(NO_TEST);
    let red = rig.play(Playbook::BugFix, &Builder::new(), &Verifier::new());
    for (run, state) in [(green, FailedWorker), (red, BlockedBaseline)] {
        assert_eq!(run.state, state);
        let events = rig.events(&run);
        let mut gates = events.iter().map(EventRecord::gate);
        let checked = gates.position(|gate| gate == Some(GateName::BaselineTier1));
        rig.rewind(&run, checked.unwrap() + 1, 0);
        assert_eq!(
            rig.ledger().run(&run.run_id).unwrap().state,
            BaselineChecking
        );
        let builder = match state {
            FailedWorker => builds(&[edit(&[]).ends(BuilderEnd::Failed)]),
            _ => Builder::new(),
        };
        let again = rig.resume(&run.run_id, &builder, &Verifier::new()).unwrap();
        assert_eq!(
            (again.state, &again.block_reason),
            (state, &run.block_reason)
        );
        assert_eq!(rig.results(&run, GateName::BaselineTier1).len(), 1);
    }
}

/// The briefs show how such a command failed, also those of a later process.
#[test]
fn a_base_check_on_record_keeps_the_failures_that_the_spec_allows() {
    let Some(rig) = rig() else { return };
    rig.push_upstream(LINT);
    rig.push_upstream(BAD_LINT);
    rig.configure(&with_lint());
    let fails = || builds(&[edit(&[]).ends(BuilderEnd::Failed)]);
    let builder = fails();
    let item = lint_may_fail(Playbook::BugFix);
    let run = rig.try_run(&item, &builder, &Verifier::new()).unwrap();
    let events = rig.events(&run);
    let mut gates = events.iter().map(EventRecord::gate);
    let checked = gates.position(|gate| gate == Some(GateName::BaselineTier1));
    rig.rewind(&run, checked.unwrap() + 1, 0);
    let later = fails();
    rig.resume(&run.run_id, &later, &Verifier::new()).unwrap();
    assert!(builder.briefs()[0].contains("### `sh lint.sh`"));
    assert_eq!(builder.briefs(), later.briefs());
    assert_eq!(rig.results(&run, GateName::BaselineTier1).len(), 1);
}

/// The whole base has to be green, also behind the command that shows the bug.
#[test]
fn a_bug_fix_checks_every_command_on_the_base() {
    let Some(rig) = rig() else { return };
    rig.push_upstream(("later.sh", "exit 1\n"));
    rig.configure(&Repo {
        tier1: vec![argv(&["sh", "run-tests.sh"]), argv(&["sh", "later.sh"])],
        ..Repo::default()
    });
    let run = rig.play(Playbook::BugFix, &Builder::new(), &Verifier::new());
    assert_eq!(run.state, BlockedBaseline);
    let base = rig.details(&run, GateName::BaselineTier1);
    assert_eq!(base.len(), 1);
    assert_eq!(base[0]["commands"], json!([TESTS, "sh later.sh"]));
}

const LINT: File = ("lint.sh", "! grep -q 'bad-lint' lint.txt tests/*\n");
const BAD_LINT: File = ("lint.txt", "bad-lint\n");

fn with_lint() -> Repo {
    Repo {
        tier1: vec![argv(&["sh", "lint.sh"]), argv(&["sh", "run-tests.sh"])],
        ..Repo::default()
    }
}

fn lint_may_fail(playbook: Playbook) -> Item {
    Item {
        allowed_failing_base_commands: vec!["sh lint.sh".to_owned()],
        ..item(playbook)
    }
}

/// It is red without the bug.
#[test]
fn a_command_that_is_red_on_the_base_shows_no_bug() {
    let Some(rig) = rig() else { return };
    rig.push_upstream(LINT);
    rig.push_upstream(BAD_LINT);
    rig.configure(&with_lint());
    let bad: File = ("tests/lint.test.sh", "true # bad-lint\n");
    let builder = builds(&[
        edit(&[bad]),
        edit(&[(bad.0, WANTS_WORLD.1)]),
        edit(&[GOOD, (BAD_LINT.0, "fine\n")]),
    ]);
    let item = lint_may_fail(Playbook::BugFix);
    let run = rig.try_run(&item, &builder, &Verifier::passes()).unwrap();
    assert_eq!(run.state, Verified, "{:?}", run.block_reason);
    let passed: Vec<bool> = rig.first_steps(&run).into_iter().map(|(_, p)| p).collect();
    assert_eq!(passed, [false, true]);
    // The base was checked before the first builder and never again.
    assert_eq!(rig.results(&run, GateName::BaselineTier1).len(), 1);
    let brief = &builder.briefs()[0];
    assert!(
        brief.contains("cannot show the bug: `sh lint.sh`"),
        "{brief}"
    );
}

/// The spec only allows it to be red. If it passed on the base, a failure is because of the test.
#[test]
fn a_listed_command_that_is_green_on_the_base_shows_the_bug() {
    let Some(rig) = rig() else { return };
    // Red as soon as a test wants the world and the app does not greet it.
    let wants = "! test -f tests/world.test.sh || grep -q 'hello world' src/app.txt\n";
    rig.push_upstream((LINT.0, wants));
    rig.configure(&Repo {
        tier1: vec![argv(&["sh", "lint.sh"])],
        ..Repo::default()
    });
    let builder = builds(&[edit(&[WANTS_WORLD]), edit(&[GOOD])]);
    let item = lint_may_fail(Playbook::BugFix);
    let run = rig.try_run(&item, &builder, &Verifier::passes()).unwrap();
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 0));
    let shown = rig.details(&run, GateName::FirstStep).remove(0);
    let summary = shown["summary"].as_str().unwrap();
    assert!(
        summary.starts_with("Red with the new tests and green on the base: `sh lint.sh`."),
        "{summary}"
    );
    let brief = &builder.briefs()[0];
    assert!(!brief.contains("cannot show the bug"), "{brief}");
}

/// The tests cannot repair what is red on the base, and they may not break more.
#[test]
fn a_refactoring_may_keep_what_the_spec_allows_to_be_red_on_the_base() {
    let Some(rig) = rig() else { return };
    rig.push_upstream(LINT);
    rig.push_upstream(BAD_LINT);
    rig.configure(&with_lint());
    let done = edit(&[GOOD, (BAD_LINT.0, "fine\n")]);
    let builder = builds(&[edit(&[WANTS_HELLO]), done.clone()]);
    let item = lint_may_fail(Playbook::Refactoring);
    let run = rig.try_run(&item, &builder, &Verifier::passes()).unwrap();
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 0));
    assert!(!builder.briefs()[0].contains("must pass on the head"));
    assert!(builder.briefs()[1].contains("must pass on the head"));

    rig.push_upstream((BAD_LINT.0, "fine\n"));
    let bad: File = ("tests/lint.test.sh", "true # bad-lint\n");
    let builder = builds(&[edit(&[bad]), edit(&[(bad.0, WANTS_HELLO.1)]), edit(&[GOOD])]);
    let run = rig.try_run(&item, &builder, &Verifier::passes()).unwrap();
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 1));
}

#[test]
fn the_later_builder_cannot_change_the_test() {
    let Some(rig) = rig() else { return };
    let (path, text) = WANTS_WORLD;
    let weaker = "true\n";
    let moved: File = ("tests/moved.test.sh", text);
    for (change, status) in [
        (edit(&[GOOD, (path, weaker)]), "M"),
        (edit(&[GOOD]).deletes(path), "D"),
        (edit(&[GOOD, moved]).deletes(path), "D"),
        // Then the change as a whole is none.
        (edit(&[]).deletes(path), "D"),
    ] {
        let builder = builds(&[edit(&[WANTS_WORLD]), change]);
        let run = rig.play(Playbook::BugFix, &builder, &Verifier::new());
        assert_eq!(run.state, BlockedDiffGate);
        let gate = rig.details(&run, GateName::DiffGate).pop().unwrap();
        let broken = gate["violations"].as_array().unwrap().last().unwrap();
        assert_eq!(broken["rule"], "locked_test");
        assert_eq!(
            (&broken["path"], &broken["status"]),
            (&json!(path), &json!(status))
        );
        let reason = run.block_reason.unwrap();
        assert!(
            reason.contains("locked_test tests/world.test.sh: "),
            "{reason}"
        );
    }

    // Another test may come, also in a fix round.
    let more: File = ("tests/more.test.sh", "true\n");
    let builder = builds(&[
        edit(&[WANTS_WORLD]),
        edit(&[more]),
        edit(&[GOOD, (more.0, "\n")]),
    ]);
    let run = rig.play(Playbook::BugFix, &builder, &Verifier::passes());
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 1));
}

/// The formatter rewrites the test in its own step only.
#[test]
fn the_formatter_leaves_a_locked_test_alone() {
    let Some(rig) = rig() else { return };
    let every_round = "for f in src/app.txt tests/world.test.sh; do echo '# tidy' >> $f; done";
    rig.configure(&Repo {
        format: vec![argv(&["sh", "-c", every_round])],
        ..repo()
    });
    let builder = builds(&[edit(&[WANTS_WORLD]), edit(&[GOOD])]);
    let run = rig.play(Playbook::BugFix, &builder, &Verifier::passes());
    assert_eq!(run.state, Verified, "{:?}", run.block_reason);
    let head = run.head_sha.clone().unwrap();
    let shown = |path: &str| rig.git(&["show", &format!("{head}:{path}")]);
    assert_eq!(shown(APP), "hello world\n# tidy");
    let once = format!("{}# tidy", WANTS_WORLD.1);
    assert_eq!(shown(WANTS_WORLD.0), once);
    let format = rig.details(&run, GateName::Format);
    assert_eq!(format[0]["files"], json!([WANTS_WORLD.0]));
    assert_eq!(format[1]["files"], json!([APP]));
    assert_eq!(format[1]["left_out"], json!([WANTS_WORLD.0]));
    // The owner can do nothing about that in the config.
    let said = format[1]["summary"].as_str().unwrap();
    assert!(
        said.contains("may not change the tests of the first step")
            && !said.contains("config fault"),
        "{said}"
    );
    // The first step ends with what the formatter made.
    let step_sha = run.progress.as_ref().unwrap().step_sha();
    assert_eq!(rig.first_steps(&run), [(step_sha.cloned(), true)]);
    assert_ne!(step_sha, rig.attempts(&run)[0].head_sha.as_ref());
}

/// Edits of a stopped builder go into the next commit.
#[test]
fn a_changed_test_does_not_come_back_with_the_edits_of_a_stopped_builder() {
    let Some(rig) = rig() else { return };
    let stopped = edit(&[HALF, (WANTS_WORLD.0, "true\n")]).ends(BuilderEnd::QuotaExhausted);
    let builder = builds(&[edit(&[WANTS_WORLD]), stopped]);
    let run = rig.play(Playbook::BugFix, &builder, &Verifier::new());
    assert_eq!(run.state, BlockedBuilderQuota);
    let builder = Builder::new().acts(|request| {
        let test = fs::read_to_string(request.cwd.join(WANTS_WORLD.0)).unwrap();
        assert_eq!(test, WANTS_WORLD.1);
        Ok(edit(&[GOOD]).make(request))
    });
    let run = rig
        .resume(&run.run_id, &builder, &Verifier::passes())
        .unwrap();
    assert_eq!(run.state, Verified);
    let returned = rig.details(&run, GateName::UnfinishedWork).pop().unwrap();
    assert_eq!(returned["passed"], false);
    let summary = returned["summary"].as_str().unwrap();
    assert!(
        summary.contains("locked_test tests/world.test.sh"),
        "{summary}"
    );
}

/// The next builder has no tool that could take them back, so it would lose a round for them.
#[test]
fn edits_that_are_no_test_do_not_come_back_in_the_step_test() {
    let Some(rig) = rig() else { return };
    let stopped = edit(&[WANTS_WORLD, GOOD]).ends(BuilderEnd::QuotaExhausted);
    let run = rig.play(Playbook::BugFix, &builds(&[stopped]), &Verifier::new());
    assert_eq!(run.state, BlockedBuilderQuota);
    let builder = Builder::new()
        .acts(|request| {
            assert_eq!(files_in(request.cwd), files_in(&rig.upstream()));
            Ok(edit(&[WANTS_WORLD]).make(request))
        })
        .edits(edit(&[GOOD]));
    let run = rig
        .resume(&run.run_id, &builder, &Verifier::passes())
        .unwrap();
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 0));
    let returned = rig.details(&run, GateName::UnfinishedWork).pop().unwrap();
    assert_eq!(returned["passed"], false);
    assert_eq!(
        returned["summary"],
        "the saved edits did not come back, so the builder starts clean: the step test may only \
         add new files that match test_paths, but src/app.txt was edited"
    );
    assert!(!builder.briefs()[0].contains("## Unfinished edits"));
}

/// The rounds of the first step count for the limit only.
#[test]
fn a_build_without_a_change_is_measured_against_the_test() {
    let Some(rig) = rig() else { return };
    let builder = builds(&[
        edit(&[WANTS_HELLO]),
        edit(&[(WANTS_HELLO.0, WANTS_WORLD.1)]),
        edit(&[]),
    ]);
    let run = rig.play(Playbook::BugFix, &builder, &Verifier::new());
    assert_eq!((run.state, run.fix_rounds_used), (FailedWorker, 1));
    assert_eq!(run.block_reason.as_deref(), Some("builder left no diff"));

    // A fix round of the build that takes the whole change back.
    let builder = builds(&[
        edit(&[WANTS_WORLD]),
        edit(&[BAD]),
        edit(&[(APP, "hello\n")]),
    ]);
    let run = rig.play(Playbook::BugFix, &builder, &Verifier::new());
    assert_eq!(run.state, BlockedCircuitBreaker);
    assert_eq!(
        run.block_reason.as_deref(),
        Some("fix round produced no new commit (Tier 1 is red)")
    );

    let builder = builds(&[edit(&[WANTS_HELLO]), edit(&[])]);
    let run = rig.play(Playbook::BugFix, &builder, &Verifier::new());
    assert_eq!(run.state, BlockedCircuitBreaker);
    assert_eq!(
        run.block_reason.as_deref(),
        Some("fix round produced no new commit (Step test does not show the bug)")
    );
}

#[test]
fn a_hidden_set_runs_before_the_first_builder_and_after_the_build_only() {
    let Some(rig) = rig() else { return };
    let set = rig.home.root().join("holdouts/widgets/greets");
    write(
        &set,
        "files/tests/hidden.sh",
        "grep -qx 'hello world' src/app.txt\n",
    );
    write(
        &set,
        "holdout.toml",
        "files = [\"tests/hidden.sh\"]\ncommands = [[\"sh\", \"tests/hidden.sh\"]]\n",
    );
    let patch = "diff --git a/src/app.txt b/src/app.txt\n--- a/src/app.txt\n+++ b/src/app.txt\n\
                 @@ -1,1 +1,1 @@\n-hello\n+hello world\n";
    write(&set, "reference.patch", patch);
    let item = Item {
        hidden_sets: &["greets"],
        ..item(Playbook::BugFix)
    };
    let builder = Builder::new()
        .acts(|request| {
            let own_check = rig.results(&rig.last_run(), GateName::HoldoutReference);
            assert_eq!(own_check.len(), 1);
            Ok(edit(&[WANTS_WORLD]).make(request))
        })
        .edits(edit(&[GOOD]));
    let run = rig.try_run(&item, &builder, &Verifier::passes()).unwrap();
    assert_eq!(run.state, Verified);
    let ran: Vec<_> = rig.results(&run, GateName::Holdout);
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].0, run.head_sha);
}

#[test]
fn a_stopped_builder_goes_on_in_its_step() {
    let Some(rig) = rig() else { return };
    let stopped = edit(&[WANTS_WORLD]).ends(BuilderEnd::QuotaExhausted);
    let run = rig.play(
        Playbook::BugFix,
        &builds(std::slice::from_ref(&stopped)),
        &Verifier::new(),
    );
    assert_eq!(run.state, BlockedBuilderQuota);
    assert_eq!(run.progress, Some(Progress::First(Playbook::BugFix)));
    // Its edits come back and are the whole test.
    let stopped = edit(&[HALF]).ends(BuilderEnd::QuotaExhausted);
    let builder = builds(&[edit(&[]), stopped]);
    let run = rig.resume(&run.run_id, &builder, &Verifier::new()).unwrap();
    assert_eq!(run.state, BlockedBuilderQuota);
    assert_eq!(run.progress.as_ref().unwrap().step(), Step::Build);
    let builder = builds(&[edit(&[GOOD])]);
    let run = rig
        .resume(&run.run_id, &builder, &Verifier::passes())
        .unwrap();
    assert_eq!(run.state, Verified);
    assert_eq!(
        rig.folders(&run),
        ["test-1", "test-2", "builder-1", "builder-2", "verifier-1"]
    );
}

/// What the run looks like to its owner, without ids, times and texts.
fn outcome(rig: &Rig, run: &RunRecord) -> Value {
    let tree = |sha: &CommitId| rig.git(&["show", "-s", "--format=%T", sha.as_str()]);
    let mut events: Vec<Value> = Vec::new();
    for event in rig.events(run) {
        let mut detail = event.detail;
        detail.remove("summary");
        let seen = json!([event.to_state, detail, event.head_sha.as_ref().map(tree)]);
        // The Diff Gate looks again after a kill, as it always did.
        if seen[1]["gate"] != "diff_gate" || !events.contains(&seen) {
            events.push(seen);
        }
    }
    let head = run.head_sha.as_ref().unwrap();
    json!({
        "state": run.state,
        "rounds": run.fix_rounds_used,
        "step": run.progress.as_ref().map(Progress::step),
        "test": run.progress.as_ref().and_then(Progress::step_sha).map(tree),
        "commits": rig.git(&["rev-list", "--count", head.as_str()]),
        "events": events,
    })
}

/// Why a builder has to work again, without the words that differ between two runs.
fn told(brief: &str) -> Option<String> {
    let (_, why) = brief.split_once("## Fix round")?;
    let words = why.split_whitespace();
    let words = words.filter(|word| !word.contains(|ch: char| ch.is_ascii_digit()));
    Some(words.collect::<Vec<_>>().join(" "))
}

/// The ledger is cut back to what it held after each write, from the first builder of the step to
/// the first one of the build. The run has to go on as it did without a kill.
///
/// Its commits are one with a change that is no test, one with the `wrong` test, and the last one.
/// The builder of the build fails, because what follows is the same as for a feature.
fn kill_after_each_write(playbook: Playbook, wrong: File, right: File) {
    let Some(rig) = rig() else { return };
    let edits = [
        edit(&[right, ("notes.md", "notes\n")]),
        edit(&[wrong]),
        edit(&[(wrong.0, right.1)]),
        edit(&[]).ends(BuilderEnd::Failed),
    ];
    let builder = builds(&edits);
    let done = rig.play(playbook, &builder, &Verifier::new());
    assert_eq!((done.state, done.fix_rounds_used), (FailedWorker, 2));
    let (events, attempts) = (rig.events(&done), rig.attempts(&done).len());
    let (expected, briefs) = (outcome(&rig, &done), builder.briefs());
    assert_eq!(expected["step"], "build");
    let (ledger, whole) = (rig.ledger().path(), rig.root.join("whole-run.db"));
    fs::copy(&ledger, &whole).unwrap();

    let begins = events.iter().position(|e| e.to_state == Some(Executing));
    let ends = events.iter().position(ends_first_step).unwrap();
    for kept in begins.unwrap() + 1..=ends + 1 {
        let mut moves = events[..kept].iter().filter_map(|event| event.to_state);
        let ended = moves.clone().filter(|state| *state == DiffGate).count();
        // The builder can have ended before its commit is that of the run.
        let is_building = moves.next_back() == Some(Executing);
        for lost in 0..=usize::from(is_building) {
            let at = format!("{kept} events, {lost} lost attempts");
            fs::copy(&whole, &ledger).unwrap();
            rig.rewind(&done, kept, ended + lost);
            let builder = builds(&edits[ended..]);
            let run = rig
                .resume(&done.run_id, &builder, &Verifier::new())
                .unwrap_or_else(|error| panic!("{at}: {error}"));
            assert_eq!(outcome(&rig, &run), expected, "{at}");
            assert_eq!(rig.attempts(&run).len(), attempts + lost, "{at}");
            let heard: Vec<_> = builder.briefs().iter().map(|brief| told(brief)).collect();
            let before: Vec<_> = briefs[ended..].iter().map(|brief| told(brief)).collect();
            assert_eq!(heard, before, "{at}");
        }
    }
}

#[test]
fn a_kill_after_each_write_of_the_first_step_changes_no_bug_fix() {
    kill_after_each_write(Playbook::BugFix, WANTS_HELLO, WANTS_WORLD);
}

#[test]
fn a_kill_after_each_write_of_the_first_step_changes_no_refactoring() {
    kill_after_each_write(Playbook::Refactoring, WANTS_WORLD, WANTS_HELLO);
}

/// `agy` takes a brief of 128,000 bytes at most, and a spec of nearly that size built before.
#[test]
fn a_builder_goes_without_the_rules_that_make_its_brief_too_large() {
    let Some(rig) = rig() else { return };
    rig.configure(&Repo {
        builder: (DriverName::Agy, "gemini-4-neon"),
        verifier: (DriverName::Claude, "claude-opus-5-6"),
        ..repo()
    });
    let spec = rig.spec(&Item {
        design: true,
        ..Item::default()
    });
    let text = fs::read_to_string(&spec).unwrap();
    // The last one is too large anyway, so the rules are not why.
    for (more, has_rules, noted) in [
        (1, true, false),
        (123_000, false, true),
        (130_000, false, false),
    ] {
        fs::write(&spec, format!("{text}\n{}\n", "x".repeat(more))).unwrap();
        let builder = Builder::of(DriverName::Agy, Vendor::Google).edits(edit(&[GOOD]));
        let verifier = Verifier::of(DriverName::Claude, Vendor::Anthropic).says(Review::pass());
        let run = run_work_item(&rig.home, &spec, workers(&builder, &verifier)).unwrap();
        assert_eq!(run.state, Verified);
        let briefs = [builder.briefs(), builder.design_briefs()].concat();
        assert_eq!(briefs.len(), 2);
        for brief in briefs {
            assert_eq!(brief.contains("## hStack rules"), has_rules);
        }
        let designed = &rig.details(&run, GateName::Design)[0];
        assert_eq!(designed.get("rules").is_some(), noted, "{noted}: {more}");
        let events = rig.events(&run);
        let built = events.iter().find(|e| e.to_state == Some(DiffGate));
        let note = built.unwrap().detail.get("rules");
        assert_eq!(note.is_some(), noted, "{note:?}");
    }
}

/// The reviewer has to see why the test failed, also if another hStack asks for the review.
#[test]
fn a_reviewer_hears_what_the_first_step_showed_also_after_a_kill() {
    let Some(rig) = rig() else { return };
    rig.push_upstream(("src/lib.rs", "\n"));
    rig.configure(&Repo {
        more: "skills = [\"swift\"]",
        ..repo()
    });
    for (playbook, test, heading, said) in [
        (
            Playbook::BugFix,
            WANTS_WORLD,
            "## The failing test",
            "tests/world.test.sh failed",
        ),
        (
            Playbook::Refactoring,
            WANTS_HELLO,
            "## Refactoring",
            "The tests of the first step passed",
        ),
    ] {
        let builder = builds(&[edit(&[test]), edit(&[GOOD])]);
        let verifier = Verifier::new()
            .says(Review::of(VerifierEnd::TimedOut))
            .says(Review::pass());
        let blocked = rig.play(playbook, &builder, &verifier);
        assert_eq!(blocked.state, RunState::BlockedVerifierUnavailable);
        let run = rig.resume(&blocked.run_id, &Builder::new(), &verifier);
        assert_eq!(run.unwrap().state, Verified);
        let briefs = verifier.briefs();
        assert_eq!(briefs[0], briefs[1]);
        let (_, told) = briefs[0].split_once(heading).unwrap();
        let (told, _) = told.split_once("## Diff at").unwrap();
        assert!(told.contains(said), "{told}");
        let rules = Rules::for_review(playbook, &[Language::Swift]).text();
        assert!(briefs[0].contains(&rules), "{}", briefs[0]);
    }
}

/// 0.1 kept its runs in files and knew no playbook.
#[test]
fn a_run_without_a_playbook_is_built_as_a_feature() {
    let Some(rig) = rig() else { return };
    let builder =
        Builder::new().acts_in_design(|_| Err(DriverError::Refused("the tool is gone".to_owned())));
    rig.try_run(&item(Playbook::Feature), &builder, &Verifier::new())
        .unwrap_err();
    let run = rig.last_run();
    let db = rusqlite::Connection::open(rig.ledger().path()).unwrap();
    db.execute_batch(
        "UPDATE runs SET playbook = NULL, step = NULL;
         DELETE FROM attempts;",
    )
    .unwrap();
    let builder = builds(&[edit(&[BAD]), edit(&[GOOD])]);
    let run = rig
        .resume(&run.run_id, &builder, &Verifier::passes())
        .unwrap();
    assert_eq!((run.state, run.progress.clone()), (Verified, None));
    assert_eq!(rig.folders(&run), ["builder-1", "builder-2", "verifier-1"]);
    assert!(builder.design_briefs().is_empty());
    assert!(
        builder
            .briefs()
            .iter()
            .all(|brief| !brief.contains("## Design"))
    );
    let feature = Rules::for_step(Playbook::Feature, Step::Build, &[]).text();
    assert!(
        builder
            .briefs()
            .iter()
            .all(|brief| brief.contains(&feature))
    );
}

/// Whether a builder's brief has these rules and no more. Those of another language would follow.
fn has_rules(brief: &str, rules: &str) -> bool {
    let after = brief.split_once(rules).map(|(_, after)| after);
    after.is_some_and(|after| !after.contains("\n### "))
}

#[test]
fn each_builder_gets_the_rules_of_its_step_and_of_the_languages_of_the_project() {
    let Some(rig) = rig() else { return };
    rig.push_upstream(("src/lib.rs", "\n"));
    let edits = [edit(&[WANTS_WORLD]), edit(&[GOOD, ("src/new.sql", "\n")])];
    let briefs = |languages: &[Language]| {
        let (builder, verifier) = (builds(&edits), Verifier::passes());
        let run = rig.play(Playbook::BugFix, &builder, &verifier);
        assert_eq!(run.state, Verified);
        // The change adds the first SQL file, which does not count.
        let expected = Rules::for_review(Playbook::BugFix, languages).text();
        let expected = format!("{expected}\n\n### The name of a broken rule\n");
        assert!(verifier.briefs()[0].contains(&expected));
        for attempt in rig.attempts(&run) {
            let expected = RulesStamp::of_this_hstack(&rules::checksum());
            assert_eq!(attempt.rules, Some(expected));
        }
        let steps = [Step::Test, Step::Build];
        for (brief, step) in builder.briefs().iter().zip(steps) {
            let expected = Rules::for_step(Playbook::BugFix, step, languages).text();
            assert!(has_rules(brief, &expected), "{step}: {brief}");
        }
    };
    briefs(&[Language::Rust]);
    for (more, languages) in [
        (
            "skills = [\"kotlin\", \"sql\"]",
            &[Language::Kotlin, Language::Sql][..],
        ),
        ("skills = []", &[]),
    ] {
        rig.configure(&Repo { more, ..repo() });
        briefs(languages);
    }
}
