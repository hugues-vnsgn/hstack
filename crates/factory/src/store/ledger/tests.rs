use std::thread;

use rusqlite::ErrorCode;
use serde_json::json;

use super::*;
use crate::os::testing::{make_link, mode_of};
use crate::store::RepoLock;
use crate::store::testing::{
    T0, T1, a_run, a_run_at, all_rows, ended, files_in, id, ledger_with, new_home, raw, sha, start,
    view, worker,
};
use crate::types::{DriverName, EndStatus, Playbook, Vendor};
use AttemptRole::{Builder, Verifier};

fn detail(value: Value) -> Detail {
    value.as_object().unwrap().clone()
}

fn link() -> PrLink {
    PrLink {
        number: 7,
        url: "https://github.com/acme/widgets/pull/7".to_owned(),
    }
}

fn note(ledger: &Ledger, run_id: &str) {
    ledger
        .record_event(&id(run_id), EventKind::GateResult, None, Detail::new())
        .unwrap();
}

#[test]
fn a_run_reads_back_with_every_field() {
    let full = RunRecord {
        head_sha: Some(sha("b")),
        builder_vendor: Vendor::Google,
        verifier_vendor: Vendor::Google,
        state: RunState::PrOpened,
        block_reason: Some("was blocked once: \u{e9}\n".to_owned()),
        pending_action: Some(PendingAction::PrCreate),
        fix_rounds_used: 2,
        override_sha: Some(sha("d")),
        pr_number: Some(17),
        pr_url: Some(link().url),
        updated_at: "2026-12-18T13:00:00+02:00".parse().unwrap(),
        allow_same_vendor_verifier: true,
        ..a_run("run0002")
    };
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    ledger.create_run(&full).unwrap();
    assert_eq!(ledger.run(&id("run0001")).unwrap(), a_run("run0001"));
    assert_eq!(ledger.run(&id("run0002")).unwrap(), full);
}

#[test]
fn a_run_reads_back_at_each_place_in_a_playbook_and_its_attempts_say_the_step() {
    let step_sha = || sha("e");
    for (progress, step) in [
        (None, Step::Build),
        (Some(Progress::First(Playbook::Feature)), Step::Design),
        (Some(Progress::BuildFeature), Step::Build),
        (Some(Progress::First(Playbook::BugFix)), Step::Test),
        (
            Some(Progress::BuildBugFix {
                step_sha: step_sha(),
            }),
            Step::Build,
        ),
        (Some(Progress::First(Playbook::Refactoring)), Step::Test),
        (
            Some(Progress::BuildRefactoring {
                step_sha: step_sha(),
            }),
            Step::Build,
        ),
    ] {
        let run = RunRecord {
            progress,
            ..a_run("run0001")
        };
        let (_folder, ledger) = ledger_with(&run);
        let built = start(&ledger, "run0001", Builder).unwrap();
        let reviewed = start(&ledger, "run0001", Verifier).unwrap();
        let rules = Some(RulesStamp::of_this_hstack(&"0".repeat(64)));
        assert_eq!((built.step, &built.rules), (Some(step), &rules));
        assert_eq!((reviewed.step, &reviewed.rules), (None, &rules));
        assert_eq!(
            view(&ledger, "run0001"),
            (run, vec![built, reviewed], vec![])
        );
    }
}

#[test]
fn an_attempt_needs_the_version_and_the_checksum_of_its_rules() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let worker = worker(Builder, DriverName::Claude, "claude-opus-5-5");
    let stamp = |hstack_version: &str, rules_sha256: String| RulesStamp {
        hstack_version: hstack_version.to_owned(),
        rules_sha256,
    };
    for (rules, rule) in [
        (
            stamp(" ", "0".repeat(64)),
            "hstack_version must not be empty",
        ),
        (
            stamp("0.12.0", "0".repeat(63)),
            "rules_sha256 must be 64 lowercase hex digits",
        ),
        (
            stamp("0.12.0", "F".repeat(64)),
            "rules_sha256 must be 64 lowercase hex digits",
        ),
    ] {
        let refused = ledger
            .start_attempt(&NewAttempt {
                run_id: &id("run0001"),
                role: Builder,
                worker: &worker,
                head_sha: None,
                artifact_dir: Path::new("/runs/1"),
                rules: &rules,
            })
            .unwrap_err();
        let expected = format!("new attempt of run run0001.{rule}");
        assert_eq!(refused.to_string(), expected);
    }
    assert_eq!(ledger.attempts(&id("run0001")).unwrap(), []);
}

#[test]
fn a_run_id_is_taken_once() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    note(&ledger, "run0001");
    let before = view(&ledger, "run0001");
    let other = RunRecord {
        work_item_id: "other".parse().unwrap(),
        ..a_run("run0001")
    };
    let refused = ledger.create_run(&other).unwrap_err();
    assert!(matches!(refused, StoreError::RunExists(_)));
    assert_eq!(view(&ledger, "run0001"), before);
}

#[test]
fn a_run_folder_without_a_run_does_not_stop_a_new_run() {
    let (_folder, home) = new_home();
    fs::create_dir_all(home.run(&id("run0001"))).unwrap();
    let ledger = Ledger::open(home).unwrap();
    assert!(!ledger.path().exists());
    ledger.create_run(&a_run("run0001")).unwrap();
    assert_eq!(ledger.runs().unwrap(), [a_run("run0001")]);
}

#[test]
fn a_run_that_breaks_a_rule_is_refused_before_anything_is_written() {
    let run = || a_run("run0001");
    for (bad, rule) in [
        (
            RunRecord {
                verifier_vendor: Vendor::Anthropic,
                ..run()
            },
            "share vendor 'anthropic'",
        ),
        (
            RunRecord {
                pr_number: Some(0),
                ..run()
            },
            "run run0001.pr_number must be >= 1",
        ),
        (
            RunRecord {
                base_branch: " \u{a0}".to_owned(),
                ..run()
            },
            "run run0001.base_branch must not be empty",
        ),
        (
            RunRecord {
                clone_path: "a\0b".to_owned(),
                ..run()
            },
            "run run0001.clone_path must not contain a NUL byte",
        ),
        (
            RunRecord {
                block_reason: Some("a\0b".to_owned()),
                ..run()
            },
            "run run0001.block_reason must not contain a NUL byte",
        ),
    ] {
        let (_folder, home) = new_home();
        let refused = Ledger::new(home.clone()).create_run(&bad).unwrap_err();
        assert!(refused.to_string().contains(rule), "{refused}");
        assert!(!home.root().exists());
    }
}

#[test]
fn a_number_that_sqlite_cannot_hold_is_refused() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let step = Transition {
        fix_rounds_used: Some(u64::MAX),
        ..Transition::to(RunState::BaselineChecking)
    };
    let refused = ledger.transition(&id("run0001"), step).unwrap_err();
    assert!(refused.to_string().contains("too large"), "{refused}");
    assert_eq!(ledger.run(&id("run0001")).unwrap(), a_run("run0001"));
}

#[test]
fn runs_come_newest_first_by_the_moment_and_not_by_the_text() {
    let (_folder, home) = new_home();
    let ledger = Ledger::new(home.clone());
    assert_eq!(ledger.runs().unwrap(), []);
    for (run_id, created_at) in [
        ("old", "2026-12-17T09:00:00.000000+00:00"),
        ("new", "2026-12-18T09:00:00.000000+00:00"),
        ("west", "2026-12-18T08:00:00.000000-03:00"),
        ("newer", "2026-12-18T09:00:00.000000+00:00"),
    ] {
        let created_at = created_at.parse().unwrap();
        let run = RunRecord {
            created_at,
            ..a_run(run_id)
        };
        ledger.create_run(&run).unwrap();
    }
    fs::create_dir_all(home.runs().join("half-created")).unwrap();
    fs::write(home.runs().join(".DS_Store"), "junk").unwrap();
    let names: Vec<String> = ledger
        .runs()
        .unwrap()
        .iter()
        .map(|run| run.run_id.to_string())
        .collect();
    assert_eq!(names, ["west", "newer", "new", "old"]);
}

#[test]
fn a_call_on_a_missing_run_says_so_and_makes_no_file() {
    let (_folder, home) = new_home();
    let ledger = Ledger::new(home.clone());
    let run_id = id("run0001");
    let refuses = |ledger: &Ledger| {
        let beat = WorkerBeat {
            pid: 1,
            last_activity: None,
        };
        let end = SafeOutputEnd {
            outcome: SafeOutputOutcome::Done,
            head_sha: None,
            detail: Detail::new(),
            pr: None,
            then: None,
        };
        let draft = PrDraft::new("Title".to_owned(), "Body".to_owned()).unwrap();
        for error in [
            ledger.run(&run_id).unwrap_err(),
            ledger.attempts(&run_id).unwrap_err(),
            ledger.events(&run_id).unwrap_err(),
            ledger.liveness(&run_id).unwrap_err(),
            ledger.has_passing_verdict(&run_id, &sha("b")).unwrap_err(),
            ledger.beat_attempt(&run_id, 1, &beat).unwrap_err(),
            ledger.load_pr_draft(&run_id).unwrap_err(),
            ledger.save_pr_draft(&run_id, &draft).unwrap_err(),
            ledger.clear_pending_action(&run_id, end).unwrap_err(),
            ledger
                .transition(&run_id, Transition::to(RunState::Aborted))
                .unwrap_err(),
            ledger
                .record_event(&run_id, EventKind::Override, None, Detail::new())
                .unwrap_err(),
            ledger
                .finish_attempt(&run_id, 1, None, ended(EndStatus::Done, None))
                .unwrap_err(),
            start(ledger, "run0001", Builder).unwrap_err(),
        ] {
            assert!(matches!(error, StoreError::NoRun { .. }), "{error}");
            let ledger = home.ledger();
            assert_eq!(
                error.to_string(),
                format!("no run run0001 in {}", ledger.display())
            );
        }
    };
    refuses(&ledger);
    assert!(!home.root().exists());
    ledger.create_run(&a_run("run0002")).unwrap();
    refuses(&ledger);
    assert!(!home.runs().exists());
    let draft = home.run(&run_id).join("pr-draft.json");
    fs::create_dir_all(draft.parent().unwrap()).unwrap();
    fs::write(&draft, r#"{"title": "Title", "body": "Body"}"#).unwrap();
    refuses(&ledger);
}

#[test]
fn a_home_behind_a_link_is_the_same_home() {
    let (folder, home) = new_home();
    fs::create_dir(folder.path().join("real")).unwrap();
    make_link(&folder.path().join("real"), home.root());
    let ledger = Ledger::new(home);
    ledger.create_run(&a_run("run0001")).unwrap();
    let draft = PrDraft::new("Title".to_owned(), "Body".to_owned()).unwrap();
    ledger.save_pr_draft(&id("run0001"), &draft).unwrap();
    let real = Ledger::new(HstackHome::new(folder.path().join("real")));
    assert_eq!(real.runs().unwrap(), [a_run("run0001")]);
    assert_eq!(real.load_pr_draft(&id("run0001")).unwrap(), draft);
    let widgets = "widgets".parse().unwrap();
    let _held = RepoLock::acquire(ledger.home(), &widgets).unwrap();
    assert!(RepoLock::is_busy(real.home(), &widgets).unwrap());
}

#[test]
fn a_step_moves_the_run_and_writes_one_event_with_the_same_time() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let step = Transition {
        from: Some(RunState::Intake),
        detail: detail(json!({"why": "spec ok"})),
        ..Transition::to(RunState::BaselineChecking)
    };
    let moved = ledger.transition(&id("run0001"), step).unwrap();
    assert_eq!(moved, ledger.run(&id("run0001")).unwrap());
    let expected = RunRecord {
        state: RunState::BaselineChecking,
        updated_at: moved.updated_at.clone(),
        ..a_run("run0001")
    };
    assert_eq!(moved, expected);
    assert!(moved.updated_at.at() > a_run("run0001").updated_at.at());

    let step = Transition {
        block_reason: Some("Tier 1 is red".to_owned()),
        detail: detail(json!({"reason": "an older one", "at": 1})),
        ..Transition::to(RunState::BlockedBaseline)
    };
    let blocked = ledger.transition(&id("run0001"), step).unwrap();
    assert_eq!(blocked.block_reason.as_deref(), Some("Tier 1 is red"));
    let events = ledger.events(&id("run0001")).unwrap();
    let states = |from, to| (EventKind::Transition, Some(from), Some(to));
    let shown: Vec<_> = events
        .iter()
        .map(|event| {
            (
                (event.kind, event.from_state, event.to_state),
                dump(&event.detail),
                event.created_at.clone(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                states(RunState::Intake, RunState::BaselineChecking),
                r#"{"why": "spec ok"}"#.to_owned(),
                moved.updated_at
            ),
            (
                states(RunState::BaselineChecking, RunState::BlockedBaseline),
                r#"{"reason": "Tier 1 is red", "at": 1}"#.to_owned(),
                blocked.updated_at
            ),
        ]
    );
}

#[test]
fn a_step_changes_only_the_fields_that_it_names() {
    let run = RunRecord {
        fix_rounds_used: 1,
        ..a_run_at(RunState::Tier3Reviewing)
    };
    let (_folder, ledger) = ledger_with(&run);
    let mut expected = run;
    let mut take = |step: Transition, change: fn(&mut RunRecord)| {
        expected.state = step.to;
        expected.block_reason = None;
        change(&mut expected);
        let moved = ledger.transition(&id("run0001"), step).unwrap();
        expected.updated_at = moved.updated_at.clone();
        assert_eq!(moved, expected);
        assert_eq!(ledger.run(&id("run0001")).unwrap(), expected);
    };
    take(
        Transition {
            block_reason: Some(String::new()),
            ..Transition::to(RunState::BlockedVerifierUnavailable)
        },
        |run| run.block_reason = Some(String::new()),
    );
    take(
        Transition {
            override_sha: Some(sha("d")),
            ..Transition::to(RunState::Verified)
        },
        |run| run.override_sha = Some(sha("d")),
    );
    take(
        Transition {
            pr: Some(link()),
            fix_rounds_used: Some(2),
            head_sha: Some(sha("e")),
            ..Transition::to(RunState::PrOpened)
        },
        |run| {
            (run.pr_number, run.pr_url) = (Some(7), Some(link().url));
            (run.fix_rounds_used, run.head_sha) = (2, Some(sha("e")));
        },
    );
    let events = ledger.events(&id("run0001")).unwrap();
    let heads: Vec<_> = events
        .iter()
        .map(|event| event.head_sha.clone().unwrap())
        .collect();
    assert_eq!(heads, [sha("b"), sha("b"), sha("e")]);
    assert_eq!(events[0].detail, Detail::new(), "an empty reason is none");
}

#[test]
fn a_refused_step_changes_nothing() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let named = |to| Transition {
        head_sha: Some(sha("b")),
        fix_rounds_used: Some(1),
        ..Transition::to(to)
    };
    for to in [RunState::Verified, RunState::Merged, RunState::Intake] {
        let refused = ledger.transition(&id("run0001"), named(to)).unwrap_err();
        assert!(matches!(refused, StoreError::IllegalTransition { .. }));
        let text = format!("run run0001: illegal transition INTAKE -> {to}");
        assert_eq!(refused.to_string(), text);
    }
    let stale = Transition {
        from: Some(RunState::Executing),
        ..named(RunState::BaselineChecking)
    };
    let refused = ledger.transition(&id("run0001"), stale).unwrap_err();
    assert!(matches!(refused, StoreError::Moved { .. }));
    assert_eq!(refused.to_string(), "run run0001 is INTAKE, not EXECUTING");
    let bad = Transition {
        pr: Some(PrLink {
            number: 0,
            ..link()
        }),
        ..named(RunState::BaselineChecking)
    };
    let refused = ledger.transition(&id("run0001"), bad).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "run run0001.pr_number must be >= 1, got 0"
    );
    assert_eq!(view(&ledger, "run0001"), (a_run("run0001"), vec![], vec![]));
}

/// Lets a run at one place, with one fix round used, try each step. Gives the steps that it can
/// take, and checks that the others change nothing.
fn steps_taken_at(
    state: RunState,
    progress: Option<&Progress>,
    steps: &[Transition],
) -> Vec<Transition> {
    let run = RunRecord {
        progress: progress.cloned(),
        fix_rounds_used: 1,
        ..a_run_at(state)
    };
    let mut at_its_place = ledger_with(&run);
    let mut taken = Vec::new();
    for step in steps {
        let ledger = &at_its_place.1;
        if ledger.transition(&run.run_id, step.clone()).is_err() {
            continue;
        }
        let (moved, _, events) = view(ledger, "run0001");
        let expected = RunRecord {
            state: step.to,
            progress: step.progress.clone().or(run.progress.clone()),
            fix_rounds_used: step.fix_rounds_used.unwrap_or(1),
            updated_at: moved.updated_at.clone(),
            ..run.clone()
        };
        assert_eq!((moved, events.len()), (expected, 1));
        taken.push(step.clone());
        at_its_place = ledger_with(&run);
    }
    let (unmoved, _, events) = view(&at_its_place.1, "run0001");
    assert_eq!((unmoved, events.len()), (run, 0));
    taken
}

fn every_progress() -> [Progress; 6] {
    [
        Progress::First(Playbook::Feature),
        Progress::First(Playbook::BugFix),
        Progress::First(Playbook::Refactoring),
        Progress::BuildFeature,
        Progress::BuildBugFix { step_sha: sha("b") },
        Progress::BuildRefactoring { step_sha: sha("b") },
    ]
}

#[test]
fn a_run_goes_from_its_first_step_to_the_build_once_and_never_back() {
    let places = every_progress();
    let step = |next: &Progress, to| Transition {
        progress: Some(next.clone()),
        ..Transition::to(to)
    };
    let steps: Vec<Transition> = places
        .iter()
        .flat_map(|next| [RunState::Executing, RunState::DiffGate].map(|to| step(next, to)))
        .collect();
    let mut taken = Vec::new();
    for state in RunState::ALL {
        for from in places.iter().map(Some).chain([None]) {
            for step in steps_taken_at(*state, from, &steps) {
                taken.push((*state, from.cloned(), step));
            }
        }
    }
    let to_build = |next| step(next, RunState::Executing);
    let [design, bug_test, old_tests, feature, bug_fix, refactoring] = &places;
    let from = |place: &Progress| Some(place.clone());
    let (executing, checking) = (RunState::Executing, RunState::Tier1Checking);
    assert_eq!(
        taken,
        [
            (executing, from(design), to_build(feature)),
            (checking, from(bug_test), to_build(bug_fix)),
            (checking, from(old_tests), to_build(refactoring)),
        ]
    );
}

#[test]
fn a_builder_that_failed_gets_one_more_fix_round() {
    let again = |fix_rounds_used| Transition {
        fix_rounds_used,
        ..Transition::to(RunState::Executing)
    };
    let steps = [None, Some(0), Some(1), Some(2), Some(3)].map(again);
    let places = every_progress();
    let mut taken = Vec::new();
    for state in [RunState::Executing, RunState::DiffGate] {
        for at in places.iter().map(Some).chain([None]) {
            for step in steps_taken_at(state, at, &steps) {
                taken.push((state, at.cloned(), step));
            }
        }
    }
    let first = |playbook| Some(Progress::First(playbook));
    let once_more = || again(Some(2));
    // Nothing is committed of a builder that left a Git folder, so its run never leaves the state.
    let everywhere = places.iter().cloned().map(Some).chain([None]);
    let (executing, after_a_commit) = taken.split_at(places.len() + 1);
    assert_eq!(
        executing,
        everywhere
            .map(|at| (RunState::Executing, at, once_more()))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        after_a_commit,
        [
            (RunState::DiffGate, first(Playbook::BugFix), once_more()),
            (
                RunState::DiffGate,
                first(Playbook::Refactoring),
                once_more()
            ),
        ]
    );
    // With no round left, it ends in the breaker. The Diff Gate of a build has no such end.
    let breaks = [Transition::to(RunState::BlockedCircuitBreaker)];
    let mut broken = Vec::new();
    for at in places.iter().map(Some).chain([None]) {
        if !steps_taken_at(RunState::DiffGate, at, &breaks).is_empty() {
            broken.push(at.cloned());
        }
    }
    assert_eq!(
        broken,
        [first(Playbook::BugFix), first(Playbook::Refactoring)]
    );
    // From here a fix round starts after red checks, with a playbook and without one.
    for at in places.iter().map(Some).chain([None]) {
        let taken = steps_taken_at(RunState::Tier1Checking, at, &[once_more()]);
        let is_design = at == Some(&Progress::First(Playbook::Feature));
        assert_eq!(taken.is_empty(), is_design, "{at:?}");
    }
}

/// No other way leads past the first step, whatever the caller says about the rounds.
#[test]
fn a_run_in_its_first_step_goes_forward_only_to_where_that_step_ends() {
    use RunState::{
        BaselineChecking, BlockedBuilderQuota, BlockedCircuitBreaker, DiffGate, Executing, Intake,
        Merged, PrOpened, Tier1Checking, Tier3Reviewing, Verified,
    };
    let on_the_way = [
        Intake,
        BaselineChecking,
        Executing,
        DiffGate,
        Tier1Checking,
        Tier3Reviewing,
        Verified,
        PrOpened,
        Merged,
    ];
    let (any, once_more) = (&[None, Some(1), Some(2), Some(3)][..], &[Some(2)][..]);
    // Where a run can be in the step, where it goes from there, and with how many rounds used.
    let design = [
        (Intake, BaselineChecking, any),
        (BaselineChecking, Executing, any),
        (Executing, Executing, once_more),
        (BlockedBuilderQuota, Executing, any),
    ];
    let test = [
        (Intake, BaselineChecking, any),
        (BaselineChecking, Executing, any),
        (Executing, Executing, once_more),
        (Executing, DiffGate, any),
        (DiffGate, Executing, once_more),
        (DiffGate, Tier1Checking, any),
        (Tier1Checking, Executing, once_more),
        (BlockedBuilderQuota, Executing, any),
    ];
    for (playbook, forward) in [
        (Playbook::Feature, &design[..]),
        (Playbook::BugFix, &test),
        (Playbook::Refactoring, &test),
    ] {
        let first = Progress::First(playbook);
        let mut taken = Vec::new();
        for from in RunState::ALL {
            let to = |to: &RunState| {
                any.iter().map({
                    let to = *to;
                    move |&fix_rounds_used| Transition {
                        fix_rounds_used,
                        ..Transition::to(to)
                    }
                })
            };
            let steps: Vec<Transition> = RunState::ALL.iter().flat_map(to).collect();
            for step in steps_taken_at(*from, Some(&first), &steps) {
                if on_the_way.contains(&step.to) {
                    taken.push((*from, step.to, step.fix_rounds_used));
                } else {
                    // The ends stay open, and so does the breaker for a test with no round left.
                    let is_new = playbook != Playbook::Feature
                        && (*from, step.to) == (DiffGate, BlockedCircuitBreaker);
                    assert!(from.can_move_to(step.to) || is_new, "{from} -> {}", step.to);
                }
            }
            for end in from.next().iter().filter(|to| !on_the_way.contains(to)) {
                let steps = [Transition::to(*end)];
                let taken = steps_taken_at(*from, Some(&first), &steps);
                assert_eq!(taken, steps, "{playbook}: {from}");
            }
        }
        taken.sort();
        let mut expected: Vec<_> = forward
            .iter()
            .flat_map(|&(from, to, rounds)| rounds.iter().map(move |&used| (from, to, used)))
            .collect();
        expected.sort();
        assert_eq!(taken, expected, "{playbook}");
    }
}

#[test]
fn a_refused_step_of_a_playbook_says_where_the_run_is() {
    let step = Transition {
        progress: Some(Progress::First(Playbook::BugFix)),
        ..Transition::to(RunState::Executing)
    };
    let built = Progress::BuildBugFix { step_sha: sha("b") };
    let run = RunRecord {
        progress: Some(built),
        ..a_run_at(RunState::Tier1Checking)
    };
    let (_folder, ledger) = ledger_with(&run);
    let refused = ledger.transition(&run.run_id, step).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "run run0001 is TIER1_CHECKING in step build of bug-fix, so it cannot go to EXECUTING in \
         step test of bug-fix"
    );
}

#[test]
fn events_keep_their_order_and_what_they_say() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let said = detail(json!({
        "gate": "diff_gate", "passed": false, "files": ["a", "b\u{e9}\0\u{1f389}"], "n": 1.5
    }));
    let judged = sha("b");
    for head_sha in [None, Some(&judged)] {
        ledger
            .record_event(
                &id("run0001"),
                EventKind::GateResult,
                head_sha,
                said.clone(),
            )
            .unwrap();
    }
    let events = ledger.events(&id("run0001")).unwrap();
    for (event, (number, head_sha)) in events.iter().zip([(1, None), (2, Some(judged))]) {
        assert_eq!((event.event_id, &event.head_sha), (number, &head_sha));
        assert_eq!((event.from_state, event.to_state), (None, None));
        assert_eq!(event.detail, said);
    }
    assert_eq!(events.len(), 2);
    assert_eq!(ledger.run(&id("run0001")).unwrap(), a_run("run0001"));
}

#[test]
fn an_event_with_half_a_character_reads() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    note(&ledger, "run0001");
    let text = r#"{"files": ["src/\udcff.txt", "\ud83d"], "passed": true}"#;
    let db = raw(&ledger.path());
    db.execute("UPDATE events SET detail_json = ?1", [text])
        .unwrap();
    note(&ledger, "run0001");
    for events in [
        ledger.events(&id("run0001")).unwrap(),
        ledger
            .events_since(0, 9)
            .unwrap()
            .into_iter()
            .map(|(_, event)| event)
            .collect(),
    ] {
        assert_eq!(events.len(), 2);
        let files = json!(["src/\u{fffd}.txt", "\u{fffd}"]);
        assert_eq!(events[0].detail["files"], files);
        assert_eq!(events[0].passed(), Some(true));
    }
    let kept: String = db
        .query_row("SELECT detail_json FROM events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kept, text, "a read changes no row");
}

#[test]
fn events_since_follow_all_runs_in_the_order_of_writing() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    assert_eq!(ledger.last_event_cursor().unwrap(), 0);
    ledger.create_run(&a_run("run0002")).unwrap();
    for run_id in ["run0002", "run0001", "run0002"] {
        note(&ledger, run_id);
    }
    let first = ledger.events_since(0, 2).unwrap();
    let names = |events: &[(i64, EventRecord)]| -> Vec<(String, u64)> {
        events
            .iter()
            .map(|(_, event)| (event.run_id.to_string(), event.event_id))
            .collect()
    };
    assert_eq!(
        names(&first),
        [("run0002".to_owned(), 1), ("run0001".to_owned(), 1)]
    );
    assert_eq!(first[0].1, ledger.events(&id("run0002")).unwrap()[0]);
    let rest = ledger.events_since(first[1].0, usize::MAX).unwrap();
    assert_eq!(names(&rest), [("run0002".to_owned(), 2)]);
    let last = ledger.last_event_cursor().unwrap();
    assert_eq!(last, rest[0].0);
    assert_eq!(ledger.events_since(last, 2).unwrap(), []);
}

#[test]
fn attempts_count_from_one_in_each_run() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    ledger.create_run(&a_run("run0002")).unwrap();
    let first = start(&ledger, "run0001", Builder).unwrap();
    let second = start(&ledger, "run0001", Verifier).unwrap();
    let other = start(&ledger, "run0002", Builder).unwrap();
    let third = start(&ledger, "run0001", Builder).unwrap();
    let numbers = [&first, &second, &third, &other].map(|attempt| attempt.attempt_id);
    assert_eq!(numbers, [1, 2, 3, 1]);
    assert_eq!(
        ledger.attempts(&id("run0001")).unwrap(),
        [first.clone(), second.clone(), third]
    );
    assert_eq!((first.outcome, first.head_sha), (None, None));
    assert_eq!(
        (first.driver, first.vendor, first.model.as_str()),
        (DriverName::Claude, Vendor::Anthropic, "claude-opus-5-5")
    );
    assert_eq!(second.head_sha, Some(sha("b")));
}

#[test]
fn a_worker_of_another_vendor_than_the_run_names_is_refused() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let worker = worker(Verifier, DriverName::Claude, "claude-opus-5-5");
    let refused = ledger
        .start_attempt(&NewAttempt {
            run_id: &id("run0001"),
            role: Verifier,
            worker: &worker,
            head_sha: Some(&sha("b")),
            artifact_dir: Path::new("/runs/1"),
            rules: &RulesStamp::of_this_hstack(&"0".repeat(64)),
        })
        .unwrap_err();
    assert!(
        refused
            .to_string()
            .ends_with("verifier vendor anthropic is not the run's google"),
        "{refused}"
    );
    assert_eq!(ledger.attempts(&id("run0001")).unwrap(), []);
}

#[test]
fn an_attempt_needs_a_name_for_the_folder_of_its_files() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let worker = worker(Builder, DriverName::Claude, "claude-opus-5-5");
    for (name, rule) in [("a\0b", "contain a NUL byte"), (" ", "be empty")] {
        let refused = ledger
            .start_attempt(&NewAttempt {
                run_id: &id("run0001"),
                role: Builder,
                worker: &worker,
                head_sha: None,
                artifact_dir: Path::new(name),
                rules: &RulesStamp::of_this_hstack(&"0".repeat(64)),
            })
            .unwrap_err();
        let expected = format!("new attempt of run run0001.artifact_dir must not {rule}");
        assert_eq!(refused.to_string(), expected);
    }
    assert_eq!(ledger.attempts(&id("run0001")).unwrap(), []);
}

#[test]
fn an_attempt_ends_once() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let started = start(&ledger, "run0001", Verifier).unwrap();
    let run_id = id("run0001");
    assert!(!ledger.has_passing_verdict(&run_id, &sha("b")).unwrap());
    let outcome = ended(EndStatus::Done, Some(Verdict::Pass));
    let done = ledger
        .finish_attempt(&run_id, 1, Some(&sha("b")), outcome.clone())
        .unwrap();
    let expected = AttemptRecord {
        outcome: Some(outcome),
        ..started
    };
    assert_eq!(done, expected);
    assert!(ledger.has_passing_verdict(&run_id, &sha("b")).unwrap());
    let refused = ledger
        .finish_attempt(&run_id, 1, None, ended(EndStatus::Failed, None))
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "attempt 1 of run run0001 already finished as done"
    );
    assert_eq!(ledger.attempts(&run_id).unwrap(), [expected]);
}

#[test]
fn a_refused_end_leaves_the_attempt_running() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let run_id = id("run0001");
    let judged = sha("b");
    let finish =
        |number, head_sha, outcome| ledger.finish_attempt(&run_id, number, head_sha, outcome);
    start(&ledger, "run0001", Verifier).unwrap();
    finish(
        1,
        Some(&judged),
        ended(EndStatus::Done, Some(Verdict::Pass)),
    )
    .unwrap();
    start(&ledger, "run0001", Verifier).unwrap();
    start(&ledger, "run0001", Builder).unwrap();
    let before = ledger.attempts(&run_id).unwrap();
    let pass = Some(Verdict::Pass);
    let costs = |cost_usd, duration_s| AttemptOutcome {
        cost_usd,
        duration_s,
        ..ended(EndStatus::Done, None)
    };
    for (number, head_sha, outcome, rule) in [
        (2, Some(&judged), ended(EndStatus::Done, pass), "UNIQUE"),
        (2, None, ended(EndStatus::Done, pass), "has a verdict"),
        (
            2,
            Some(&judged),
            ended(EndStatus::Timeout, pass),
            "has a verdict",
        ),
        (
            3,
            Some(&judged),
            ended(EndStatus::Done, pass),
            "has a verdict",
        ),
        (2, None, costs(Some(f64::NAN), None), "cost_usd must be"),
        (
            2,
            None,
            costs(Some(f64::INFINITY), None),
            "cost_usd must be",
        ),
        (2, None, costs(None, Some(-0.5)), "duration_s must be"),
        (0, None, ended(EndStatus::Done, None), "no attempt 0"),
        (4, None, ended(EndStatus::Done, None), "no attempt 4"),
        (
            u64::MAX,
            None,
            ended(EndStatus::Done, None),
            "no attempt 1844",
        ),
    ] {
        let refused = finish(number, head_sha, outcome).unwrap_err();
        assert!(refused.to_string().contains(rule), "{refused}");
    }
    assert_eq!(ledger.attempts(&run_id).unwrap(), before);
    finish(2, Some(&judged), costs(None, None)).unwrap();
}

#[test]
fn only_a_pass_on_the_very_commit_counts() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let run_id = id("run0001");
    let passes = |digit| ledger.has_passing_verdict(&run_id, &sha(digit)).unwrap();
    assert!(!passes("b"));
    for (digit, outcome) in [
        ("b", ended(EndStatus::Done, Some(Verdict::Fail))),
        ("c", ended(EndStatus::Done, None)),
        ("d", ended(EndStatus::Done, Some(Verdict::Pass))),
    ] {
        let attempt = start(&ledger, "run0001", Verifier).unwrap();
        ledger
            .finish_attempt(&run_id, attempt.attempt_id, Some(&sha(digit)), outcome)
            .unwrap();
    }
    start(&ledger, "run0001", Verifier).unwrap();
    assert_eq!(
        ["a", "b", "c", "d"].map(passes),
        [false, false, false, true]
    );
}

#[test]
fn a_run_may_share_a_vendor_only_if_the_owner_chose_so() {
    let run = RunRecord {
        verifier_vendor: Vendor::Anthropic,
        allow_same_vendor_verifier: true,
        ..a_run("run0001")
    };
    let (_folder, ledger) = ledger_with(&run);
    let worker = worker(Verifier, DriverName::Agy, "claude-opus-5-5");
    let attempt = NewAttempt {
        run_id: &run.run_id,
        role: Verifier,
        worker: &worker,
        head_sha: Some(&sha("b")),
        artifact_dir: Path::new("/runs/1"),
        rules: &RulesStamp::of_this_hstack(&"0".repeat(64)),
    };
    ledger.start_attempt(&attempt).unwrap();
    let pass = ended(EndStatus::Done, Some(Verdict::Pass));
    ledger
        .finish_attempt(&run.run_id, 1, Some(&sha("b")), pass)
        .unwrap();
    assert_eq!(ledger.run(&run.run_id).unwrap(), run);
    assert!(ledger.has_passing_verdict(&run.run_id, &sha("b")).unwrap());
}

#[test]
fn a_beat_is_the_last_sign_of_life_of_a_running_attempt() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let run_id = id("run0001");
    let attempt = start(&ledger, "run0001", Builder).unwrap();
    start(&ledger, "run0001", Builder).unwrap();
    let before = view(&ledger, "run0001");
    let beat = |pid, activity: Option<&str>| {
        let last_activity = activity.map(str::to_owned);
        ledger.beat_attempt(&run_id, 1, &WorkerBeat { pid, last_activity })
    };
    beat(4242, None).unwrap();
    let first = ledger.liveness(&run_id).unwrap()[&1].clone();
    assert_eq!((first.pid, first.last_activity), (Some(4242), None));
    beat(4242, Some("Read src/app.txt")).unwrap();
    let seen = ledger.liveness(&run_id).unwrap();
    let last = seen[&1].clone();
    assert_eq!(last.last_activity.as_deref(), Some("Read src/app.txt"));
    let moments = [
        attempt.started_at.at(),
        first.heartbeat_at.unwrap().at(),
        last.heartbeat_at.clone().unwrap().at(),
    ];
    assert!(moments.is_sorted(), "{moments:?}");
    let none = AttemptLiveness {
        pid: None,
        heartbeat_at: None,
        last_activity: None,
    };
    assert_eq!(seen[&2], none);
    assert_eq!(view(&ledger, "run0001"), before);

    beat(4242, Some(&"\u{e9}".repeat(200))).unwrap();
    for bad in ["x".repeat(201), "a\0b".to_owned()] {
        let refused = beat(4242, Some(&bad)).unwrap_err();
        assert!(refused.to_string().contains("CHECK constraint failed"));
    }
    beat(0, None).unwrap_err();

    let last = ledger.liveness(&run_id).unwrap();
    ledger
        .finish_attempt(&run_id, 1, None, ended(EndStatus::Done, None))
        .unwrap();
    beat(9, Some("Read late.txt")).unwrap();
    assert_eq!(ledger.liveness(&run_id).unwrap(), last);
}

#[test]
fn a_write_to_github_leaves_its_intent_and_its_end() {
    let (_folder, ledger) = ledger_with(&a_run_at(RunState::Verified));
    let run_id = id("run0001");
    let to = detail(json!({"to": "origin"}));
    let intent = ledger
        .set_pending_action(&run_id, PendingAction::Push, &sha("b"), to)
        .unwrap();
    assert_eq!(intent.pending_action, Some(PendingAction::Push));
    assert_eq!(ledger.run(&run_id).unwrap(), intent);

    let before = view(&ledger, "run0001");
    let refused = ledger
        .set_pending_action(&run_id, PendingAction::PrCreate, &sha("b"), Detail::new())
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "run run0001 still has pending action push"
    );
    let end = |to, pr| SafeOutputEnd {
        outcome: SafeOutputOutcome::Done,
        head_sha: Some(sha("b")),
        detail: detail(json!({"pr_number": 7})),
        pr,
        then: Some(NextState {
            to,
            block_reason: None,
        }),
    };
    let no_pr = PrLink {
        number: 0,
        ..link()
    };
    for bad in [
        end(RunState::Merged, None),
        end(RunState::PrOpened, Some(no_pr)),
    ] {
        ledger.clear_pending_action(&run_id, bad).unwrap_err();
    }
    assert_eq!(view(&ledger, "run0001"), before);

    let done = ledger
        .clear_pending_action(&run_id, end(RunState::PrOpened, Some(link())))
        .unwrap();
    assert_eq!(done, ledger.run(&run_id).unwrap());
    let expected = RunRecord {
        state: RunState::PrOpened,
        pr_number: Some(7),
        pr_url: Some(link().url),
        updated_at: done.updated_at.clone(),
        ..a_run_at(RunState::Verified)
    };
    assert_eq!(done, expected);
    let events = ledger.events(&run_id).unwrap();
    let shown: Vec<_> = events
        .iter()
        .map(|event| (event.kind, event.to_state, dump(&event.detail)))
        .collect();
    let opened = Some(RunState::PrOpened);
    assert_eq!(
        shown,
        [
            (
                EventKind::SafeOutputIntent,
                None,
                r#"{"to": "origin", "action": "push"}"#.to_owned()
            ),
            (
                EventKind::SafeOutputDone,
                None,
                r#"{"pr_number": 7, "action": "push"}"#.to_owned()
            ),
            (EventKind::Transition, opened, "{}".to_owned()),
        ]
    );
    assert_eq!(events[1].created_at, done.updated_at);
    assert_eq!(events[2].created_at, done.updated_at);
}

#[test]
fn a_failed_write_to_github_ends_without_a_step() {
    let run = RunRecord {
        pending_action: Some(PendingAction::PrMerge),
        ..a_run_at(RunState::PrOpened)
    };
    let (_folder, ledger) = ledger_with(&run);
    let end = || SafeOutputEnd {
        outcome: SafeOutputOutcome::Failed,
        head_sha: None,
        detail: detail(json!({"error": "checks red"})),
        pr: None,
        then: None,
    };
    let failed = ledger.clear_pending_action(&run.run_id, end()).unwrap();
    let expected = RunRecord {
        pending_action: None,
        updated_at: failed.updated_at.clone(),
        ..run.clone()
    };
    assert_eq!(failed, expected);
    let event = &ledger.events(&run.run_id).unwrap()[0];
    assert_eq!(event.kind, EventKind::SafeOutputFailed);
    assert_eq!(
        event.detail,
        detail(json!({"error": "checks red", "action": "pr_merge"}))
    );
    let refused = ledger.clear_pending_action(&run.run_id, end()).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "run run0001 has no pending action to clear"
    );
}

#[test]
fn a_change_whose_event_cannot_be_written_is_taken_back() {
    let run = RunRecord {
        pending_action: Some(PendingAction::Push),
        ..a_run_at(RunState::Verified)
    };
    let (_folder, ledger) = ledger_with(&run);
    note(&ledger, "run0001");
    // Only one more event has a number, and this change writes two.
    raw(&ledger.path())
        .execute("UPDATE events SET event_id = ?1", [i64::MAX - 1])
        .unwrap();
    let before = all_rows(&ledger.path());
    let end = SafeOutputEnd {
        outcome: SafeOutputOutcome::Done,
        head_sha: None,
        detail: Detail::new(),
        pr: Some(link()),
        then: Some(NextState {
            to: RunState::PrOpened,
            block_reason: None,
        }),
    };
    let refused = ledger
        .clear_pending_action(&run.run_id, end.clone())
        .unwrap_err();
    assert!(matches!(refused, StoreError::Sqlite { .. }), "{refused}");
    assert_eq!(all_rows(&ledger.path()), before);
    let one_event = SafeOutputEnd { then: None, ..end };
    ledger.clear_pending_action(&run.run_id, one_event).unwrap();
}

#[test]
fn a_pr_draft_is_the_file_of_0_3_1() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let run_id = id("run0001");
    let path = ledger.home().run(&run_id).join("pr-draft.json");
    let missing = ledger.load_pr_draft(&run_id).unwrap_err();
    assert_eq!(
        missing.to_string(),
        format!("no PR draft for run run0001 at {}", path.display())
    );
    let draft = PrDraft::new("fix: \u{e9}".to_owned(), "## Why\n\nSo.\n".to_owned()).unwrap();
    ledger.save_pr_draft(&run_id, &draft).unwrap();
    assert_eq!(ledger.load_pr_draft(&run_id).unwrap(), draft);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"title\": \"fix: \\u00e9\",\n  \"body\": \"## Why\\n\\nSo.\\n\"\n}\n"
    );
    assert_eq!(mode_of(&path), 0o600);
    for (text, rule) in [
        ("{not json", "corrupt JSON"),
        ("[]", "must be a JSON object"),
        (
            r#"{"title": "a"}"#,
            "keys are ['title'], expected title and body",
        ),
        (
            r#"{"title": "a", "body": "b", "c": 1}"#,
            "keys are ['body', 'c', 'title'], expected title and body",
        ),
        (
            r#"{"title": "a", "title": "a", "body": "b"}"#,
            "duplicate key",
        ),
        (r#"{"title": "a", "body": null}"#, "must be strings"),
        (r#"{"title": " ", "body": "b"}"#, "needs a non-empty title"),
        (
            r#"{"title": "a\nb", "body": "b"}"#,
            "title must be one line",
        ),
    ] {
        fs::write(&path, text).unwrap();
        let refused = ledger.load_pr_draft(&run_id).unwrap_err();
        assert!(refused.to_string().contains(rule), "{refused}");
    }
}

#[test]
fn a_pr_draft_behind_a_link_is_refused() {
    for name in ["runs", "runs/run0001", "runs/run0001/pr-draft.json"] {
        let (folder, ledger) = ledger_with(&a_run("run0001"));
        let outside = folder.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let link = ledger.home().root().join(name);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        make_link(&outside, &link);
        let draft = PrDraft::new("Title".to_owned(), "Body".to_owned()).unwrap();
        for refused in [
            ledger.save_pr_draft(&id("run0001"), &draft).unwrap_err(),
            ledger.load_pr_draft(&id("run0001")).unwrap_err(),
        ] {
            assert_eq!(
                refused.to_string(),
                format!("{} is a symlink; refusing to follow it", link.display())
            );
        }
        assert_eq!(files_in(&outside).len(), 0);
    }
}

#[test]
fn many_writers_at_once_lose_nothing() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| (0..10).for_each(|_| note(&ledger, "run0001")));
        }
    });
    let events = ledger.events(&id("run0001")).unwrap();
    let numbers: Vec<u64> = events.iter().map(|event| event.event_id).collect();
    assert_eq!(numbers, Vec::from_iter(1..=60));
}

#[test]
fn writers_that_all_find_no_ledger_share_one_private_file() {
    let (_folder, home) = new_home();
    let names = ["run1", "run2", "run3", "run4", "run5", "run6"];
    thread::scope(|scope| {
        for name in names {
            let ledger = Ledger::new(home.clone());
            scope.spawn(move || ledger.create_run(&a_run(name)).unwrap());
        }
    });
    let runs = Ledger::new(home.clone()).runs().unwrap();
    let mut found: Vec<&str> = runs.iter().map(|run| run.run_id.as_str()).collect();
    found.sort_unstable();
    assert_eq!(found, names);
    let reader = raw(&home.ledger());
    reader
        .execute_batch("BEGIN; SELECT run_id FROM runs")
        .unwrap();
    note(&Ledger::new(home.clone()), "run1");
    for name in ["ledger.db", "ledger.db-wal", "ledger.db-shm"] {
        assert_eq!(mode_of(&home.root().join(name)), 0o600, "{name}");
    }
    drop(reader);
    assert_eq!(files_in(home.root()).len(), 1);
}

#[test]
fn a_writer_that_makes_its_ledger_too_late_keeps_the_first_one() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let before = files_in(ledger.home().root());
    file::create(&ledger.path()).unwrap();
    assert_eq!(files_in(ledger.home().root()), before);
}

#[test]
fn a_ledger_that_vanishes_before_the_open_is_not_made_again() {
    let (_folder, home) = new_home();
    fs::create_dir(home.root()).unwrap();
    for read_only in [false, true] {
        let refused = file::connect(&home.ledger(), read_only).unwrap_err();
        let start = format!("cannot open ledger {}", home.ledger().display());
        assert!(refused.to_string().starts_with(&start), "{refused}");
    }
    assert_eq!(files_in(home.root()).len(), 0);
}

#[test]
fn a_connection_waits_for_others_and_writes_safely() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let settings = |db: &Connection| {
        let names = [
            "foreign_keys",
            "busy_timeout",
            "synchronous",
            "user_version",
        ];
        names.map(|name| -> i64 { db.pragma_query_value(None, name, |row| row.get(0)).unwrap() })
    };
    let found = ledger.read(|db| Ok(settings(db))).unwrap();
    assert_eq!(found, [1, 5000, 2, 5]);
    assert_eq!(ledger.check_health().unwrap(), ("wal".to_owned(), true));
    ledger
        .write(|_| {
            let other = raw(&ledger.path());
            other.busy_timeout(std::time::Duration::ZERO).unwrap();
            other.execute_batch("BEGIN IMMEDIATE").unwrap_err();
            Ok(())
        })
        .unwrap();
}

#[test]
fn every_query_finds_its_rows_by_an_index() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let db = raw(&ledger.path());
    db.execute_batch("BEGIN").unwrap();
    for number in 2..=40 {
        let created_at = format!("2026-12-18T10:{number}:00.000000+00:00");
        let run = RunRecord {
            created_at: created_at
                .replace(":2:", ":02:")
                .parse()
                .unwrap_or(T1.parse().unwrap()),
            ..a_run(&format!("run{number:04}"))
        };
        insert_run(&db, &run).unwrap();
        for _ in 0..5 {
            db.execute(
                INSERT_EVENT,
                params![
                    run.run_id.as_str(),
                    "transition",
                    None::<&str>,
                    None::<&str>,
                    None::<&str>,
                    "{}",
                    T0
                ],
            )
            .unwrap();
        }
    }
    db.execute_batch("COMMIT").unwrap();
    for number in 2..=40 {
        for role in [Builder, Verifier] {
            start(&ledger, &format!("run{number:04}"), role).unwrap();
        }
    }
    db.execute_batch("ANALYZE; PRAGMA optimize").unwrap();
    let plan = |sql: &str| -> String {
        let mut query = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        for at in 1..=query.parameter_count() {
            query.raw_bind_parameter(at, "run0002").unwrap();
        }
        let mut rows = query.raw_query();
        let mut steps = Vec::new();
        while let Some(row) = rows.next().unwrap() {
            steps.push(row.get::<_, String>(3).unwrap());
        }
        steps.join(" | ")
    };
    let by_run = "WHERE run_id = ?1 ORDER BY attempt_id";
    for (sql, index) in [
        (
            select_attempts(&rows::ATTEMPT_COLUMNS, by_run),
            "idx_attempts_run_id",
        ),
        (
            select_attempts(&rows::LIVENESS_COLUMNS, by_run),
            "idx_attempts_run_id",
        ),
        (
            select_events("", "WHERE run_id = ?1 ORDER BY event_id"),
            "idx_events_run_id",
        ),
        (
            select_events("rowid, ", "WHERE rowid > ?1 ORDER BY rowid LIMIT ?2"),
            "INTEGER PRIMARY KEY",
        ),
        (PASSING_VERDICT.to_owned(), "idx_one_verdict_per_sha"),
        (INSERT_ATTEMPT.to_owned(), "idx_attempts_run_id"),
        (INSERT_EVENT.to_owned(), "idx_events_run_id"),
        (FINISH_ATTEMPT.to_owned(), "idx_attempts_run_id"),
        (BEAT_ATTEMPT.to_owned(), "idx_attempts_run_id"),
    ] {
        let plan = plan(&sql);
        assert!(
            plan.contains("SEARCH") && plan.contains(index),
            "{sql}: {plan}"
        );
        assert!(!plan.contains("TEMP B-TREE"), "{sql}: {plan}");
        assert!(
            !plan.contains("SCAN attempts") && !plan.contains("SCAN events"),
            "{plan}"
        );
    }
    assert_eq!(
        plan(&select_runs("ORDER BY created_at DESC, run_id DESC")),
        "SCAN runs USING INDEX idx_runs_created_at"
    );
    // The tables that ANALYZE adds do not count as another schema.
    assert_eq!(ledger.runs().unwrap().len(), 40);
}

#[test]
fn health_without_a_ledger_is_that_of_a_new_one_which_goes_again() {
    let (_folder, home) = new_home();
    let ledger = Ledger::read_only(home.clone());
    assert_eq!(ledger.check_health().unwrap(), ("wal".to_owned(), true));
    assert!(!home.root().exists());
    fs::create_dir(home.root()).unwrap();
    assert_eq!(ledger.check_health().unwrap(), ("wal".to_owned(), true));
    assert_eq!(fs::read_dir(home.root()).unwrap().count(), 0);
}

#[test]
fn a_ledger_that_is_no_plain_file_is_refused() {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        for is_link in [false, true] {
            let (folder, home) = new_home();
            fs::create_dir(home.root()).unwrap();
            let path = home.root().join(format!("ledger.db{suffix}"));
            let target = folder.path().join("target");
            let rule = if is_link {
                make_link(&target, &path);
                "is a symlink; refusing to follow it"
            } else {
                fs::create_dir(&path).unwrap();
                "is not a regular file"
            };
            let expected = format!("{} {rule}", path.display());
            let ledger = Ledger::new(home);
            for refused in [
                ledger.create_run(&a_run("run0001")).unwrap_err(),
                ledger.runs().unwrap_err(),
                ledger.run(&id("run0001")).unwrap_err(),
                ledger.last_event_cursor().unwrap_err(),
                ledger.check_health().unwrap_err(),
            ] {
                assert_eq!(refused.to_string(), expected);
            }
            assert!(!target.exists());
        }
    }
}

#[test]
fn a_file_that_is_no_ledger_stays_as_it_is() {
    let (folder, home) = new_home();
    fs::create_dir(home.root()).unwrap();
    let text = "not sqlite at all, just text that is long enough to have a header\n";
    let ledger = Ledger::new(home.clone());
    fs::write(home.ledger(), text).unwrap();
    let expected = format!("ledger {}: file is not a database", home.ledger().display());
    assert_eq!(ledger.runs().unwrap_err().to_string(), expected);
    let refused = ledger.create_run(&a_run("run0001")).unwrap_err();
    assert_eq!(refused.to_string(), expected);
    let files = files_in(home.root());
    assert_eq!(files.len(), 1);
    assert_eq!(files[Path::new("ledger.db")], text.as_bytes());

    let blocked = folder.path().join("file");
    fs::write(&blocked, "").unwrap();
    let refused = Ledger::new(HstackHome::new(blocked))
        .create_run(&a_run("run0001"))
        .unwrap_err();
    assert!(refused.to_string().starts_with("cannot open ledger"));
}

#[test]
fn a_database_of_someone_else_stays_as_it_is() {
    let (_folder, home) = new_home();
    fs::create_dir(home.root()).unwrap();
    raw(&home.ledger())
        .execute_batch("CREATE TABLE notes (body TEXT); INSERT INTO notes VALUES ('mine')")
        .unwrap();
    let before = files_in(home.root());
    let ledger = Ledger::new(home.clone());
    for refused in [
        ledger.runs().unwrap_err(),
        ledger.create_run(&a_run("run0001")).unwrap_err(),
    ] {
        assert!(refused.to_string().contains("has schema version 0"));
    }
    assert_eq!(files_in(home.root()), before);
}

#[test]
fn a_ledger_with_another_schema_is_refused_and_stays_as_it_is() {
    for tamper in [
        "PRAGMA user_version = 0",
        "PRAGMA user_version = 2",
        "PRAGMA user_version = 3",
        "PRAGMA user_version = 4",
        "PRAGMA user_version = 6",
        "PRAGMA user_version = -1",
        "DROP INDEX idx_one_verdict_per_sha",
        "DROP TRIGGER trg_attempt_vendor_update",
        "CREATE TABLE extra (x INTEGER) STRICT",
    ] {
        let (_folder, ledger) = ledger_with(&a_run("run0001"));
        raw(&ledger.path()).execute_batch(tamper).unwrap();
        let before = files_in(ledger.home().root());
        for ledger in [ledger.clone(), Ledger::read_only(ledger.home().clone())] {
            let refused = ledger.run(&id("run0001")).unwrap_err();
            assert!(refused.to_string().contains("schema"), "{refused}");
        }
        ledger.create_run(&a_run("run0002")).unwrap_err();
        assert_eq!(files_in(ledger.home().root()), before, "{tamper}");
    }
}

/// SQLite can hold these rows, because its rules are looser than those of hStack.
#[test]
fn a_row_that_only_hstack_can_refuse_is_refused_when_it_is_read() {
    for (change, rule) in [
        (
            "UPDATE runs SET base_sha = 'main'",
            ".base_sha: 'main' is not a full",
        ),
        (
            "UPDATE runs SET head_sha = 'HEAD'",
            ".head_sha: 'HEAD' is not a full",
        ),
        (
            "UPDATE runs SET repo_id = 'Widgets'",
            ".repo_id: 'Widgets' is not",
        ),
        (
            "UPDATE runs SET created_at = 'yesterday'",
            ".created_at: 'yesterday' is not",
        ),
        (
            "UPDATE runs SET updated_at = '2026-12-18T10:00:00'",
            ".updated_at: '2026",
        ),
        (
            "UPDATE runs SET clone_path = char(160)",
            ".clone_path must not be empty",
        ),
        (
            "UPDATE attempts SET model = char(8195)",
            ".model must not be empty",
        ),
        (
            "UPDATE attempts SET started_at = 'x'",
            ".started_at: 'x' is not",
        ),
        (
            "UPDATE attempts SET cost_usd = 1.0",
            "a running attempt has no",
        ),
        (
            "UPDATE events SET event_id = 3",
            "event_id must be 1, got 3",
        ),
        (
            "UPDATE events SET created_at = 'x'",
            ".created_at: 'x' is not",
        ),
        (
            r#"UPDATE events SET detail_json = '{"a": 1, "a": 2}'"#,
            "corrupt JSON: duplicate key 'a'",
        ),
    ] {
        let (_folder, ledger) = ledger_with(&a_run("run0001"));
        start(&ledger, "run0001", Builder).unwrap();
        note(&ledger, "run0001");
        raw(&ledger.path()).execute_batch(change).unwrap();
        let run_id = id("run0001");
        let refused = ledger
            .run(&run_id)
            .and_then(|_| ledger.attempts(&run_id))
            .and_then(|_| ledger.events(&run_id))
            .unwrap_err()
            .to_string();
        let start = format!("{}: ", ledger.path().display());
        assert!(
            refused.starts_with(&start) && refused.contains(rule),
            "{refused}"
        );
    }
}

#[test]
fn the_tables_have_a_column_for_each_field() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    let db = raw(&ledger.path());
    let columns = |table: &str| -> Vec<String> {
        let mut query = db
            .prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")
            .unwrap();
        let names = query.query_map([table], |row| row.get(0)).unwrap();
        names.map(Result::unwrap).collect()
    };
    assert_eq!(columns("runs"), rows::RUN_COLUMNS);
    let (first, new) = rows::ATTEMPT_COLUMNS.split_at(rows::ATTEMPT_COLUMNS_IN_JSON.len());
    let attempts = [first, &rows::LIVENESS_COLUMNS[1..], new].concat();
    assert_eq!(columns("attempts"), attempts);
    assert_eq!(columns("events"), rows::EVENT_COLUMNS);
    let strict: i64 = db
        .query_row(
            "SELECT sum(strict) FROM pragma_table_list WHERE name IN ('runs', 'attempts', 'events')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(strict, 3);
}

/// A reader in C would see only what comes before such a byte.
#[test]
fn sqlite_itself_refuses_a_nul_byte_in_every_text() {
    let step_sha = sha("b");
    let (_folder, ledger) = ledger_with(&RunRecord {
        progress: Some(Progress::BuildBugFix { step_sha }),
        ..a_run("run0001")
    });
    start(&ledger, "run0001", Verifier).unwrap();
    let pass = ended(EndStatus::Done, Some(Verdict::Pass));
    ledger
        .finish_attempt(&id("run0001"), 1, Some(&sha("b")), pass)
        .unwrap();
    // Only a builder has a step.
    start(&ledger, "run0001", Builder).unwrap();
    note(&ledger, "run0001");
    let db = raw(&ledger.path());
    // Only a rule of the column itself may refuse.
    db.execute_batch("DROP TRIGGER trg_run_vendor; DROP TRIGGER trg_attempt_vendor_update")
        .unwrap();
    let empty = |column: &str| match column {
        "pending_action" => "push",
        "from_state" | "to_state" => "INTAKE",
        _ => "text",
    };
    let mut count = 0;
    for table in ["runs", "attempts", "events"] {
        let columns: Vec<String> = db
            .prepare("SELECT name FROM pragma_table_info(?1) WHERE type = 'TEXT'")
            .unwrap()
            .query_map([table], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for column in columns {
            let value = format!("COALESCE({column}, '{}')", empty(&column));
            let rows = match (table, &*column) {
                ("attempts", "step") => "WHERE role = 'builder'",
                ("attempts", _) => "WHERE role = 'verifier'",
                _ => "",
            };
            let set = format!("UPDATE {table} SET {column} = {value}");
            db.execute(&format!("{set} {rows}"), [])
                .unwrap_or_else(|error| panic!("{table}.{column}: {error}"));
            let sql = format!("{set} || char(0) {rows}");
            let refused = db.execute(&sql, []).expect_err(&sql);
            let code = refused.sqlite_error_code();
            assert_eq!(code, Some(ErrorCode::ConstraintViolation), "{refused}");
            count += 1;
        }
    }
    assert_eq!(count, 22 + 17 + 7);
}

/// The rules that hold for whoever writes to the file.
#[test]
fn sqlite_itself_refuses_a_bad_row_and_a_bad_change() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    start(&ledger, "run0001", Builder).unwrap();
    start(&ledger, "run0001", Verifier).unwrap();
    let pass = ended(EndStatus::Done, Some(Verdict::Pass));
    ledger
        .finish_attempt(&id("run0001"), 2, Some(&sha("b")), pass)
        .unwrap();
    note(&ledger, "run0001");
    let db = raw(&ledger.path());
    let before = all_rows(&ledger.path());
    for (table, change) in [
        ("runs", "builder_vendor = 'Anthropic'"),
        ("runs", "verifier_vendor = 'anthropic'"),
        (
            "runs",
            "builder_vendor = 'google', verifier_vendor = 'anthropic'",
        ),
        ("runs", "allow_same_vendor_verifier = 2"),
        ("runs", "allow_same_vendor_verifier = NULL"),
        ("runs", "state = 'BOGUS'"),
        ("runs", "pending_action = 'deploy'"),
        ("runs", "fix_rounds_used = -1"),
        ("runs", "fix_rounds_used = 'one'"),
        ("runs", "pr_number = 0"),
        ("runs", "pr_number = 1.5"),
        ("runs", "work_item_id = ' ' || char(9)"),
        ("runs", "base_sha = NULL"),
        ("runs", "head_sha = ''"),
        ("runs", "override_sha = char(10)"),
        ("runs", "run_id = 'run0009'"),
        ("runs", "created_at = ''"),
        ("runs", "block_reason = 'stuck' || char(0)"),
        ("runs", "pr_url = 'a' || char(0)"),
        ("runs", "playbook = 'hotfix', step_sha = 'b'"),
        ("runs", "step = 'review'"),
        ("runs", "playbook = 'bug-fix', step_sha = ' '"),
        ("runs", "playbook = NULL"),
        ("runs", "step = NULL"),
        ("runs", "playbook = NULL, step = NULL, step_sha = 'b'"),
        ("runs", "step = 'test'"),
        ("runs", "step_sha = 'b'"),
        (
            "runs",
            "playbook = 'bug-fix', step = 'design', step_sha = NULL",
        ),
        (
            "runs",
            "playbook = 'bug-fix', step = 'test', step_sha = 'b'",
        ),
        ("runs", "playbook = 'refactoring'"),
        ("attempts", "role = 'judge'"),
        ("attempts", "driver = 'claude', vendor = 'google'"),
        (
            "attempts",
            "driver = 'agy', vendor = 'google' WHERE attempt_id = 1",
        ),
        ("attempts", "effort = 'max'"),
        ("attempts", "status = 'PASS'"),
        ("attempts", "model = ' '"),
        ("attempts", "cost_usd = -0.01"),
        ("attempts", "cost_usd = 'free'"),
        ("attempts", "duration_s = 9e999"),
        ("attempts", "artifact_dir = ''"),
        ("attempts", "verdict = 'FAIL' WHERE attempt_id = 1"),
        ("attempts", "verdict = 'MAYBE' WHERE attempt_id = 2"),
        ("attempts", "head_sha = NULL WHERE attempt_id = 2"),
        ("attempts", "status = 'running' WHERE attempt_id = 2"),
        ("attempts", "finished_at = NULL WHERE attempt_id = 2"),
        ("attempts", "attempt_id = 0"),
        ("attempts", "attempt_id = 1"),
        ("attempts", "run_id = 'ghost'"),
        ("attempts", "pid = 0"),
        ("attempts", "heartbeat_at = ' '"),
        ("attempts", "step = 'review' WHERE attempt_id = 1"),
        ("attempts", "hstack_version = ' '"),
        ("attempts", "rules_sha256 = substr(rules_sha256, 2)"),
        ("attempts", "rules_sha256 = 'A' || substr(rules_sha256, 2)"),
        ("attempts", "hstack_version = NULL WHERE attempt_id = 2"),
        ("attempts", "rules_sha256 = NULL WHERE attempt_id = 2"),
        ("attempts", "step = NULL WHERE attempt_id = 1"),
        ("attempts", "step = 'build' WHERE attempt_id = 2"),
        (
            "attempts",
            "hstack_version = NULL, rules_sha256 = NULL WHERE attempt_id = 1",
        ),
        ("events", "kind = 'deploy'"),
        ("events", "detail_json = '[]'"),
        ("events", "detail_json = 'not json'"),
        ("events", "from_state = 'DONE'"),
        ("events", "head_sha = ' '"),
        ("events", "event_id = 0"),
        ("events", "run_id = 'ghost'"),
    ] {
        let refused = db
            .execute(&format!("UPDATE {table} SET {change}"), [])
            .unwrap_err();
        let code = refused.sqlite_error_code();
        assert_eq!(
            code,
            Some(ErrorCode::ConstraintViolation),
            "{change}: {refused}"
        );
    }
    db.execute("DELETE FROM runs", []).unwrap_err();
    let again = insert_run(
        &db,
        &RunRecord {
            verifier_vendor: Vendor::Anthropic,
            ..a_run("run0002")
        },
    );
    assert!(matches!(again, Err(Fault::Sqlite(_))));
    assert_eq!(all_rows(&ledger.path()), before);
}

#[test]
fn a_reader_sees_everything_and_writes_nothing() {
    let (_folder, ledger) = ledger_with(&a_run("run0001"));
    start(&ledger, "run0001", Builder).unwrap();
    note(&ledger, "run0001");
    let draft = PrDraft::new("Title".to_owned(), "Body".to_owned()).unwrap();
    ledger.save_pr_draft(&id("run0001"), &draft).unwrap();
    let before = files_in(ledger.home().root());
    let reader = Ledger::read_only(ledger.home().clone());
    let run_id = id("run0001");
    assert_eq!(reader.runs().unwrap(), ledger.runs().unwrap());
    assert_eq!(view(&reader, "run0001"), view(&ledger, "run0001"));
    assert_eq!(
        reader.liveness(&run_id).unwrap(),
        ledger.liveness(&run_id).unwrap()
    );
    let beat = WorkerBeat {
        pid: 1,
        last_activity: None,
    };
    for refused in [
        reader.create_run(&a_run("run0002")).unwrap_err(),
        reader
            .transition(&run_id, Transition::to(RunState::Aborted))
            .unwrap_err(),
        start(&reader, "run0001", Builder).unwrap_err(),
        reader.beat_attempt(&run_id, 1, &beat).unwrap_err(),
        reader
            .record_event(&run_id, EventKind::Override, None, Detail::new())
            .unwrap_err(),
        reader.save_pr_draft(&run_id, &draft).unwrap_err(),
    ] {
        assert_eq!(
            refused.to_string(),
            format!("ledger {} is open read-only", ledger.path().display())
        );
    }
    let after = files_in(ledger.home().root());
    for (path, data) in &before {
        assert_eq!(after.get(path), Some(data), "{}", path.display());
    }

    let writer = raw(&ledger.path());
    writer
        .execute("UPDATE runs SET fix_rounds_used = 2", [])
        .unwrap();
    assert_eq!(reader.run(&run_id).unwrap().fix_rounds_used, 2);
}

#[test]
fn a_reader_finds_no_runs_where_there_is_no_ledger() {
    let (_folder, home) = new_home();
    let reader = Ledger::read_only(home.clone());
    assert_eq!(reader.runs().unwrap(), []);
    assert_eq!(reader.last_event_cursor().unwrap(), 0);
    assert_eq!(reader.events_since(0, 10).unwrap(), []);
    let refused = reader.create_run(&a_run("run0001")).unwrap_err();
    assert!(refused.to_string().ends_with("is open read-only"));
    assert!(!home.root().exists());
}
