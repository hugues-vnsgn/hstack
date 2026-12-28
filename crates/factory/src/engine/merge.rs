use crate::engine::EngineError;
use crate::types::{CommitId, HstackHome, PullRequest, RunId};

/// Squash-merges the pull request of a run once its checks are green. One that someone has merged
/// by hand counts too.
///
/// # Errors
///
/// If the run is not PR_OPENED at `commit`, if neither a verifier nor the owner accepted the
/// commit, if a check is not green, and if the pull request has another commit by now or is closed.
/// In the last two cases the run changes its state first.
pub fn merge_verified_run(
    home: &HstackHome,
    run_id: &RunId,
    commit: &CommitId,
) -> Result<PullRequest, EngineError> {
    let _ = (home, run_id, commit);
    todo!()
}
