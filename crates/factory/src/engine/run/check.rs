use std::fs;
use std::path::PathBuf;

use serde_json::json;

use crate::engine::EngineError;
use crate::engine::holdout::{self, HoldoutRoom};
use crate::engine::run::history::{self, HeadCheck};
use crate::engine::run::{Work, fields};
use crate::git::copy_cache_dirs;
use crate::os::fs::FsError;
use crate::scratch::TempFolder;
use crate::store::{GateResult, Transition};
use crate::types::{
    Argv, CommitId, DriverName, GateName, HoldoutOutcome, HoldoutPin, HoldoutSet, Progress,
    RunRecord, RunState,
};

/// The folder of a worker that only reads. It is gone when this is dropped.
pub(super) struct ReadingRoom<'a> {
    pub(super) cwd: PathBuf,
    _folder: TempFolder<'a>,
}

impl Work<'_> {
    /// Runs Tier 1 and the hidden test sets on the head.
    pub(super) fn check_head(&mut self) -> Result<RunRecord, EngineError> {
        if let Some(Progress::First(playbook)) = self.record.progress {
            return self.check_first_step(playbook);
        }
        let head = self.head()?.clone();
        // A red head on record stays red, so a kill during the base check cannot buy it a second
        // try.
        let on_record = history::last_head_check(&self.events()?, &head);
        let check = match on_record.filter(|check| !check.passed) {
            Some(red) => red,
            None => self.run_tier1_on_head(&head, &[])?,
        };
        if !check.passed {
            if let Some(blocked) = self.check_base_for(&check.failed_commands)? {
                return Ok(blocked);
            }
            let feedback = history::tier1_feedback(&head, &check.summary);
            return self.fix_round(feedback, "Tier 1 is red", "");
        }
        for pin in &self.holdouts {
            let set = self.load_pinned(pin)?;
            let name = &pin.name;
            let outcome = self.holdout_room(&head).run(&set, None)?;
            if outcome == HoldoutOutcome::Shadowed {
                let reason = format!("head {head} shadows an overlay path of holdout set {name}");
                return self.block(RunState::BlockedCircuitBreaker, reason);
            }
            let passed = outcome == HoldoutOutcome::Pass;
            let gate = GateName::Holdout;
            self.record_gate(
                Some(&head),
                json!({"gate": gate, "set": name, "sha256": pin.sha256, "passed": passed}),
            )?;
            if !passed {
                let failure = format!("Holdout set {name} is red");
                let command = self.check_command(name);
                let advice = format!(". The set itself can be wrong, so run {command}");
                return self.fix_round(history::holdout_feedback(&head), &failure, &advice);
            }
        }
        self.tier1_summary = check.summary;
        self.advance(Transition::to(RunState::Tier3Reviewing))
    }

    pub(super) fn run_tier1_on_head(
        &self,
        head: &CommitId,
        may_fail: &[Argv],
    ) -> Result<HeadCheck, EngineError> {
        let tier1 = self.run_tier1(head, &self.repo.verification.tier1_commands, may_fail)?;
        let passed = tier1.passed();
        let more = if passed {
            json!({})
        } else {
            json!({"failed_commands": tier1.failed_commands})
        };
        self.record_summary(GateName::HeadTier1, head, passed, &tier1.summary, more)?;
        Ok(HeadCheck {
            passed,
            summary: tier1.summary,
            failed_commands: tier1.failed_commands,
        })
    }

    /// Sends the run back to a builder, or blocks it if it has had all its fix rounds.
    ///
    /// `feedback` is for the builder, and `failure` and `advice` are for the owner.
    pub(super) fn fix_round(
        &mut self,
        feedback: String,
        failure: &str,
        advice: &str,
    ) -> Result<RunRecord, EngineError> {
        self.fix_round_from(None, None, feedback, failure, advice)
    }

    /// As [`Work::fix_round`], but the builder goes on from `start` and not from the head, and
    /// `gate` is on record with the move.
    pub(super) fn fix_round_from(
        &mut self,
        start: Option<&CommitId>,
        gate: Option<GateResult>,
        feedback: String,
        failure: &str,
        advice: &str,
    ) -> Result<RunRecord, EngineError> {
        let (used, limit) = (
            self.record.fix_rounds_used,
            self.repo.budgets.max_fix_rounds(),
        );
        if used >= limit {
            let reason = format!("{failure} after {used} of {limit} fix rounds{advice}");
            return self.advance(Transition {
                gate,
                block_reason: Some(reason),
                ..Transition::to(RunState::BlockedCircuitBreaker)
            });
        }
        self.feedback = Some(feedback);
        let round = used + 1;
        self.advance(Transition {
            head_sha: start.cloned(),
            fix_rounds_used: Some(round),
            gate,
            detail: fields(json!({"fix_round": round, "failure": failure})),
            ..Transition::to(RunState::Executing)
        })
    }

    pub(super) fn load_pinned(&self, pin: &HoldoutPin) -> Result<HoldoutSet, EngineError> {
        let (home, run_id) = (self.ledger.home(), &self.record.run_id);
        holdout::load_pinned(home, &self.repo.repo_id, run_id, pin)
    }

    pub(super) fn holdout_room<'b>(&'b self, commit: &'b CommitId) -> HoldoutRoom<'b> {
        HoldoutRoom {
            home: self.ledger.home(),
            repo: self.repo,
            mirror: self.mirror,
            deps: self.deps.as_ref(),
            commit,
            scratch: self.scratch,
        }
    }

    /// Where a worker starts that may change nothing. `claude` finds the files of the commit there,
    /// without a history to look things up in. `agy` opens no file, so it finds nothing.
    pub(super) fn reading_room(
        &self,
        driver: DriverName,
        commit: &CommitId,
    ) -> Result<ReadingRoom<'_>, EngineError> {
        let folder = self.scratch.temp_folder("hstack-read-")?;
        let cwd = match driver {
            DriverName::Agy => folder.path().to_owned(),
            DriverName::Claude => {
                let checkout = folder.path().join("checkout");
                self.mirror.checkout(commit, &checkout, None)?;
                let git = checkout.join(".git");
                fs::remove_dir_all(&git).map_err(|source| FsError::new(git, source))?;
                checkout
            }
        };
        Ok(ReadingRoom {
            cwd,
            _folder: folder,
        })
    }

    /// A temporary folder with a fresh checkout of a commit and the cached folders of the tools,
    /// as [`crate::gates::CheckRoom`] wants it.
    pub(super) fn check_folder(&self, commit: &CommitId) -> Result<TempFolder<'_>, EngineError> {
        let setup = &self.repo.setup;
        // No prefix, because commands open Unix sockets below this path, and its length has a limit.
        let folder = self.scratch.temp_folder("")?;
        let deps = self.deps.as_ref();
        let copied = deps.map(|deps| (deps, setup.lockfiles.as_slice()));
        self.mirror
            .checkout(commit, &folder.path().join("checkout"), copied)?;
        let home = folder.path().join("tmp").join("home");
        copy_cache_dirs(deps, &setup.cache_dirs, &home)?;
        Ok(folder)
    }
}
