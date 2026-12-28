use crate::engine::EngineError;
use crate::types::{CommitId, HstackHome, PullRequest, RunId};

/// Pushes the commit of a VERIFIED run and opens its pull request.
///
/// # Errors
///
/// If the run is not VERIFIED at `commit`, if a write is pending, and if the draft shows a private
/// path. After a failed write the ledger says whether `hstack resume` has to ask GitHub.
pub fn publish_verified_run(
    home: &HstackHome,
    run_id: &RunId,
    commit: &CommitId,
) -> Result<PullRequest, EngineError> {
    let _ = (home, run_id, commit);
    todo!()
}
