use crate::engine::EngineError;
use crate::types::{CommitId, HstackHome, Reason, RunId, RunRecord};

/// Makes a run VERIFIED on the word of the owner, because its verifier could not decide.
///
/// # Errors
///
/// If the run is not BLOCKED_VERIFIER_UNAVAILABLE at `commit`, if the spec has changed, and if a
/// hidden test set has no green result at that commit.
pub fn override_verifier(
    home: &HstackHome,
    run_id: &RunId,
    commit: &CommitId,
    reason: &Reason,
) -> Result<RunRecord, EngineError> {
    let _ = (home, run_id, commit, reason);
    todo!()
}
