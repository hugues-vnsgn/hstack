use std::path::Path;

use serde_json::json;

use crate::config::{load_work_item_spec, resolve_repo_config};
use crate::engine::holdout::pin_sets;
use crate::engine::locked::LockedRun;
use crate::engine::reconcile::{reconcile_open_pr, reconcile_pending_write};
use crate::engine::run::{
    OwnDrivers, Work, check_allowed_base_failures, fields, history, refuse_private_spec,
};
use crate::engine::{EngineError, Workers, refused};
use crate::git::{GitError, Mirror, WorkerClone};
use crate::store::Transition;
use crate::text::private_paths::PathHider;
use crate::types::{
    HstackHome, Playbook, Progress, RepoConfig, RunId, RunRecord, RunState, WorkItemSpec,
};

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
    let locked = LockedRun::open(home, run_id)?;
    locked.clear_earlier_process()?;
    if let Some(action) = locked.run.pending_action {
        return reconcile_pending_write(&locked, action);
    }
    match locked.run.state {
        RunState::Intake
        | RunState::BaselineChecking
        | RunState::Executing
        | RunState::DiffGate
        | RunState::Tier1Checking
        | RunState::Tier3Reviewing
        | RunState::BlockedBuilderQuota
        | RunState::BlockedVerifierUnavailable => go_on(&locked, workers),
        RunState::PrOpened => reconcile_open_pr(&locked),
        RunState::Verified | RunState::Merged => Ok(locked.run),
        state @ (RunState::BlockedBaseline
        | RunState::BlockedDiffGate
        | RunState::BlockedCircuitBreaker
        | RunState::BlockedPrDrifted
        | RunState::FailedWorker
        | RunState::Aborted) => refused(format!("run {run_id} is in non-resumable state {state}")),
    }
}

/// Takes up the steps of a run where an earlier hStack left them.
fn go_on(locked: &LockedRun, workers: Workers<'_>) -> Result<RunRecord, EngineError> {
    let (ledger, run) = (&locked.ledger, &locked.run);
    let (home, run_id) = (ledger.home(), &run.run_id);
    let repo = resolve_repo_config(&run.repo_id, home)?;
    refuse_other_vendors(run, &repo)?;
    let spec = reload_pinned_spec(run)?;
    let hider = PathHider::new(home);
    let advice = format!(
        ". This run keeps the old spec, so run `hstack close {run_id}` and start a new run"
    );
    refuse_private_spec(&spec, &hider, &advice)?;
    check_allowed_base_failures(&spec, &repo)?;
    let events = ledger.events(run_id)?;
    let base_failures = match run.state {
        // The check of the base is still to come.
        RunState::Intake | RunState::BaselineChecking => Vec::new(),
        _ => history::baseline_failures(&events, run, &spec)?,
    };
    let holdouts = match run.state {
        RunState::Intake => pin_sets(home, &spec)?,
        _ => history::holdout_pins(&events, run, &spec)?,
    };
    let own = OwnDrivers::new(&repo)?;
    let (builder, verifier) = own.or(workers, &repo)?;
    let mirror = Mirror::ensure(home, &repo)?;

    // A killed step can have left edits in the clone, and a commit that the ledger does not know.
    let start_clean = || -> Result<(), GitError> {
        let clone = WorkerClone {
            mirror: &mirror,
            path: Path::new(&run.clone_path),
            branch: &run.branch_name,
        };
        clone.reset(run.clean_sha())?;
        mirror.set_branch(&run.branch_name, run.head_sha.as_ref())
    };
    let unblock = |to| {
        let step = Transition {
            from: Some(run.state),
            detail: fields(json!({"resumed": true})),
            ..Transition::to(to)
        };
        ledger.transition(run_id, step)
    };
    let record = match run.state {
        RunState::BlockedBuilderQuota => {
            start_clean()?;
            unblock(RunState::Executing)?
        }
        RunState::Executing => {
            start_clean()?;
            run.clone()
        }
        RunState::BlockedVerifierUnavailable => unblock(RunState::Tier3Reviewing)?,
        _ => run.clone(),
    };
    let deps = match record.state {
        RunState::Intake | RunState::BaselineChecking => None,
        _ => {
            let limit = repo.budgets.max_worker_timeout();
            mirror.deps_cache(&run.base_sha, &repo.setup, limit, &locked.scratch)?
        }
    };
    let checks_head = matches!(
        record.state,
        RunState::DiffGate | RunState::Tier1Checking | RunState::Tier3Reviewing
    );
    if checks_head && run.head_sha.is_some() {
        start_clean()?;
    }
    let feedback = match record.state {
        RunState::Executing if record.progress == Some(Progress::First(Playbook::Feature)) => {
            history::last_design_feedback(&events, &record)
        }
        RunState::Executing if record.is_in_fix_round() => {
            history::last_failure_feedback(&events, &record)
        }
        _ => None,
    };
    let tier1_summary = match &record.head_sha {
        Some(head) if record.state == RunState::Tier3Reviewing => {
            history::last_tier1_summary(&events, head)
        }
        _ => String::new(),
    };
    let work = Work {
        ledger,
        spec: &spec,
        repo: &repo,
        mirror: &mirror,
        scratch: &locked.scratch,
        hider: &hider,
        builder,
        verifier,
        record,
        holdouts,
        deps,
        feedback,
        tier1_summary,
        base_failures,
        resuming: true,
        login_renewed: false,
    };
    work.run_to_end()
}

/// Refuses a repo config that would let another vendor judge the run than the one it began with.
fn refuse_other_vendors(run: &RunRecord, repo: &RepoConfig) -> Result<(), EngineError> {
    let (builder, verifier) = (
        repo.drivers.builder().vendor(),
        repo.drivers.verifier().vendor(),
    );
    if (builder, verifier) == (run.builder_vendor, run.verifier_vendor) {
        return Ok(());
    }
    let run_id = &run.run_id;
    refused(format!(
        "run {run_id} started with builder and verifier vendors {} and {}, but the repo config now \
         names {builder} and {verifier}; restore its [drivers], or run `hstack close {run_id}` and \
         start a new run",
        run.builder_vendor, run.verifier_vendor
    ))
}

/// Reads the spec again. It must be the one from the start of the run.
pub(super) fn reload_pinned_spec(run: &RunRecord) -> Result<WorkItemSpec, EngineError> {
    let (run_id, path) = (&run.run_id, &run.spec_path);
    let spec = load_work_item_spec(Path::new(path), Some(&run.base_branch))?;
    if spec.spec_sha256 != run.spec_sha256 {
        return refused(format!(
            "spec {path} changed since run {run_id} started (expected {}, got {})",
            run.spec_sha256, spec.spec_sha256
        ));
    }
    if (&spec.repo_id, &spec.work_item_id) != (&run.repo_id, &run.work_item_id) {
        return refused(format!(
            "spec {path} does not match run {run_id} ({} in {})",
            run.work_item_id, run.repo_id
        ));
    }
    Ok(spec)
}
