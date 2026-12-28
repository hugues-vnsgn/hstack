use serde_json::json;

use crate::draft::DraftInput;
use crate::engine::locked::LockedRun;
use crate::engine::resume::reload_pinned_spec;
use crate::engine::run::{fields, history};
use crate::engine::{EngineError, refused};
use crate::pystr::strip;
use crate::store::Transition;
use crate::text::private_paths::PathHider;
use crate::text::redact::redact_secrets;
use crate::types::{CommitId, EventKind, HstackHome, Reason, RunId, RunRecord, RunState};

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
    let locked = LockedRun::open(home, run_id)?;
    let (ledger, run) = (&locked.ledger, &locked.run);
    locked.refuse_pending_action()?;
    if run.state != RunState::BlockedVerifierUnavailable {
        let state = run.state;
        return refused(format!(
            "run {run_id} is {state}, not BLOCKED_VERIFIER_UNAVAILABLE; refusing to override \
             verifier"
        ));
    }
    locked.refuse_other_commit(commit)?;
    locked.clear_earlier_process()?;
    let spec = reload_pinned_spec(run)?;
    let events = ledger.events(run_id)?;
    let base_failures = history::baseline_failures(&events, run, &spec)?;
    let holdouts = history::holdout_pins(&events, run, &spec)?;
    if !history::sets_passed(&events, commit, &holdouts) {
        return refused(format!(
            "run {run_id} has no passing holdout result for every pinned set at {commit}; refusing \
             to override verifier"
        ));
    }
    let input = DraftInput {
        spec: &spec,
        run,
        head: commit,
        tier1_summary: &history::last_tier1_summary(&events, commit),
        base_failures: &base_failures,
        holdouts: &holdouts,
        hider: &PathHider::new(home),
    };
    let draft = input.overridden(reason, &history::last_unchecked(&events, commit))?;
    ledger.save_pr_draft(run_id, &draft)?;
    let reason = redact_secrets(strip(reason.as_str()));
    let said = fields(json!({"reason": reason}));
    ledger.record_event(run_id, EventKind::Override, Some(commit), said)?;
    let step = Transition {
        from: Some(run.state),
        override_sha: Some(commit.clone()),
        detail: fields(json!({"override_sha": commit, "reason": reason})),
        ..Transition::to(RunState::Verified)
    };
    Ok(ledger.transition(run_id, step)?)
}
