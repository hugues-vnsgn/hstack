use crate::engine::EngineError;
use crate::scratch::Scratch;
use crate::store::{Ledger, RepoLock};
use crate::types::{HstackHome, RunId, RunRecord};

/// A run that no other hStack can touch now. Every command on a run that exists starts with it.
///
/// Dropping it deletes the temporary folders of this process, and only then frees the repo.
#[expect(
    dead_code,
    reason = "close, publish, merge, override and resume use it with their bodies"
)]
#[derive(Debug)]
pub(super) struct LockedRun {
    pub(super) ledger: Ledger,
    /// As it was once the lock was taken.
    pub(super) run: RunRecord,
    pub(super) scratch: Scratch,
    lock: RepoLock,
}

#[expect(
    dead_code,
    reason = "close, publish, merge, override and resume call it with their bodies"
)]
impl LockedRun {
    /// # Errors
    ///
    /// If there is no such run, and if another hStack holds the repo.
    pub(super) fn open(home: &HstackHome, run_id: &RunId) -> Result<Self, EngineError> {
        let _ = (home, run_id);
        todo!()
    }

    /// # Errors
    ///
    /// If a write to GitHub has begun and nobody knows how it ended. Only `hstack resume` may go on
    /// then.
    pub(super) fn refuse_pending_action(&self) -> Result<(), EngineError> {
        todo!()
    }

    /// Stops what a killed hStack left running for this run, notes its attempts as failed and
    /// deletes its temporary folders.
    ///
    /// Call it after every check that can refuse the command, because it changes the ledger.
    ///
    /// # Errors
    ///
    /// If the ledger cannot be written.
    pub(super) fn clear_earlier_process(&self) -> Result<(), EngineError> {
        todo!("drivers::stop_leftover_worker for each running attempt, then Scratch::clear_earlier")
    }
}
