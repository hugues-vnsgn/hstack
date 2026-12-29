use std::path::Path;

use crate::drivers::stop_leftover_worker;
use crate::engine::{EngineError, refused};
use crate::os::process::Leftover;
use crate::scratch::Scratch;
use crate::store::{Ledger, RepoLock};
use crate::types::{
    AttemptOutcome, AttemptStatus, CommitId, DriverName, EndStatus, HstackHome, RunId, RunRecord,
    Timestamp,
};

/// A run that no other hStack can touch now. Every command on a run that exists starts with it.
///
/// Dropping it deletes the temporary folders of this process, and only then frees the repo.
#[derive(Debug)]
pub(super) struct LockedRun {
    pub(super) ledger: Ledger,
    /// As it was once the lock was taken.
    pub(super) run: RunRecord,
    // The fields are dropped in this order, and the folders must go while the lock holds.
    pub(super) scratch: Scratch,
    #[expect(dead_code, reason = "dropping it frees the repo")]
    lock: RepoLock,
}

impl LockedRun {
    /// # Errors
    ///
    /// If there is no such run, and if another hStack holds the repo.
    pub(super) fn open(home: &HstackHome, run_id: &RunId) -> Result<Self, EngineError> {
        let ledger = Ledger::open(home.clone())?;
        let lock = RepoLock::acquire(home, &ledger.run(run_id)?.repo_id)?;
        Ok(Self {
            // Again, because another hStack may have changed the run before the lock was taken.
            run: ledger.run(run_id)?,
            ledger,
            scratch: Scratch::for_run(home, run_id),
            lock,
        })
    }

    /// # Errors
    ///
    /// If a write to GitHub has begun and nobody knows how it ended. Only `hstack resume` may go on
    /// then.
    pub(super) fn refuse_pending_action(&self) -> Result<(), EngineError> {
        let run_id = &self.run.run_id;
        match self.run.pending_action {
            None => Ok(()),
            Some(action) => refused(format!(
                "run {run_id} has pending action {action}; run `hstack resume {run_id}`"
            )),
        }
    }

    /// # Errors
    ///
    /// If the owner names another commit than the one that the run has now.
    pub(super) fn refuse_other_commit(&self, named: &CommitId) -> Result<(), EngineError> {
        let RunRecord {
            run_id, head_sha, ..
        } = &self.run;
        match head_sha {
            Some(head) if head == named => Ok(()),
            Some(head) => refused(format!(
                "--sha {named} does not match run {run_id} head_sha {head}"
            )),
            None => refused(format!(
                "--sha {named} does not match run {run_id} head_sha None"
            )),
        }
    }

    /// Stops what a killed hStack left running for this run, notes its attempts as failed and
    /// deletes its temporary folders.
    ///
    /// Call it after every other check that can refuse the command, because it changes the ledger.
    ///
    /// # Errors
    ///
    /// If something of it may still run, and if the ledger cannot be written.
    pub(super) fn clear_earlier_process(&self) -> Result<(), EngineError> {
        self.clear_with(stop_leftover_worker)
    }

    fn clear_with(
        &self,
        stop_worker: impl Fn(&Path, DriverName) -> Leftover,
    ) -> Result<(), EngineError> {
        let run_id = &self.run.run_id;
        for attempt in self.ledger.attempts(run_id)? {
            if attempt.status() != AttemptStatus::Running {
                continue;
            }
            let leftover = stop_worker(Path::new(&attempt.artifact_dir), attempt.driver);
            // Before the attempt ends, because nobody looks for the worker of one that has ended.
            refuse_beside(leftover, attempt.driver.as_str())?;
            self.ledger.finish_attempt(
                run_id,
                attempt.attempt_id,
                attempt.head_sha.as_ref(),
                AttemptOutcome {
                    status: EndStatus::Failed,
                    verdict: None,
                    cost_usd: None,
                    duration_s: None,
                    finished_at: Timestamp::now(),
                },
            )?;
        }
        refuse_beside(self.scratch.clear_earlier(), "command")
    }
}

/// Two programs must not work in one folder, so nothing goes on beside a leftover.
///
/// # Errors
///
/// If it may still run. Its record stays, so the next command tries to stop it again.
pub(super) fn refuse_beside(leftover: Leftover, what: &str) -> Result<(), EngineError> {
    match leftover {
        Leftover::StillRuns(error) => refused(format!(
            "the {what} that a killed hStack left may still run: {error}; try again, or stop it first"
        )),
        Leftover::NoRecord | Leftover::Ended | Leftover::Stopped => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    use std::{fs, thread};

    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::engine::github::PendingWrite;
    use crate::scratch::Prefix;
    use crate::store::NewAttempt;
    use crate::types::{
        AttemptRole, EffortLevel, PendingAction, RulesStamp, RunState, Vendor, Verdict,
        WorkerConfig,
    };

    fn ledger_with_run(state: RunState) -> (TempDir, HstackHome, RunId) {
        let folder = tempfile::tempdir().unwrap();
        let home = HstackHome::new(crate::os::fs::resolve(folder.path()));
        let now = Timestamp::now();
        let run = RunRecord {
            run_id: "run0001".parse().unwrap(),
            work_item_id: "wi-1".parse().unwrap(),
            repo_id: "widgets".parse().unwrap(),
            spec_path: "/specs/wi-1.md".to_owned(),
            spec_sha256: "c".repeat(64),
            base_branch: "main".to_owned(),
            base_sha: "a".repeat(40).parse().unwrap(),
            branch_name: "hstack/wi-1-run0001".to_owned(),
            clone_path: "/work/run0001".to_owned(),
            head_sha: Some("b".repeat(40).parse().unwrap()),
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
        };
        Ledger::new(home.clone()).create_run(&run).unwrap();
        (folder, home, run.run_id)
    }

    #[test]
    fn only_one_hstack_has_a_run_and_the_next_one_may_have_it_later() {
        let (_folder, home, run_id) = ledger_with_run(RunState::Verified);
        let locked = LockedRun::open(&home, &run_id).unwrap();
        assert!(matches!(
            LockedRun::open(&home, &run_id),
            Err(EngineError::Store(_))
        ));
        locked.refuse_pending_action().unwrap();
        let head = locked.run.head_sha.clone().unwrap();
        locked
            .ledger
            .set_pending_action(&run_id, PendingAction::Push, &head, serde_json::Map::new())
            .unwrap();
        drop(locked);

        let locked = LockedRun::open(&home, &run_id).unwrap();
        let error = locked.refuse_pending_action().unwrap_err();
        assert_eq!(
            error.to_string(),
            "run run0001 has pending action push; run `hstack resume run0001`"
        );
        assert!(LockedRun::open(&home, &"other".parse().unwrap()).is_err());
    }

    /// Another hStack can change the run between the two looks at the ledger. That moment is short, so
    /// one thread changes the run again and again while this one opens it.
    #[test]
    fn a_command_works_on_the_run_as_the_last_hstack_left_it() {
        let (_folder, home, run_id) = ledger_with_run(RunState::Verified);
        let change = || {
            let Ok(LockedRun { ledger, run, .. }) = &LockedRun::open(&home, &run_id) else {
                return;
            };
            let (head, action) = (run.head_sha.as_ref().unwrap(), PendingAction::Push);
            if ledger.run(&run_id).unwrap().pending_action.is_none() {
                PendingWrite::begin(ledger, run, head, action, json!({})).unwrap();
            } else {
                let write = PendingWrite::left_open(ledger, run, head, action);
                write.failed(json!({})).unwrap();
            }
        };
        let is_over = AtomicBool::new(false);
        let (looks, stale) = thread::scope(|scope| {
            scope.spawn(|| {
                while !is_over.load(Ordering::Relaxed) {
                    change();
                }
            });
            let (mut looks, mut stale) = (0, 0);
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(2) {
                if let Ok(locked) = LockedRun::open(&home, &run_id) {
                    looks += 1;
                    stale += u32::from(locked.run != locked.ledger.run(&run_id).unwrap());
                }
            }
            is_over.store(true, Ordering::Relaxed);
            (looks, stale)
        });
        assert!(looks > 0);
        assert_eq!(stale, 0, "of {looks}");
    }

    /// The next hStack of the repo clears what the record of the run names. So a folder that is
    /// still there once the repo is free could be gone in the middle of its work.
    #[test]
    fn the_temporary_folders_are_gone_before_the_repo_is_free() {
        let (_folder, home, run_id) = ledger_with_run(RunState::Executing);
        let locked = LockedRun::open(&home, &run_id).unwrap();
        let repo_id = locked.run.repo_id.clone();
        let folder = locked.scratch.temp_folder("").unwrap();
        let path = folder.path().to_owned();
        // It stays for the drop of `locked`, which needs a while for so many files.
        std::mem::forget(folder);
        for number in 0..2000 {
            fs::write(path.join(number.to_string()), "").unwrap();
        }
        let waits = thread::spawn(move || {
            while RepoLock::acquire(&home, &repo_id).is_err() {}
            path.exists()
        });
        // The other thread must be there first, or it finds the lock free and learns nothing.
        thread::sleep(Duration::from_millis(50));
        drop(locked);
        assert!(
            !waits.join().unwrap(),
            "a folder was left when the repo was free"
        );
    }

    #[test]
    fn what_a_killed_hstack_left_is_cleared_and_what_it_finished_stays() {
        let (_folder, home, run_id) = ledger_with_run(RunState::Tier3Reviewing);
        let ledger = Ledger::new(home.clone());
        let artifacts = home.run(&run_id).join("attempts").join("verifier-1");
        fs::create_dir_all(artifacts.join("home")).unwrap();
        fs::write(artifacts.join("home/login"), "a login").unwrap();
        let worker = WorkerConfig::new(
            AttemptRole::Verifier,
            DriverName::Agy,
            "gemini-4-neon",
            EffortLevel::High,
        );
        let start = || {
            let run = ledger.run(&run_id).unwrap();
            let attempt = NewAttempt {
                run_id: &run_id,
                role: AttemptRole::Verifier,
                worker: worker.as_ref().unwrap(),
                head_sha: run.head_sha.as_ref(),
                artifact_dir: &artifacts,
                rules: &RulesStamp::of_this_hstack(&"0".repeat(64)),
            };
            ledger.start_attempt(&attempt).unwrap()
        };
        let done = start();
        let outcome = AttemptOutcome {
            status: EndStatus::Done,
            verdict: Some(Verdict::Pass),
            cost_usd: None,
            duration_s: Some(1.0),
            finished_at: Timestamp::now(),
        };
        let head = done.head_sha.as_ref();
        ledger
            .finish_attempt(&run_id, done.attempt_id, head, outcome)
            .unwrap();
        start();
        let killed = Scratch::for_run(&home, &run_id);
        let left = killed
            .recorded_folder(home.root(), Prefix::Holdout)
            .unwrap();
        let path = left.path().to_owned();
        std::mem::forget(left);
        std::mem::forget(killed);
        assert!(path.exists());

        let locked = LockedRun::open(&home, &run_id).unwrap();
        let before = ledger.attempts(&run_id).unwrap();
        let fails = |_: &Path, _| Leftover::StillRuns(std::io::Error::other("no luck"));
        let error = locked.clear_with(fails).unwrap_err().to_string();
        let said = "the agy that a killed hStack left may still run: no luck; ";
        assert!(error.starts_with(said), "{error}");
        assert_eq!(ledger.attempts(&run_id).unwrap(), before);
        assert!(path.exists());

        locked.clear_earlier_process().unwrap();
        let attempts = ledger.attempts(&run_id).unwrap();
        let ends: Vec<_> = attempts
            .iter()
            .map(|attempt| (attempt.status(), attempt.verdict()))
            .collect();
        assert_eq!(
            ends,
            [
                (AttemptStatus::Done, Some(Verdict::Pass)),
                (AttemptStatus::Failed, None)
            ]
        );
        assert_eq!(attempts[1].head_sha, attempts[0].head_sha);
        assert_eq!(attempts[1].outcome.as_ref().unwrap().duration_s, None);
        assert!(!path.exists());
        assert!(!artifacts.join("home").exists());
    }
}
