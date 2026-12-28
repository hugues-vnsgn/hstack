//! The title and the text of a pull request, and what of them would show a private path.
//!
//! From `build_pr_draft` and its neighbors in `factory/engine.py`. This is a module of its own
//! because `forge::ingest` asks [`private_spec_text`] too, before a run exists.

use crate::text::private_paths::PathHider;
use crate::types::{
    AllowedBaseFailure, CommitId, HoldoutPin, PrDraft, Reason, RunRecord, TypesError,
    UncheckedRule, VerifierFinding, VerifierResult, WorkItemSpec,
};

/// All that a pull request says about a run, but for Tier 3.
#[derive(Debug, Clone, Copy)]
pub struct DraftInput<'a> {
    pub spec: &'a WorkItemSpec,
    pub run: &'a RunRecord,
    /// The commit that passed.
    pub head: &'a CommitId,
    pub tier1_summary: &'a str,
    pub base_failures: &'a [AllowedBaseFailure],
    /// The hidden test sets that `head` passed.
    pub holdouts: &'a [HoldoutPin],
    pub hider: &'a PathHider,
}

impl DraftInput<'_> {
    /// The draft for a run whose verifier gave a PASS.
    ///
    /// # Errors
    ///
    /// If it breaks a rule of [`PrDraft`]. The parts of a run cannot do that.
    pub fn reviewed(&self, review: &VerifierResult) -> Result<PrDraft, TypesError> {
        let _ = (self, review);
        todo!()
    }

    /// The draft for a run that the owner accepted without a PASS. It says so, and it lists the
    /// rules that the last verifier could not check.
    ///
    /// # Errors
    ///
    /// As [`DraftInput::reviewed`].
    pub fn overridden(
        &self,
        reason: &Reason,
        unchecked: &[UncheckedRule],
    ) -> Result<PrDraft, TypesError> {
        let _ = (self, reason, unchecked);
        todo!()
    }
}

/// The title of the spec on one line, or its id. It is the first line of each commit too.
pub fn title(spec: &WorkItemSpec) -> String {
    let _ = spec;
    todo!()
}

/// A finding as an entry of a Markdown list, for a draft and for the brief of a fix round.
pub fn finding_line(finding: &VerifierFinding) -> String {
    let _ = finding;
    todo!()
}

/// A rule that the verifier could not check as an entry of a Markdown list.
pub fn unchecked_line(rule: &UncheckedRule) -> String {
    let _ = rule;
    todo!()
}

/// The same rule within a sentence.
pub fn unchecked_text(rule: &UncheckedRule) -> String {
    let _ = rule;
    todo!()
}

/// What of the title and the first paragraph of a spec would show a private path in the pull
/// request. The answer is a sentence without its start, which names the line and shows it hidden.
///
/// `body_starts_at` is the number of the line in the file where the body begins, or 1 for a text
/// that is in no file yet.
pub fn private_spec_text(
    spec: &WorkItemSpec,
    hider: &PathHider,
    body_starts_at: usize,
) -> Option<String> {
    let _ = (spec, hider, body_starts_at);
    todo!()
}
