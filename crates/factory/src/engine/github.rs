//! What a run writes to GitHub, and what it finds there.
//!
//! The ledger knows of each write before it begins, and of its end once that is known. So after a
//! kill `hstack resume` knows what to ask GitHub about, and no write happens twice.

use serde_json::{Value, json};

use crate::engine::EngineError;
use crate::engine::run::fields;
use crate::forge::{Forge, ForgeError};
use crate::git::Mirror;
use crate::pystr::repr;
use crate::store::{Ledger, NextState, PrLink, SafeOutputEnd, SafeOutputOutcome, Transition};
use crate::text::private_paths::PathHider;
use crate::text::redact::redact_secrets;
use crate::types::{
    CommitId, EventKind, PendingAction, PrDraft, PrInfo, PrState, PullRequest, RunRecord, RunState,
};

/// A run whose commit goes to GitHub, and all that this takes.
#[derive(Clone, Copy)]
pub(super) struct Publication<'a> {
    pub(super) ledger: &'a Ledger,
    pub(super) run: &'a RunRecord,
    pub(super) head: &'a CommitId,
    pub(super) mirror: &'a Mirror,
    pub(super) forge: &'a Forge<'a>,
    pub(super) hider: &'a PathHider,
}

impl<'a> Publication<'a> {
    /// Notes in the ledger that a write begins now.
    pub(super) fn begin(
        &self,
        action: PendingAction,
        detail: Value,
    ) -> Result<PendingWrite<'a>, EngineError> {
        let (ledger, run, head) = (self.ledger, self.run, self.head);
        PendingWrite::begin(ledger, run, head, action, detail)
    }

    /// What an event about the branch says.
    pub(super) fn branch(&self) -> Value {
        json!({"branch": self.run.branch_name})
    }

    /// Pushes the commit to the branch of the run.
    pub(super) fn push(&self) -> Result<(), ForgeError> {
        let (run, mirror) = (self.run, self.mirror);
        self.forge.push_verified_branch(run, mirror, self.head)
    }

    /// Opens the pull request of a branch that is on GitHub. The run is PR_OPENED then.
    pub(super) fn open_pr(
        &self,
        draft: &PrDraft,
        create: PendingWrite<'_>,
    ) -> Result<PullRequest, EngineError> {
        let (run, head, hider) = (self.run, self.head, self.hider);
        let pr = create.attempt(|| self.forge.open_verified_pr(run, head, draft, hider))?;
        create.done_with_pr(RunState::PrOpened, link(pr.number, &pr.url), of_branch(&pr))?;
        Ok(pr)
    }
}

/// A write to GitHub that the ledger knows of, and not how it ended.
///
/// If one is dropped, it stays pending, and only `hstack resume` goes on with the run.
pub(super) struct PendingWrite<'a> {
    ledger: &'a Ledger,
    run: &'a RunRecord,
    head: &'a CommitId,
    action: PendingAction,
}

impl<'a> PendingWrite<'a> {
    pub(super) fn begin(
        ledger: &'a Ledger,
        run: &'a RunRecord,
        head: &'a CommitId,
        action: PendingAction,
        detail: Value,
    ) -> Result<Self, EngineError> {
        ledger.set_pending_action(&run.run_id, action, head, fields(detail))?;
        Ok(Self::left_open(ledger, run, head, action))
    }

    /// One that an earlier hStack began. The ledger still has it.
    pub(super) fn left_open(
        ledger: &'a Ledger,
        run: &'a RunRecord,
        head: &'a CommitId,
        action: PendingAction,
    ) -> Self {
        Self {
            ledger,
            run,
            head,
            action,
        }
    }

    /// Does the write. The caller notes how it ended if it worked.
    ///
    /// If it failed, it is pending no more once GitHub has refused it or was not asked. If nobody
    /// knows what GitHub did, it stays pending, and so it does if hStack must end or if the system
    /// refused a file.
    pub(super) fn attempt<T>(
        &self,
        write: impl FnOnce() -> Result<T, ForgeError>,
    ) -> Result<T, EngineError> {
        let error = match write() {
            Ok(done) => return Ok(done),
            Err(error) => error,
        };
        match error {
            ForgeError::Unknown(_) => {
                record_failure(
                    self.ledger,
                    self.run,
                    self.head,
                    self.action.as_str(),
                    &error,
                )?;
            }
            ForgeError::Refused(_) | ForgeError::Drifted { .. } => {
                let detail = failure(self.action.as_str(), &error);
                self.end(SafeOutputOutcome::Failed, detail, None, None)?;
            }
            ForgeError::Stopped(_) | ForgeError::Scratch(_) | ForgeError::File(_) => {}
        }
        Err(error.into())
    }

    /// Notes that GitHub has it.
    pub(super) fn done(self, detail: Value) -> Result<RunRecord, EngineError> {
        self.end(SafeOutputOutcome::Done, detail, None, None)
    }

    /// Notes that GitHub has it, and moves the run on with its pull request.
    pub(super) fn done_with_pr(
        self,
        to: RunState,
        pr: PrLink,
        detail: Value,
    ) -> Result<RunRecord, EngineError> {
        let next = NextState {
            to,
            block_reason: None,
        };
        self.end(SafeOutputOutcome::Done, detail, Some(pr), Some(next))
    }

    /// Notes that GitHub does not have it. The owner can begin again.
    pub(super) fn failed(self, detail: Value) -> Result<RunRecord, EngineError> {
        self.end(SafeOutputOutcome::Failed, detail, None, None)
    }

    /// Notes that GitHub does not have it and that the run cannot be merged any more.
    pub(super) fn overtaken(self, end: &PrEnd) -> Result<RunRecord, EngineError> {
        let next = NextState {
            to: end.to,
            block_reason: Some(end.why.to_string()),
        };
        self.end(
            SafeOutputOutcome::Failed,
            end.detail.clone(),
            None,
            Some(next),
        )
    }

    fn end(
        &self,
        outcome: SafeOutputOutcome,
        detail: Value,
        pr: Option<PrLink>,
        then: Option<NextState>,
    ) -> Result<RunRecord, EngineError> {
        let end = SafeOutputEnd {
            outcome,
            head_sha: Some(self.head.clone()),
            detail: fields(detail),
            pr,
            then,
        };
        Ok(self.ledger.clear_pending_action(&self.run.run_id, end)?)
    }
}

/// Notes a step on GitHub that failed. What is pending stays so.
pub(super) fn record_failure(
    ledger: &Ledger,
    run: &RunRecord,
    head: &CommitId,
    action: &str,
    error: &ForgeError,
) -> Result<(), EngineError> {
    let (kind, detail) = (EventKind::SafeOutputFailed, fields(failure(action, error)));
    Ok(ledger.record_event(&run.run_id, kind, Some(head), detail)?)
}

fn failure(action: &str, error: &ForgeError) -> Value {
    json!({"action": action, "error": redact_secrets(&error.to_string())})
}

pub(super) fn link(number: u64, url: &str) -> PrLink {
    let url = url.to_owned();
    PrLink { number, url }
}

/// What an event says about a pull request that hStack opened or merged itself.
pub(super) fn of_branch(pr: &PullRequest) -> Value {
    json!({"pr_number": pr.number, "pr_url": pr.url, "branch_name": pr.branch_name})
}

/// The number and the address of the pull request that the ledger has for a run.
pub(super) fn recorded_pr(run: &RunRecord) -> Option<(u64, &str)> {
    run.pr_number.zip(run.pr_url.as_deref())
}

/// What became of the pull request of a run. Whoever read it from GitHub asks [`PrNews::of`].
pub(super) enum PrNews {
    /// It is open and has the commit and the base branch of the run.
    Open,
    /// It is open and nobody checked what a merge would do. The run waits, because the owner can
    /// put that right on GitHub. The text is the whole message.
    Held(String),
    /// It was merged as the run was checked.
    Merged,
    Ended(PrEnd),
}

/// A pull request that hStack will not merge any more.
pub(super) struct PrEnd {
    to: RunState,
    /// Its text is the block reason too.
    pub(super) why: ForgeError,
    detail: Value,
}

impl PrNews {
    pub(super) fn of(info: &PrInfo, run: &RunRecord, head: &CommitId) -> Self {
        let (number, state, run_id) = (info.number, info.state, &run.run_id);
        // This comes first, because nobody checked what was merged with another commit.
        if info.head_ref_oid != *head {
            let (expected, actual) = (head.clone(), info.head_ref_oid.clone());
            return Self::Ended(PrEnd {
                to: RunState::BlockedPrDrifted,
                detail: json!({"expected_sha": expected, "actual_sha": actual, "pr_state": state}),
                why: ForgeError::Drifted { expected, actual },
            });
        }
        let is_same_base = info.base_ref_name == run.base_branch;
        let expected = repr(&run.base_branch);
        let actual = repr(&redact_secrets(&info.base_ref_name));
        match state {
            PrState::Open if info.is_from_fork => Self::Held(format!(
                "PR #{number} comes from a fork, so run {run_id} did not open it. hStack will not \
                 merge it. Close it on GitHub, run `hstack resume {run_id}` to end this run, and \
                 start a new one"
            )),
            PrState::Open if !is_same_base => Self::Held(format!(
                "PR #{number} would be merged into {actual}, but run {run_id} was checked against \
                 {expected}. On GitHub, set its base branch back to {expected}, or close it and \
                 run `hstack resume {run_id}`"
            )),
            PrState::Open => Self::Open,
            PrState::Merged if !is_same_base => Self::Ended(PrEnd {
                to: RunState::BlockedPrDrifted,
                detail: json!({
                    "expected_base": run.base_branch,
                    "actual_base": info.base_ref_name,
                    "pr_state": state,
                }),
                why: ForgeError::Refused(format!(
                    "PR #{number} was merged into {actual}, but run {run_id} was checked against \
                     {expected}, so nobody checked this change against {actual}"
                )),
            }),
            PrState::Merged => Self::Merged,
            PrState::Closed => Self::Ended(PrEnd {
                to: RunState::Aborted,
                detail: json!({"pr_number": number, "pr_state": state}),
                why: ForgeError::Refused(format!("PR #{number} was closed without merging")),
            }),
        }
    }
}

/// Ends a run that is PR_OPENED because of what became of its pull request.
pub(super) fn end_with_pr(
    ledger: &Ledger,
    run: &RunRecord,
    end: &PrEnd,
) -> Result<RunRecord, EngineError> {
    let step = Transition {
        from: Some(RunState::PrOpened),
        block_reason: Some(end.why.to_string()),
        detail: fields(end.detail.clone()),
        ..Transition::to(end.to)
    };
    Ok(ledger.transition(&run.run_id, step)?)
}

/// Moves a run that is PR_OPENED to MERGED.
pub(super) fn merged(
    ledger: &Ledger,
    run: &RunRecord,
    info: &PrInfo,
    detail: Value,
) -> Result<RunRecord, EngineError> {
    let step = Transition {
        from: Some(RunState::PrOpened),
        pr: Some(link(info.number, &info.url)),
        detail: fields(detail),
        ..Transition::to(RunState::Merged)
    };
    Ok(ledger.transition(&run.run_id, step)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The forge masks what it reports too. This is the last place before the ledger.
    #[test]
    fn a_failure_on_record_shows_no_secret() {
        let error = ForgeError::Refused("HTTP 401 for ghp_Heron0123456789abcdef".to_owned());
        let expected = json!({"action": "push", "error": "HTTP 401 for [REDACTED]"});
        assert_eq!(failure("push", &error), expected);
    }
}
