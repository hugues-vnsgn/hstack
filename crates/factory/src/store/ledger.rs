use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::store::StoreError;
use crate::types::{
    AttemptLiveness, AttemptOutcome, AttemptRecord, AttemptRole, CommitId, Detail, EventKind,
    EventRecord, HstackHome, PendingAction, PrDraft, RunId, RunRecord, RunState, WorkerBeat,
    WorkerConfig,
};

/// `ledger.db` in the hStack home.
///
/// Each call opens the file for itself and ends with one whole transaction, so a kill at any moment
/// leaves the ledger as it was before the call or after it.
#[derive(Debug, Clone)]
pub struct Ledger {
    home: HstackHome,
    read_only: bool,
}

/// A step of a run to another state. A field that is `None` leaves the value of the run as it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    pub to: RunState,
    /// Refuses the step if the run is in another state by now.
    pub from: Option<RunState>,
    pub head_sha: Option<CommitId>,
    pub fix_rounds_used: Option<u64>,
    pub override_sha: Option<CommitId>,
    pub pr: Option<PrLink>,
    /// Why the run stops there. It replaces the old reason, also if it is `None`.
    pub block_reason: Option<String>,
    /// What the event says beside the reason.
    pub detail: Detail,
}

impl Transition {
    /// A step that only changes the state and forgets why the run had stopped.
    pub fn to(to: RunState) -> Self {
        Self {
            to,
            from: None,
            head_sha: None,
            fix_rounds_used: None,
            override_sha: None,
            pr: None,
            block_reason: None,
            detail: Detail::new(),
        }
    }
}

/// The pull request of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrLink {
    pub number: u64,
    pub url: String,
}

/// A worker that is about to start.
#[derive(Debug, Clone, Copy)]
pub struct NewAttempt<'a> {
    pub run_id: &'a RunId,
    pub role: AttemptRole,
    pub worker: &'a WorkerConfig,
    /// The commit that a verifier judges. A builder has none yet.
    pub head_sha: Option<&'a CommitId>,
    pub artifact_dir: &'a Path,
}

/// How a write to GitHub ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeOutputOutcome {
    Done,
    Failed,
}

/// The end of a pending action.
#[derive(Debug, Clone, PartialEq)]
pub struct SafeOutputEnd {
    pub outcome: SafeOutputOutcome,
    pub head_sha: Option<CommitId>,
    /// What the event says. The ledger adds the `action`.
    pub detail: Detail,
    /// `None` leaves the pull request of the run as it is.
    pub pr: Option<PrLink>,
    /// The state that follows, in the same transaction. `None` leaves the run where it is.
    pub then: Option<NextState>,
}

/// The state that a run gets when its pending action ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextState {
    pub to: RunState,
    pub block_reason: Option<String>,
}

impl Ledger {
    /// The ledger for a command that changes it. Touches no file yet.
    ///
    /// The first call upgrades a ledger of an older schema and keeps a copy of it.
    pub fn new(home: HstackHome) -> Self {
        Self {
            home,
            read_only: false,
        }
    }

    /// The ledger for a command that only looks. It makes no file and upgrades none.
    pub fn read_only(home: HstackHome) -> Self {
        Self {
            home,
            read_only: true,
        }
    }

    /// The ledger, with every run that a version before 0.2.0 kept in `runs/<run id>/status.json`.
    /// This is `open_store` of 0.3.1, which every command that works on a run calls first.
    ///
    /// # Errors
    ///
    /// If one of those files is damaged.
    pub fn open(home: HstackHome) -> Result<Self, StoreError> {
        let _ = Self::new(home);
        todo!()
    }

    pub fn home(&self) -> &HstackHome {
        &self.home
    }

    /// The file itself, for messages.
    pub fn path(&self) -> PathBuf {
        self.home.ledger()
    }

    /// Adds a run. Makes the ledger if there is none.
    ///
    /// # Errors
    ///
    /// [`StoreError::RunExists`].
    pub fn create_run(&self, run: &RunRecord) -> Result<(), StoreError> {
        let _ = (self.read_only, run);
        todo!()
    }

    /// # Errors
    ///
    /// [`StoreError::NoRun`], also if there is no ledger. So do all calls that take a run id.
    pub fn run(&self, run_id: &RunId) -> Result<RunRecord, StoreError> {
        let _ = run_id;
        todo!()
    }

    /// Every run, the newest first. None if there is no ledger.
    ///
    /// # Errors
    ///
    /// If the ledger cannot be read.
    pub fn runs(&self) -> Result<Vec<RunRecord>, StoreError> {
        todo!()
    }

    /// Moves a run to another state, writes the event of it and gives the run as it is now.
    ///
    /// # Errors
    ///
    /// [`StoreError::Moved`] and [`StoreError::IllegalTransition`].
    pub fn transition(&self, run_id: &RunId, step: Transition) -> Result<RunRecord, StoreError> {
        let _ = (run_id, step);
        todo!()
    }

    /// Adds an attempt that runs from now on. The ledger gives it its number.
    ///
    /// # Errors
    ///
    /// If the vendor of the worker is not the one that the run began with.
    pub fn start_attempt(&self, attempt: &NewAttempt<'_>) -> Result<AttemptRecord, StoreError> {
        let _ = attempt;
        todo!()
    }

    /// Writes how an attempt ended. `head_sha` is what a builder committed or a verifier judged.
    ///
    /// # Errors
    ///
    /// If it has ended before, and if a second verdict on one commit would exist.
    pub fn finish_attempt(
        &self,
        run_id: &RunId,
        attempt_id: u64,
        head_sha: Option<&CommitId>,
        outcome: AttemptOutcome,
    ) -> Result<AttemptRecord, StoreError> {
        let _ = (run_id, attempt_id, head_sha, outcome);
        todo!()
    }

    /// Writes a sign of life of a running attempt. Does nothing once it has ended.
    ///
    /// # Errors
    ///
    /// If the ledger cannot be written. The worker goes on, so the caller ignores this.
    pub fn beat_attempt(
        &self,
        run_id: &RunId,
        attempt_id: u64,
        beat: &WorkerBeat,
    ) -> Result<(), StoreError> {
        let _ = (run_id, attempt_id, beat);
        todo!()
    }

    /// The attempts of a run, the first one first.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`].
    pub fn attempts(&self, run_id: &RunId) -> Result<Vec<AttemptRecord>, StoreError> {
        let _ = run_id;
        todo!()
    }

    /// The last sign of life of each attempt, by its number.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`].
    pub fn liveness(&self, run_id: &RunId) -> Result<BTreeMap<u64, AttemptLiveness>, StoreError> {
        let _ = run_id;
        todo!()
    }

    /// Whether a verifier that was done gave this commit a PASS.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`].
    pub fn has_passing_verdict(
        &self,
        run_id: &RunId,
        head_sha: &CommitId,
    ) -> Result<bool, StoreError> {
        let _ = (run_id, head_sha);
        todo!()
    }

    /// Adds an event that changes nothing else about the run.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`].
    pub fn record_event(
        &self,
        run_id: &RunId,
        kind: EventKind,
        head_sha: Option<&CommitId>,
        detail: Detail,
    ) -> Result<(), StoreError> {
        let _ = (run_id, kind, head_sha, detail);
        todo!()
    }

    /// The events of a run, the first one first.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`].
    pub fn events(&self, run_id: &RunId) -> Result<Vec<EventRecord>, StoreError> {
        let _ = run_id;
        todo!()
    }

    /// Notes a write to GitHub before it begins. The ledger adds the `action` to the event.
    ///
    /// # Errors
    ///
    /// [`StoreError::Pending`] if another one has not ended.
    pub fn set_pending_action(
        &self,
        run_id: &RunId,
        action: PendingAction,
        head_sha: &CommitId,
        detail: Detail,
    ) -> Result<RunRecord, StoreError> {
        let _ = (run_id, action, head_sha, detail);
        todo!()
    }

    /// Notes how the pending write ended, and moves the run if that follows from it.
    ///
    /// # Errors
    ///
    /// [`StoreError::NothingPending`] and [`StoreError::IllegalTransition`].
    pub fn clear_pending_action(
        &self,
        run_id: &RunId,
        end: SafeOutputEnd,
    ) -> Result<RunRecord, StoreError> {
        let _ = (run_id, end);
        todo!()
    }

    /// Writes the title and text for the pull request to `runs/<run id>/pr-draft.json`.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`], and if the file cannot be written.
    pub fn save_pr_draft(&self, run_id: &RunId, draft: &PrDraft) -> Result<(), StoreError> {
        let _ = (run_id, draft);
        todo!()
    }

    /// # Errors
    ///
    /// As [`Ledger::run`], and if the file is missing or damaged.
    pub fn load_pr_draft(&self, run_id: &RunId) -> Result<PrDraft, StoreError> {
        let _ = run_id;
        todo!()
    }

    /// The cursor of the newest event of all runs, or 0. See [`Ledger::events_since`].
    ///
    /// # Errors
    ///
    /// If the ledger cannot be read.
    pub fn last_event_cursor(&self) -> Result<i64, StoreError> {
        todo!()
    }

    /// At most `limit` events of all runs that came after `cursor`, each with its own cursor.
    ///
    /// # Errors
    ///
    /// If the ledger cannot be read.
    pub fn events_since(
        &self,
        cursor: i64,
        limit: usize,
    ) -> Result<Vec<(i64, EventRecord)>, StoreError> {
        let _ = (cursor, limit);
        todo!()
    }

    /// The journal mode of the ledger and whether it checks foreign keys. Without a ledger it tries
    /// both on a new one that it deletes again. `hstack doctor` shows the answer.
    ///
    /// # Errors
    ///
    /// If the ledger is damaged, and if SQLite cannot make one here.
    pub fn check_health(&self) -> Result<(String, bool), StoreError> {
        todo!()
    }
}
