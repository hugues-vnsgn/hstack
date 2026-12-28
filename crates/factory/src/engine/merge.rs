use serde_json::json;

use crate::config::resolve_repo_config;
use crate::engine::github::{
    PendingWrite, PrNews, end_with_pr, link, merged, of_branch, record_failure,
};
use crate::engine::locked::LockedRun;
use crate::engine::run::fields;
use crate::engine::{EngineError, refused};
use crate::forge::{Forge, ForgeError, verify_merge_preconditions};
use crate::git::Mirror;
use crate::types::{CommitId, EventKind, HstackHome, PendingAction, PullRequest, RunId, RunState};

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
    let locked = LockedRun::open(home, run_id)?;
    let (ledger, run) = (&locked.ledger, &locked.run);
    locked.refuse_pending_action()?;
    if run.state != RunState::PrOpened {
        let state = run.state;
        return refused(format!(
            "run {run_id} is {state}, not PR_OPENED; refusing to merge"
        ));
    }
    locked.refuse_other_commit(commit)?;
    let (Some(number), Some(_)) = (run.pr_number, &run.pr_url) else {
        return refused(format!("run {run_id} has no pull request recorded"));
    };
    let is_accepted =
        ledger.has_passing_verdict(run_id, commit)? || run.override_sha.as_ref() == Some(commit);
    if !is_accepted {
        return refused(format!(
            "run {run_id} has no passing Tier-3 verdict or human override for {commit}"
        ));
    }
    locked.clear_earlier_process()?;
    let repo = resolve_repo_config(&run.repo_id, home)?;
    let on_github = verify_merge_preconditions(run, &repo, &Mirror::at(home, &repo), commit)?;
    let forge = Forge::login(&repo, on_github, &locked.scratch)?;
    let info = forge.inspect_pr(number)?;
    let pr = PullRequest {
        number: info.number,
        url: info.url.clone(),
        head_sha: commit.clone(),
        branch_name: run.branch_name.clone(),
    };
    let number_and_url = json!({"pr_number": info.number, "pr_url": info.url});
    match PrNews::of(&info, commit) {
        PrNews::Open => {}
        PrNews::Merged => {
            let detail = json!({
                "action": PendingAction::PrMerge,
                "pr_number": info.number,
                "pr_url": info.url,
                "already_merged": true,
            });
            let kind = EventKind::SafeOutputDone;
            ledger.record_event(run_id, kind, Some(commit), fields(detail))?;
            merged(ledger, run, &info, number_and_url)?;
            return Ok(pr);
        }
        PrNews::Ended(end) => {
            end_with_pr(ledger, run, &end)?;
            return Err(end.why.into());
        }
    }
    if let Err(error) = forge.check_pr_checks(number) {
        if matches!(error, ForgeError::Refused(_)) {
            record_failure(ledger, run, commit, "pr_checks", &error)?;
        }
        return Err(error.into());
    }
    let merge = PendingWrite::begin(ledger, run, commit, PendingAction::PrMerge, number_and_url)?;
    let pr = merge.attempt(|| forge.execute_pr_merge(pr))?;
    merge.done_with_pr(RunState::Merged, link(pr.number, &pr.url), of_branch(&pr))?;
    Ok(pr)
}
