use crate::drivers::DriverError;
use crate::engine::EngineError;
use crate::engine::run::tests::rig::{APP, BAD, GOOD, Item, Rig};
use crate::engine::run::tests::workers::{Builder, Verifier, edit};
use crate::git::testing::{git, write};
use crate::types::{
    AttemptOutcome, AttemptStatus, BuilderEnd, EndStatus, GateName, RunState, Timestamp,
};

#[test]
fn a_stopped_builder_is_never_committed() {
    let Some(rig) = Rig::new() else { return };
    for (end, state) in [
        (BuilderEnd::QuotaExhausted, RunState::BlockedBuilderQuota),
        (BuilderEnd::BudgetExceeded, RunState::BlockedCircuitBreaker),
        (BuilderEnd::TimedOut, RunState::BlockedCircuitBreaker),
        (BuilderEnd::Failed, RunState::FailedWorker),
    ] {
        let change = edit(&[GOOD, ("src/app.txt.tmp.4242", "partial")]).ends(end);
        let run = rig.run(&Builder::new().edits(change), &Verifier::new());
        assert_eq!(run.state, state);
        let status = end.status();
        let reason = format!("builder {status}: stub builder {status}");
        assert_eq!(run.block_reason, Some(reason));
        assert_eq!(run.head_sha, None);
        assert_eq!(
            rig.path(&run),
            [
                RunState::Intake,
                RunState::BaselineChecking,
                RunState::Executing,
                RunState::Executing,
                state
            ]
        );
        assert_eq!(rig.git(&["for-each-ref", "refs/heads/"]), "");
        let clone = run.clone_path.as_ref();
        assert_eq!(git(clone, &["rev-parse", "HEAD"]), run.base_sha.as_str());
        assert!(rig.results(&run, GateName::HeadTier1).is_empty());
        let attempts = rig.attempts(&run);
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].status(), AttemptStatus::from(status));
        assert_eq!(attempts[0].head_sha, None);
    }
}

#[test]
fn a_retry_without_a_change_names_the_tool_that_the_first_attempt_was_refused() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new()
        .edits(edit(&[]).denied(&["read_file"]))
        .edits(edit(&[]));
    let run = rig.run(&builder, &Verifier::new());
    assert_eq!(run.state, RunState::FailedWorker);
    assert_eq!(
        run.block_reason.unwrap(),
        "builder left no diff after a denied read_file"
    );
}

#[test]
fn each_round_has_a_retry_of_its_own_and_keeps_its_feedback() {
    let Some(rig) = Rig::new() else { return };
    let refused = edit(&[]).denied(&["Bash"]);
    let builder = Builder::new()
        .edits(refused.clone())
        .edits(edit(&[BAD]))
        .edits(refused)
        .edits(edit(&[GOOD]));
    let run = rig.run(&builder, &Verifier::passes());
    assert_eq!((run.state, run.fix_rounds_used), (RunState::Verified, 1));
    assert_eq!(rig.attempts(&run).len(), 5);
    let briefs = builder.briefs();
    assert!(briefs[1].contains("refused a call to: Bash."));
    assert!(briefs[2].contains("src/app.txt is BROKEN"));
    assert!(!briefs[2].contains("## Refused tools"));
    assert!(briefs[3].contains("src/app.txt is BROKEN"));
    assert!(briefs[3].contains("refused a call to: Bash."));
}

#[test]
fn a_retry_keeps_the_committed_work_that_the_refused_attempt_reverted() {
    let Some(rig) = Rig::new() else { return };
    let revert = edit(&[(APP, "hello\n")])
        .deletes("NOTES.md")
        .denied(&["Bash"]);
    let builder = Builder::new()
        .edits(edit(&[BAD, ("NOTES.md", "round one\n")]))
        .edits(revert)
        .edits(edit(&[GOOD]));
    let run = rig.run(&builder, &Verifier::passes());
    assert_eq!(run.state, RunState::Verified);
    let head = run.head_sha.unwrap();
    let shown = |path: &str| rig.git(&["show", &format!("{head}:{path}")]);
    assert_eq!(shown("NOTES.md"), "round one");
    assert_eq!(shown(APP), "hello world");
}

#[test]
fn a_fix_round_that_is_refused_twice_ends_the_run_and_names_only_the_tool() {
    let Some(rig) = Rig::new() else { return };
    let refused = edit(&[]).denied(&["Edit src/private/plan.md"]);
    let builder = Builder::new()
        .edits(edit(&[BAD]))
        .edits(refused.clone())
        .edits(refused);
    let run = rig.run(&builder, &Verifier::new());
    assert_eq!(
        (run.state, run.fix_rounds_used),
        (RunState::BlockedCircuitBreaker, 1)
    );
    assert_eq!(
        run.block_reason.unwrap(),
        "fix round produced no new commit after a denied Edit (Tier 1 is red)"
    );
}

/// hStack dies before the retry has its attempt in the ledger, or while its builder works.
#[test]
fn a_crash_around_the_retry_does_not_grant_another_one() {
    let Some(rig) = Rig::new() else { return };
    let refused = edit(&[]).denied(&["Write src/private/plan.md"]);
    for (is_fix_round, before_the_retry) in
        [(false, true), (false, false), (true, true), (true, false)]
    {
        let first = Builder::new();
        let first = if is_fix_round {
            first.edits(edit(&[BAD]))
        } else {
            first
        };
        let builder = first
            .edits(refused.clone())
            .acts(|_| Err(DriverError::Refused("hstack died".to_owned())));
        let error = rig
            .try_run(&Item::default(), &builder, &Verifier::new())
            .unwrap_err();
        assert_eq!(error.to_string(), "hstack died");
        let crashed = rig.last_run();
        if before_the_retry {
            let (events, attempts) = (rig.events(&crashed), rig.attempts(&crashed));
            rig.rewind(&crashed, events.len(), attempts.len() - 1);
        }
        assert_eq!(crashed.state, RunState::Executing);

        let builder = Builder::new().edits(refused.clone());
        let resumed = rig
            .resume(&crashed.run_id, &builder, &Verifier::new())
            .unwrap();
        let (state, reason) = if is_fix_round {
            (
                RunState::BlockedCircuitBreaker,
                "fix round produced no new commit after a denied Write (Tier 1 is red)",
            )
        } else {
            (
                RunState::FailedWorker,
                "builder left no diff after a denied Write",
            )
        };
        assert_eq!(
            (resumed.state, resumed.block_reason.as_deref()),
            (state, Some(reason))
        );
        let brief = &builder.briefs()[0];
        assert!(brief.contains("refused a call to: Write."));
        assert_eq!(brief.contains("src/app.txt is BROKEN"), is_fix_round);
    }
}

#[test]
fn a_quota_stop_on_the_retry_does_not_grant_another_one() {
    let Some(rig) = Rig::new() else { return };
    let refused = edit(&[]).denied(&["Bash"]);
    let builder = Builder::new()
        .edits(refused.clone())
        .edits(edit(&[]).ends(BuilderEnd::QuotaExhausted));
    let blocked = rig.run(&builder, &Verifier::new());
    assert_eq!(blocked.state, RunState::BlockedBuilderQuota);
    let builder = Builder::new().edits(refused);
    let resumed = rig.resume(&blocked.run_id, &builder, &Verifier::new());
    let resumed = resumed.unwrap();
    assert_eq!(resumed.state, RunState::FailedWorker);
    assert_eq!(
        resumed.block_reason.unwrap(),
        "builder left no diff after a denied Bash"
    );
}

#[test]
fn an_attempt_is_on_record_when_the_commit_fails() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new().acts(|request| {
        git(request.cwd, &["checkout", "-q", "-b", "elsewhere"]);
        Ok(edit(&[GOOD]).make(request))
    });
    let error = rig
        .try_run(&Item::default(), &builder, &Verifier::new())
        .unwrap_err();
    assert!(matches!(error, EngineError::Git(_)));
    assert!(error.to_string().contains("is not on branch"), "{error}");
    let run = rig.last_run();
    assert_eq!(run.state, RunState::Executing);
    let attempts = rig.attempts(&run);
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].status(), AttemptStatus::Done);
    assert_eq!(attempts[0].head_sha, None);
    assert_eq!(rig.git(&["for-each-ref", "refs/heads/"]), "");
}

#[test]
fn a_refused_call_does_not_stop_a_change() {
    let Some(rig) = Rig::new() else { return };
    let denials = ["Bash", "Write(.git/config)"];
    let builder = Builder::new().edits(edit(&[GOOD]).denied(&denials));
    let run = rig.run(&builder, &Verifier::passes());
    assert_eq!(run.state, RunState::Verified);
    let events = rig.events(&run);
    let gate = events
        .iter()
        .find(|event| event.to_state == Some(RunState::DiffGate))
        .unwrap();
    let detail = serde_json::json!({"status": "done", "denials": denials});
    assert_eq!(serde_json::Value::from(gate.detail.clone()), detail);
    assert_eq!(gate.head_sha, run.head_sha);
    assert!(rig.results(&run, GateName::Builder).is_empty());
}

/// The edits of a stopped builder wait outside the branch, and the next one of the round has them.
#[test]
fn the_edits_of_a_stopped_builder_come_back_once() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new()
        .edits(edit(&[(APP, "half\n"), ("NEW.md", "new\n")]).ends(BuilderEnd::QuotaExhausted));
    let blocked = rig.run(&builder, &Verifier::new());
    let saved = rig.results(&blocked, GateName::UnfinishedWork);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].0.as_ref(), Some(&blocked.base_sha));
    let detail = &saved[0].1;
    assert_eq!(detail["summary"], "saved 2 files of the stopped builder");
    assert_eq!(detail["passed"], true);
    assert_eq!(rig.git(&["for-each-ref", "refs/heads/"]), "");

    let builder = Builder::new().acts(|request| {
        let half = std::fs::read_to_string(request.cwd.join("NEW.md")).unwrap();
        assert_eq!(half, "new\n");
        write(request.cwd, GOOD.0, GOOD.1);
        Ok(edit(&[]).make(request))
    });
    let run = rig
        .resume(&blocked.run_id, &builder, &Verifier::passes())
        .unwrap();
    assert_eq!(run.state, RunState::Verified);
    let brief = &builder.briefs()[0];
    assert!(brief.contains("NEW.md"), "{brief}");
    let details = rig.details(&run, GateName::UnfinishedWork);
    assert_eq!(details.len(), 2);
    assert_eq!(
        details[1]["summary"],
        "brought back 2 files of a stopped builder"
    );
    assert_eq!(details[1].get("commit"), None);
    let attempt = &rig.attempts(&run)[0];
    assert_eq!(attempt.outcome.as_ref().unwrap().status, EndStatus::Blocked);
}

/// They would go into the next commit, so they must keep the rules too.
#[test]
fn saved_edits_that_break_a_rule_do_not_come_back() {
    let Some(rig) = Rig::new() else { return };
    let protected = ("config/settings.yml", "level: 9\n");
    let stopped = edit(&[GOOD, protected]).ends(BuilderEnd::QuotaExhausted);
    let blocked = rig.run(&Builder::new().edits(stopped), &Verifier::new());
    let builder = Builder::new().acts(|request| {
        for (path, text) in [(APP, "hello\n"), ("config/settings.yml", "level: 1\n")] {
            let found = std::fs::read_to_string(request.cwd.join(path)).unwrap();
            assert_eq!(found, text);
        }
        Ok(edit(&[GOOD]).make(request))
    });
    let run = rig
        .resume(&blocked.run_id, &builder, &Verifier::passes())
        .unwrap();
    assert_eq!(run.state, RunState::Verified);
    let details = rig.details(&run, GateName::UnfinishedWork);
    assert_eq!(details[1]["passed"], false);
    assert_eq!(
        details[1]["summary"],
        "the saved edits did not come back, so the builder starts clean: protected_path \
         config/settings.yml: path is protected"
    );
}

/// A kill between the clone and the state after it.
#[test]
fn a_clone_that_a_killed_hstack_made_is_used_again() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new().edits(edit(&[("NEW.md", "new\n")]).ends(BuilderEnd::Failed));
    let run = rig.run(&builder, &Verifier::new());
    rig.rewind(&run, 1, 0);
    let builder = Builder::new().acts(|request| {
        assert!(!request.cwd.join("NEW.md").exists());
        Ok(edit(&[GOOD]).make(request))
    });
    let resumed = rig.resume(&run.run_id, &builder, &Verifier::passes());
    assert_eq!(resumed.unwrap().state, RunState::Verified);
}

/// The names of the files come from a builder, and the reason is shown on a terminal.
#[test]
fn no_control_character_of_a_file_name_is_kept_with_the_saved_edits() {
    let Some(rig) = Rig::new() else { return };
    let odd = ("config/\u{1b}[2J.yml", "level: 9\n");
    let stopped = edit(&[GOOD, odd]).ends(BuilderEnd::QuotaExhausted);
    let blocked = rig.run(&Builder::new().edits(stopped), &Verifier::new());
    let builder = Builder::new().edits(edit(&[GOOD]));
    let run = rig
        .resume(&blocked.run_id, &builder, &Verifier::passes())
        .unwrap();
    let details = rig.details(&run, GateName::UnfinishedWork);
    let summary = details[1]["summary"].as_str().unwrap();
    assert!(summary.contains("config/"), "{summary}");
    assert!(!summary.contains(char::is_control), "{summary:?}");
}

/// The next step would work beside an attempt that still seems to run.
#[test]
fn a_run_stops_if_the_end_of_an_attempt_is_not_on_record() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new().acts(|request| {
        let run = rig.last_run();
        let outcome = AttemptOutcome {
            status: EndStatus::Failed,
            verdict: None,
            cost_usd: None,
            duration_s: None,
            finished_at: Timestamp::now(),
        };
        let attempt = &rig.attempts(&run)[0];
        rig.ledger()
            .finish_attempt(&run.run_id, attempt.attempt_id, None, outcome)
            .unwrap();
        Ok(edit(&[GOOD]).make(request))
    });
    let ended = rig.try_run(&Item::default(), &builder, &Verifier::new());
    assert!(ended.unwrap_err().to_string().contains("already finished"));
    assert_eq!(rig.last_run().state, RunState::Executing);
}
