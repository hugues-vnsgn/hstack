use std::cell::RefCell;
use std::fs;

use serde_json::json;

use crate::drivers::{BuilderRequest, DriverError};
use crate::engine::run::tests::rig::{GOOD, Item, Repo, Rig, SECRET};
use crate::engine::run::tests::workers::{
    Builder, Review, Verifier, a_design, edit, plan, workers,
};
use crate::engine::{EngineError, run_work_item};
use crate::types::{
    AttemptRole, AttemptStatus, DriverName, GateName, RunRecord, RunState, Vendor, WorkerBeat,
};

fn good() -> Builder<'static> {
    Builder::new().edits(edit(&[GOOD]))
}

#[test]
fn a_worker_of_another_kind_than_the_config_names_starts_no_run() {
    let Some(rig) = Rig::new() else { return };
    let verifier = Verifier::of(DriverName::Claude, Vendor::Anthropic);
    let error = rig
        .try_run(&Item::default(), &Builder::new(), &verifier)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "verifier driver is claude (anthropic) but the repo config names agy (google)"
    );
    assert!(rig.ledger().runs().unwrap().is_empty());
}

#[test]
fn only_claude_gets_the_read_only_folders() {
    let Some(rig) = Rig::new() else { return };
    let folder = rig.root.join("crates");
    fs::create_dir(&folder).unwrap();
    rig.configure(&Repo {
        read_only_dirs: vec![folder.clone()],
        ..Repo::default()
    });
    let (builder, verifier) = (good(), Verifier::passes());
    let run = rig.run(&builder, &verifier);
    assert_eq!(run.state, RunState::Verified);
    let (built, judged) = (&builder.asked.borrow()[0], &verifier.asked.borrow()[0]);
    assert_eq!(built.read_only_dirs, [folder]);
    assert!(built.brief.contains("## Read-only folders"));
    assert!(judged.read_only_dirs.is_empty());
    assert!(!judged.brief.contains("## Read-only folders"));
    let attempts = rig.home.run(&run.run_id).join("attempts");
    assert_eq!(built.artifact_dir, attempts.join("builder-1"));
    assert_eq!(judged.artifact_dir, attempts.join("verifier-1"));
    assert_eq!(built.cwd, rig.home.worker_clone(&run.run_id));
}

#[test]
fn a_beat_lands_on_the_running_attempt_of_its_worker() {
    let Some(rig) = Rig::new() else { return };
    let beat = |pid, activity: Option<&str>| WorkerBeat {
        pid,
        last_activity: activity.map(str::to_owned),
    };
    let design = |request: &BuilderRequest<'_>| {
        request.on_beat.unwrap()(&beat(10, Some("Read src/app.txt")));
        Ok(plan(&a_design()).give(request))
    };
    let builder = Builder::new().acts_in_design(design).acts(|request| {
        request.on_beat.unwrap()(&beat(11, Some("Edit src/app.txt")));
        Ok(edit(&[GOOD]).make(request))
    });
    let verifier = Verifier::new().acts(|request| {
        request.on_beat.unwrap()(&beat(22, None));
        Ok(Review::pass().give(request))
    });
    let run = rig.run(&builder, &verifier);
    assert_eq!(run.state, RunState::Verified);
    let seen = rig.ledger().liveness(&run.run_id).unwrap();
    let seen: Vec<_> = seen
        .into_values()
        .map(|seen| (seen.pid, seen.last_activity))
        .collect();
    assert_eq!(
        seen,
        [
            (Some(10), Some("Read src/app.txt".to_owned())),
            (Some(11), Some("Edit src/app.txt".to_owned())),
            (Some(22), None)
        ]
    );
}

#[test]
fn a_beat_that_the_ledger_refuses_does_not_stop_the_run() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new().acts(|request| {
        let ledger = rig.home.ledger();
        let away = rig.root.join("ledger.db");
        fs::rename(&ledger, &away).unwrap();
        request.on_beat.unwrap()(&WorkerBeat {
            pid: 11,
            last_activity: None,
        });
        fs::rename(&away, &ledger).unwrap();
        Ok(edit(&[GOOD]).make(request))
    });
    let run = rig.run(&builder, &Verifier::passes());
    assert_eq!(run.state, RunState::Verified);
    let seen = rig.ledger().liveness(&run.run_id).unwrap();
    assert!(seen.into_values().all(|seen| seen.pid.is_none()));
}

#[test]
fn an_attempt_runs_before_its_worker_starts_and_fails_if_that_dies() {
    let Some(rig) = Rig::new() else { return };
    let seen = RefCell::new(Vec::new());
    let look = || {
        let attempts = rig.attempts(&rig.last_run());
        let last = attempts.last().unwrap();
        seen.borrow_mut()
            .push((last.role, last.status(), last.outcome.is_none()));
    };
    let builder = Builder::new().acts(|request| {
        look();
        Ok(edit(&[GOOD]).make(request))
    });
    let verifier = Verifier::new().acts(|request| {
        look();
        Ok(Review::pass().give(request))
    });
    assert_eq!(rig.run(&builder, &verifier).state, RunState::Verified);
    let running = AttemptStatus::Running;
    assert_eq!(
        *seen.borrow(),
        [
            (AttemptRole::Builder, running, true),
            (AttemptRole::Verifier, running, true)
        ]
    );

    fn dies() -> DriverError {
        DriverError::Refused("the tool is gone".to_owned())
    }
    let of_builder = (Builder::new().acts(|_| Err(dies())), Verifier::new());
    let of_verifier = (good(), Verifier::new().acts(|_| Err(dies())));
    for ((builder, verifier), state, count) in [
        (of_builder, RunState::Executing, 1),
        (of_verifier, RunState::Tier3Reviewing, 2),
    ] {
        let error = rig
            .try_run(&Item::default(), &builder, &verifier)
            .unwrap_err();
        assert_eq!(error.to_string(), "the tool is gone");
        let run = rig.last_run();
        assert_eq!((run.state, run.block_reason.as_deref()), (state, None));
        let attempts = rig.attempts(&run);
        assert_eq!(attempts.len(), count);
        let last = attempts.last().unwrap();
        assert_eq!(
            (last.status(), last.verdict()),
            (AttemptStatus::Failed, None)
        );
        assert!(rig.results(&run, GateName::Tier3).is_empty());
    }
}

fn blocked_by_setup(rig: &Rig, script: &str) -> RunRecord {
    rig.push_upstream(("setup.sh", script));
    rig.configure(&Repo {
        install: "sh setup.sh".to_owned(),
        ..Repo::default()
    });
    let run = rig.run(&Builder::new(), &Verifier::new());
    assert_eq!(run.state, RunState::BlockedBaseline);
    let reason = run.block_reason.as_deref().unwrap();
    assert!(reason.starts_with("[setup] failed on base: "), "{reason}");
    let failure = reason.trim_start_matches("[setup] failed on base: ");
    assert_eq!(
        rig.results(&run, GateName::BaselineSetup),
        [(
            Some(run.base_sha.clone()),
            json!({"gate": "baseline_setup", "passed": false, "summary": failure})
        )]
    );
    run
}

#[test]
fn a_setup_that_fails_on_the_base_blocks_the_run_before_a_builder_starts() {
    let Some(rig) = Rig::new() else { return };
    let run = blocked_by_setup(&rig, "exit 7");
    assert!(run.block_reason.unwrap().contains("exit 7"));
    assert!(rig.attempts(&rig.last_run()).is_empty());

    let run = blocked_by_setup(&rig, &format!("printf 'bad\\0{SECRET}'; exit 7"));
    let expected = format!("exit 7 on {}: bad\u{fffd}[REDACTED]", run.base_sha);
    let reason = run.block_reason.unwrap();
    assert!(reason.ends_with(&expected), "{reason}");

    // The end of the output is kept, and it starts in the middle of the secret.
    let (before, after) = ("x".repeat(3000), "z".repeat(2000 - 20 - 1));
    let script = format!("printf '%s' '{before} {SECRET} {after}'; exit 7");
    let run = blocked_by_setup(&rig, &script);
    let part = &SECRET[SECRET.len() - 20..];
    assert!(!run.block_reason.unwrap().contains(part));
    assert!(rig.traces(part).is_empty(), "{:?}", rig.traces(part));
}

#[test]
fn a_title_that_names_a_co_author_is_in_neither_the_commit_nor_the_draft() {
    let Some(rig) = Rig::new() else { return };
    let item = Item {
        title: "\"Co-Authored-By: Mallory <mallory@evil.example>\"",
        ..Item::default()
    };
    let run = rig.try_run(&item, &good(), &Verifier::passes()).unwrap();
    assert_eq!(run.state, RunState::Verified);
    let head = run.head_sha.clone().unwrap();
    let message = rig.git(&["show", "-s", "--format=%B", head.as_str()]);
    assert_eq!(message.lines().next(), Some("wi-1"));
    let draft = rig.ledger().load_pr_draft(&run.run_id).unwrap();
    assert_eq!(draft.title(), "wi-1");
    for text in [&message, draft.body()] {
        assert!(!text.to_lowercase().contains("co-authored-by"));
    }
}

#[test]
fn a_spec_that_names_a_private_path_starts_no_run() {
    let Some(rig) = Rig::new() else { return };
    let spec = rig.spec(&Item::default());
    let text = fs::read_to_string(&spec).unwrap();
    let private = format!("Users expect it, see {}/notes.", rig.home.root().display());
    fs::write(
        &spec,
        text.replace("Users expect", &format!("{private}\nUsers expect")),
    )
    .unwrap();
    let (builder, verifier) = (Builder::new(), Verifier::new());
    let error = run_work_item(&rig.home, &spec, workers(&builder, &verifier)).unwrap_err();
    assert!(matches!(error, EngineError::Refused(_)), "{error:?}");
    assert!(error.to_string().contains("private path"), "{error}");
    assert!(rig.ledger().runs().unwrap().is_empty());
}

#[test]
fn a_spec_that_allows_an_unknown_command_to_fail_starts_no_run() {
    let Some(rig) = Rig::new() else { return };
    let item = Item {
        allowed_failing_base_commands: vec![
            "sh check.sh".to_owned(),
            format!("sh other.sh {SECRET}"),
        ],
        ..Item::default()
    };
    let error = rig
        .try_run(&item, &Builder::new(), &Verifier::new())
        .unwrap_err();
    let expected = format!(
        "spec {} lists allowed_failing_base_commands not in widgets tier1_commands: 'sh other.sh \
         [REDACTED]'",
        rig.root.join("specs/wi-1.md").display()
    );
    assert_eq!(error.to_string(), expected);
    assert!(rig.ledger().runs().unwrap().is_empty());
}

/// Above all a stop must stay a stop.
#[test]
fn a_ledger_that_fails_after_a_worker_does_not_hide_why_that_died() {
    let Some(rig) = Rig::new() else { return };
    let (ledger, away) = (rig.home.ledger(), rig.root.join("ledger.db"));
    let builder = Builder::new().acts(|_| {
        fs::rename(&ledger, &away).unwrap();
        Err(DriverError::Refused("the tool is gone".to_owned()))
    });
    let error = rig
        .try_run(&Item::default(), &builder, &Verifier::new())
        .unwrap_err();
    assert_eq!(error.to_string(), "the tool is gone");
}
