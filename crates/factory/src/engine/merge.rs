use std::time::Duration;

use serde_json::json;

use crate::config::resolve_repo_config;
use crate::engine::github::{
    PendingWrite, PrNews, end_with_pr, link, merged, of_branch, record_failure, recorded_pr,
};
use crate::engine::locked::LockedRun;
use crate::engine::run::fields;
use crate::engine::{EngineError, refused};
use crate::forge::{Forge, ForgeError, verify_merge_preconditions};
use crate::os::stop;
use crate::types::{
    CommitId, EventKind, HstackHome, PendingAction, PrInfo, PrState, PullRequest, RunId, RunState,
};

/// How often hStack looks whether GitHub has merged what it accepted.
const LOOKS: usize = 5;

/// The time between two looks.
const PAUSE: Duration = Duration::from_secs(1);

/// Squash-merges the pull request of a run once its checks are green. One that someone has merged
/// by hand counts too.
///
/// # Errors
///
/// If the run is not PR_OPENED at `commit`, if neither a verifier nor the owner accepted the
/// commit, if a check is not green, if the pull request goes into another branch or comes from a
/// fork, and if GitHub accepts the merge without doing it soon. If the pull request has another
/// commit by now, was merged into another branch or is closed, the run changes its state first.
pub fn merge_verified_run(
    home: &HstackHome,
    run_id: &RunId,
    commit: &CommitId,
) -> Result<PullRequest, EngineError> {
    merge_with(home, run_id, commit, PAUSE)
}

/// As [`merge_verified_run`], with `pause` between two looks at the merged pull request.
pub(super) fn merge_with(
    home: &HstackHome,
    run_id: &RunId,
    commit: &CommitId,
    pause: Duration,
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
    let Some((number, url)) = recorded_pr(run) else {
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
    let on_github = verify_merge_preconditions(run, &repo, commit)?;
    let forge = Forge::login(&repo, on_github, &locked.scratch)?;
    // Nothing has begun on GitHub yet, so the owner can try again.
    let refuse = |action: &str, error: ForgeError| -> Result<PullRequest, EngineError> {
        if matches!(error, ForgeError::Refused(_)) {
            record_failure(ledger, run, commit, action, &error)?;
        }
        Err(error.into())
    };
    let info = match forge.inspect_pr(number, url) {
        Ok(info) => info,
        Err(error) => return refuse("pr_view", error),
    };
    let pr = PullRequest {
        number: info.number,
        url: info.url.clone(),
        head_sha: commit.clone(),
        branch_name: run.branch_name.clone(),
    };
    let number_and_url = json!({"pr_number": info.number, "pr_url": info.url});
    match PrNews::of(&info, run, commit) {
        PrNews::Open => {}
        PrNews::Held(why) => return refuse("pr_view", ForgeError::Refused(why)),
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
        return refuse("pr_checks", error);
    }
    let merge = PendingWrite::begin(ledger, run, commit, PendingAction::PrMerge, number_and_url)?;
    let info = merge.attempt(|| {
        forge.execute_pr_merge(&pr)?;
        look_after_merge(&forge, run_id, (number, url), pause)
    })?;
    match PrNews::of(&info, run, commit) {
        PrNews::Merged => {
            let pr = PullRequest {
                url: info.url,
                ..pr
            };
            merge.done_with_pr(RunState::Merged, link(pr.number, &pr.url), of_branch(&pr))?;
            Ok(pr)
        }
        PrNews::Open => {
            merge.failed(json!({
                "pr_number": number,
                "pr_state": info.state,
                "reason": "GitHub accepted the merge and has not merged the PR yet",
            }))?;
            refused(format!(
                "GitHub accepted the merge of PR #{number} and has not merged it yet. A merge queue \
                 or required checks can hold it back. Run `hstack resume {run_id}` later to record \
                 how it ended"
            ))
        }
        PrNews::Held(why) => {
            merge.failed(json!({"error": why}))?;
            refused(why)
        }
        PrNews::Ended(end) => {
            merge.overtaken(&end)?;
            Err(end.why.into())
        }
    }
}

/// Reads a pull request that GitHub accepted for a merge, until it is no longer open.
///
/// # Errors
///
/// [`ForgeError::Unknown`] if a read fails, because GitHub may have merged it.
fn look_after_merge(
    forge: &Forge<'_>,
    run_id: &RunId,
    (number, url): (u64, &str),
    pause: Duration,
) -> Result<PrInfo, ForgeError> {
    let look = || {
        forge.inspect_pr(number, url).map_err(|error| match error {
            ForgeError::Refused(why) => ForgeError::Unknown(format!(
                "GitHub accepted the merge of PR #{number}, but hStack cannot see how it ended: \
                 {why}. Run `hstack resume {run_id}`"
            )),
            other => other,
        })
    };
    let mut info = look()?;
    for _ in 1..LOOKS {
        if info.state != PrState::Open {
            break;
        }
        stop::sleep(pause)?;
        info = look()?;
    }
    Ok(info)
}
