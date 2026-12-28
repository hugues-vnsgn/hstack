use crate::config::resolve_repo_config;
use crate::engine::EngineError;
use crate::engine::github::Publication;
use crate::engine::locked::LockedRun;
use crate::forge::{Forge, check_publishable, verify_publish_preconditions};
use crate::git::Mirror;
use crate::text::private_paths::PathHider;
use crate::types::{CommitId, HstackHome, PendingAction, PullRequest, RunId};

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
    let locked = LockedRun::open(home, run_id)?;
    let (ledger, run) = (&locked.ledger, &locked.run);
    locked.refuse_pending_action()?;
    check_publishable(run, commit)?;
    locked.clear_earlier_process()?;
    let repo = resolve_repo_config(&run.repo_id, home)?;
    let draft = ledger.load_pr_draft(run_id)?;
    let (mirror, hider) = (Mirror::at(home, &repo), PathHider::new(home));
    let on_github = verify_publish_preconditions(run, &repo, &mirror, commit, &draft, &hider)?;
    let publication = Publication {
        ledger,
        run,
        head: commit,
        mirror: &mirror,
        forge: &Forge::login(&repo, on_github, &locked.scratch)?,
        hider: &hider,
    };
    let push = publication.begin(PendingAction::Push, publication.branch())?;
    push.attempt(|| publication.push())?;
    push.done(publication.branch())?;
    let create = publication.begin(PendingAction::PrCreate, publication.branch())?;
    publication.open_pr(&draft, create)
}
