use crate::engine::locked::LockedRun;
use crate::engine::{EngineError, refused};
use crate::pystr::strip;
use crate::store::Transition;
use crate::text::redact::redact_secrets;
use crate::types::{HstackHome, Reason, RunId, RunRecord, RunState};

/// Ends a run that will not be published. It goes to ABORTED with the reason.
///
/// # Errors
///
/// If the run has ended, if a write to GitHub is pending, and if its pull request is open.
pub fn close_run(
    home: &HstackHome,
    run_id: &RunId,
    reason: &Reason,
) -> Result<RunRecord, EngineError> {
    let locked = LockedRun::open(home, run_id)?;
    locked.refuse_pending_action()?;
    let state = locked.run.state;
    if state == RunState::PrOpened {
        return refused(format!(
            "run {run_id} is PR_OPENED; close its PR on GitHub, then run `hstack resume {run_id}`"
        ));
    }
    if state.is_final() {
        return refused(format!(
            "run {run_id} is already final in state {state}; nothing to close"
        ));
    }
    locked.clear_earlier_process()?;
    let reason = redact_secrets(strip(reason.as_str()));
    let step = Transition {
        from: Some(state),
        block_reason: Some(format!("closed by the owner: {reason}")),
        ..Transition::to(RunState::Aborted)
    };
    Ok(locked.ledger.transition(run_id, step)?)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::os::fs::resolve;
    use crate::scratch::{Prefix, Scratch};
    use crate::store::{Ledger, NewAttempt, RepoLock, StoreError};
    use crate::types::{
        AttemptRole, AttemptStatus, CommitId, DriverName, EffortLevel, PendingAction, RulesStamp,
        Timestamp, Vendor, WorkerConfig,
    };

    fn new_run(state: RunState) -> RunRecord {
        let now = Timestamp::now();
        RunRecord {
            run_id: "run0001".parse().unwrap(),
            work_item_id: "wi-1".parse().unwrap(),
            repo_id: "widgets".parse().unwrap(),
            spec_path: "/specs/wi-1.md".to_owned(),
            spec_sha256: "c".repeat(64),
            base_branch: "main".to_owned(),
            base_sha: "a".repeat(40).parse::<CommitId>().unwrap(),
            branch_name: "hstack/wi-1-run0001".to_owned(),
            clone_path: "/work/run0001".to_owned(),
            head_sha: Some("b".repeat(40).parse::<CommitId>().unwrap()),
            builder_vendor: Vendor::Anthropic,
            verifier_vendor: Vendor::Google,
            state,
            block_reason: None,
            pending_action: None,
            fix_rounds_used: 0,
            override_sha: None,
            pr_number: None,
            pr_url: None,
            created_at: now.clone(),
            updated_at: now,
            allow_same_vendor_verifier: false,
            progress: None,
        }
    }

    fn home_with(state: RunState) -> (TempDir, HstackHome, RunId) {
        let folder = tempdir().unwrap();
        let home = HstackHome::new(resolve(folder.path()));
        let run = new_run(state);
        let run_id = run.run_id.clone();
        Ledger::new(home.clone()).create_run(&run).unwrap();
        (folder, home, run_id)
    }

    fn leave_attempt_and_folder(home: &HstackHome, run_id: &RunId) -> (PathBuf, u64) {
        let ledger = Ledger::new(home.clone());
        let artifacts = home.run(run_id).join("attempts/verifier-1");
        fs::create_dir_all(artifacts.join("home")).unwrap();
        let worker = WorkerConfig::new(
            AttemptRole::Verifier,
            DriverName::Agy,
            "gemini-4-neon",
            EffortLevel::High,
        )
        .unwrap();
        let run = ledger.run(run_id).unwrap();
        let attempt = ledger
            .start_attempt(&NewAttempt {
                run_id,
                role: AttemptRole::Verifier,
                worker: &worker,
                head_sha: run.head_sha.as_ref(),
                artifact_dir: &artifacts,
                rules: &RulesStamp::of_this_hstack(&"0".repeat(64)),
            })
            .unwrap();
        let scratch = Scratch::for_run(home, run_id);
        let folder = scratch
            .recorded_folder(home.root(), Prefix::Holdout)
            .unwrap();
        let path = folder.path().to_owned();
        std::mem::forget(folder);
        std::mem::forget(scratch);
        (path, attempt.attempt_id)
    }

    #[test]
    fn close_ends_a_movable_run_and_clears_what_a_killed_one_left() {
        let (_folder, home, run_id) = home_with(RunState::Tier3Reviewing);
        let (leftover, attempt_id) = leave_attempt_and_folder(&home, &run_id);
        let reason: Reason = "  replaced, see ghp_Heron0123456789abcdefABCDEF012345  "
            .parse()
            .unwrap();
        let closed = close_run(&home, &run_id, &reason).unwrap();
        assert_eq!(closed.state, RunState::Aborted);
        assert_eq!(
            closed.block_reason.as_deref(),
            Some("closed by the owner: replaced, see [REDACTED]")
        );
        assert!(!leftover.exists());
        let attempts = Ledger::new(home).attempts(&run_id).unwrap();
        assert_eq!(attempts[0].attempt_id, attempt_id);
        assert_eq!(attempts[0].status(), AttemptStatus::Failed);
    }

    #[test]
    fn close_refuses_before_clearing_the_run() {
        let (_folder, home, run_id) = home_with(RunState::Verified);
        let (leftover, _) = leave_attempt_and_folder(&home, &run_id);
        let ledger = Ledger::new(home.clone());
        let head = ledger.run(&run_id).unwrap().head_sha.unwrap();
        ledger
            .set_pending_action(&run_id, PendingAction::Push, &head, serde_json::Map::new())
            .unwrap();
        let reason: Reason = "not needed".parse().unwrap();
        let error = close_run(&home, &run_id, &reason).unwrap_err();
        assert_eq!(
            error.to_string(),
            "run run0001 has pending action push; run `hstack resume run0001`"
        );
        assert!(leftover.exists());
        assert_eq!(
            ledger.attempts(&run_id).unwrap()[0].status(),
            AttemptStatus::Running
        );

        let (_folder, home, run_id) = home_with(RunState::PrOpened);
        let error = close_run(&home, &run_id, &reason).unwrap_err();
        assert_eq!(
            error.to_string(),
            "run run0001 is PR_OPENED; close its PR on GitHub, then run `hstack resume run0001`"
        );

        let (_folder, home, run_id) = home_with(RunState::Merged);
        let error = close_run(&home, &run_id, &reason).unwrap_err();
        assert_eq!(
            error.to_string(),
            "run run0001 is already final in state MERGED; nothing to close"
        );
    }

    #[test]
    fn close_refuses_while_another_hstack_holds_the_repo() {
        let (_folder, home, run_id) = home_with(RunState::Verified);
        let lock = RepoLock::acquire(&home, &"widgets".parse().unwrap()).unwrap();
        let reason: Reason = "not needed".parse().unwrap();
        let error = close_run(&home, &run_id, &reason).unwrap_err();
        assert!(matches!(
            error,
            EngineError::Store(StoreError::Locked { .. })
        ));
        assert!(
            error
                .to_string()
                .contains("repo widgets is locked by another run")
        );
        drop(lock);
        let closed = close_run(&home, &run_id, &reason).unwrap();
        assert_eq!(closed.state, RunState::Aborted);
    }
}
