use crate::engine::EngineError;
use crate::types::{HstackHome, Reason, RunId, RunRecord};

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
    let _ = (home, run_id, reason);
    todo!()
}
