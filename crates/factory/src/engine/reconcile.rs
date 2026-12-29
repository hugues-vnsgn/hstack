//! How `hstack resume` goes on if the run may have changed something on GitHub.
//!
//! The ledger knows that a write began and not how it ended. So each path here asks GitHub first,
//! and writes only what is not there. A merge is never tried again, because it needs the word of
//! the owner.

use serde_json::json;

use crate::config::resolve_repo_config;
use crate::engine::github::{
    PendingWrite, PrNews, Publication, end_with_pr, link, merged, recorded_pr,
};
use crate::engine::locked::LockedRun;
use crate::engine::{EngineError, refused};
use crate::forge::{Forge, parse_github_repo, verify_publish_preconditions};
use crate::git::{Git, GitError, Mirror};
use crate::store::Ledger;
use crate::text::private_paths::PathHider;
use crate::text::redact::{MASK, redact_secrets};
use crate::types::{CommitId, PendingAction, PrInfo, RepoConfig, RunRecord, RunState};

/// Finds out how a write ended, and finishes the publication if there is one to finish.
pub(super) fn reconcile_pending_write(
    locked: &LockedRun,
    action: PendingAction,
) -> Result<RunRecord, EngineError> {
    let (ledger, run) = (&locked.ledger, &locked.run);
    let head = head_of(run)?;
    let repo = resolve_repo_config(&run.repo_id, ledger.home())?;
    let mirror = Mirror::at(ledger.home(), &repo);
    let origin = match action {
        // The run was checked against the repository that the mirror comes from.
        PendingAction::Push | PendingAction::PrCreate => mirror.origin_url(),
        PendingAction::PrMerge => origin_now(&repo),
    };
    let forge = login(locked, &repo, origin)?;
    let pending = PendingWrite::left_open(ledger, run, head, action);
    let publication = Publication {
        ledger,
        run,
        head,
        mirror: &mirror,
        forge: &forge,
        hider: &PathHider::new(ledger.home()),
    };
    match (action, run.state, recorded_pr(run)) {
        (PendingAction::Push, RunState::Verified, _) => after_a_push(&publication, &repo, pending),
        (PendingAction::PrCreate, RunState::Verified, _) => {
            after_a_pr_create(&publication, pending)
        }
        (PendingAction::PrMerge, RunState::PrOpened, Some((number, url))) => {
            after_a_merge(pending, &forge.inspect_pr(number, url)?, run, head)
        }
        (_, state, _) => refused(format!(
            "run {} has pending_action='{action}' in invalid state {state}",
            run.run_id
        )),
    }
}

/// Follows the pull request of a run that waits for its merge.
pub(super) fn reconcile_open_pr(locked: &LockedRun) -> Result<RunRecord, EngineError> {
    let (ledger, run) = (&locked.ledger, &locked.run);
    let head = head_of(run)?;
    let Some((number, url)) = recorded_pr(run) else {
        let missing = run.pr_number.map_or("pr_number", |_| "pr_url");
        return refused(format!("run {} is PR_OPENED with no {missing}", run.run_id));
    };
    let repo = resolve_repo_config(&run.repo_id, ledger.home())?;
    let forge = login(locked, &repo, origin_now(&repo))?;
    follow_pr(ledger, run, &forge.inspect_pr(number, url)?, head)
}

fn after_a_push(
    publication: &Publication<'_>,
    repo: &RepoConfig,
    push: PendingWrite<'_>,
) -> Result<RunRecord, EngineError> {
    let Publication {
        ledger,
        run,
        head,
        mirror,
        forge,
        hider,
    } = *publication;
    let there = remote_commit(publication)?;
    if there.as_ref().is_some_and(|there| there != head) {
        return refuse_other_branch(publication, push, there, "remote branch diverged");
    }
    let mut arrived = publication.branch();
    if there.is_some() {
        if let Some(info) = forge.find_pr_for_branch(&run.branch_name)? {
            return adopt_pr(publication, push, &info);
        }
        arrived["reconciled"] = json!(true);
    }
    // The write stays pending if there is no draft to go on with.
    let draft = ledger.load_pr_draft(&run.run_id)?;
    if there.is_none() {
        push.attempt(|| {
            verify_publish_preconditions(run, repo, mirror, head, &draft, hider)?;
            publication.push()
        })?;
    }
    push.done(arrived)?;
    let create = publication.begin(PendingAction::PrCreate, publication.branch())?;
    publication.open_pr(&draft, create)?;
    Ok(ledger.run(&run.run_id)?)
}

fn after_a_pr_create(
    publication: &Publication<'_>,
    create: PendingWrite<'_>,
) -> Result<RunRecord, EngineError> {
    let Publication {
        ledger, run, head, ..
    } = *publication;
    if let Some(info) = publication.forge.find_pr_for_branch(&run.branch_name)? {
        return adopt_pr(publication, create, &info);
    }
    let there = remote_commit(publication)?;
    if there.as_ref() != Some(head) {
        let why = "remote branch missing or diverged before PR creation";
        return refuse_other_branch(publication, create, there, why);
    }
    let draft = ledger.load_pr_draft(&run.run_id)?;
    publication.open_pr(&draft, create)?;
    Ok(ledger.run(&run.run_id)?)
}

fn after_a_merge(
    merge: PendingWrite<'_>,
    info: &PrInfo,
    run: &RunRecord,
    head: &CommitId,
) -> Result<RunRecord, EngineError> {
    match PrNews::of(info, run, head) {
        PrNews::Merged => merge.done_with_pr(
            RunState::Merged,
            link(info.number, &info.url),
            reconciled(info),
        ),
        PrNews::Ended(end) => merge.overtaken(&end),
        // It is open, so the merge did not happen and is pending no more.
        PrNews::Held(why) => {
            merge.failed(json!({"error": why}))?;
            refused(why)
        }
        PrNews::Open => merge.failed(json!({
            "pr_number": info.number,
            "pr_state": info.state,
            "reason": "PR is still open after interrupted merge",
        })),
    }
}

/// Takes the pull request that GitHub has for the branch as the one of the run.
fn adopt_pr(
    publication: &Publication<'_>,
    pending: PendingWrite<'_>,
    info: &PrInfo,
) -> Result<RunRecord, EngineError> {
    let pr = link(info.number, &info.url);
    let opened = pending.done_with_pr(RunState::PrOpened, pr, reconciled(info))?;
    follow_pr(publication.ledger, &opened, info, publication.head)
}

fn follow_pr(
    ledger: &Ledger,
    run: &RunRecord,
    info: &PrInfo,
    head: &CommitId,
) -> Result<RunRecord, EngineError> {
    match PrNews::of(info, run, head) {
        PrNews::Open => Ok(run.clone()),
        PrNews::Held(why) => refused(why),
        PrNews::Merged => merged(ledger, run, info, reconciled(info)),
        PrNews::Ended(end) => end_with_pr(ledger, run, &end),
    }
}

/// What an event says about a pull request that hStack found on GitHub.
fn reconciled(info: &PrInfo) -> serde_json::Value {
    json!({"pr_number": info.number, "pr_url": info.url, "reconciled": true})
}

/// Gives the write up, because the branch on GitHub is not the commit of the run.
fn refuse_other_branch(
    publication: &Publication<'_>,
    pending: PendingWrite<'_>,
    there: Option<CommitId>,
    why: &str,
) -> Result<RunRecord, EngineError> {
    let (branch, head) = (&publication.run.branch_name, publication.head);
    pending.failed(json!({"remote_sha": there, "expected_sha": head, "error": why}))?;
    let there = there.map_or("None".to_owned(), |there| there.to_string());
    refused(format!(
        "remote refs/heads/{branch} is {there}, expected {head}"
    ))
}

/// The commit that the branch of the run has on GitHub now, or `None` if it is not there.
fn remote_commit(publication: &Publication<'_>) -> Result<Option<CommitId>, EngineError> {
    let (branch, remote) = (&publication.run.branch_name, publication.forge.remote());
    let found = publication.mirror.remote_branch(branch, remote);
    found.map_err(|error| {
        unless_stopped(error, |said| {
            let said = redact_secrets(&said.replace(remote.token.expose(), MASK));
            format!("ls-remote of {branch} failed: {said}")
        })
    })
}

/// The address that `origin` of the owner's checkout has now.
fn origin_now(repo: &RepoConfig) -> Result<String, GitError> {
    Git::new(&repo.toolchain_path).origin_url(&repo.repo_path)
}

/// Logs in to the repository at the address `origin`.
fn login<'a>(
    locked: &'a LockedRun,
    repo: &'a RepoConfig,
    origin: Result<String, GitError>,
) -> Result<Forge<'a>, EngineError> {
    let origin = origin.map_err(|error| {
        let run_id = &locked.run.run_id;
        unless_stopped(error, |said| {
            format!("cannot read origin for run {run_id}: {said}")
        })
    })?;
    let on_github = parse_github_repo(&origin)?;
    Ok(Forge::login(repo, on_github, &locked.scratch)?)
}

fn unless_stopped(error: GitError, text: impl FnOnce(&str) -> String) -> EngineError {
    match error {
        GitError::Stopped(stopped) => stopped.into(),
        other => EngineError::Refused(text(&other.to_string())),
    }
}

fn head_of(run: &RunRecord) -> Result<&CommitId, EngineError> {
    match &run.head_sha {
        Some(head) => Ok(head),
        None => refused(format!(
            "run {} has no head_sha in {}",
            run.run_id, run.state
        )),
    }
}
