use crate::engine::{EngineError, Workers};
use crate::types::{HstackHome, RunId, RunRecord};

/// Goes on with a run that was stopped or blocked, and works on it until it is VERIFIED or blocked.
///
/// If a write to GitHub has begun, or a pull request is open, it asks GitHub what became of it and
/// brings the ledger up to date.
///
/// # Errors
///
/// If the run is in a state from which none can go on, if the owner changed the spec or the vendors
/// since it began, and if another run holds the repo.
pub fn resume_run(
    home: &HstackHome,
    run_id: &RunId,
    workers: Workers<'_>,
) -> Result<RunRecord, EngineError> {
    let _ = (home, run_id, workers);
    todo!()
}
