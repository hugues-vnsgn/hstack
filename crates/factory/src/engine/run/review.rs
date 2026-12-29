use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::draft::{DraftInput, unchecked_text};
use crate::drivers::VerifierRequest;
use crate::engine::EngineError;
use crate::engine::briefs::{VerifierBrief, review_feedback};
use crate::engine::run::build::Renewal;
use crate::engine::run::{Work, fields, history};
use crate::os::fs::{FolderState, FsError};
use crate::store::Transition;
use crate::text::redact::redact_secrets;
use crate::types::{
    AttemptRecord, AttemptRole, CommitId, Concern, DriverName, GateName, ReviewKind, RunRecord,
    RunState, Severity, UncheckedRule, Verdict, VerifierEnd, VerifierFinding, VerifierResult,
};

const REVIEW_FAILED: &str = "Tier 3 review is FAIL";

impl Work<'_> {
    /// Lets the verifier judge the head.
    pub(super) fn review(&mut self) -> Result<RunRecord, EngineError> {
        let head = self.head()?.clone();
        let attempts = self.ledger.attempts(&self.record.run_id)?;
        let judged = attempts.iter().rev().find_map(|attempt| {
            let is_of_head = attempt.head_sha.as_ref() == Some(&head);
            let verdict = attempt.verdict()?;
            (attempt.role == AttemptRole::Verifier && is_of_head).then_some((attempt, verdict))
        });
        if let Some((attempt, verdict)) = judged {
            return self.finish_existing_verdict(&head, attempt, verdict);
        }
        let result = self.ask_verifier(&head)?;
        let was_refused = result.end == VerifierEnd::LoginRefused;
        let note = match self.renew_login(was_refused)? {
            Renewal::Renewed => return Ok(self.record.clone()),
            Renewal::Counts(note) => note,
        };
        let reason = redact_secrets(&result.reason);
        match result.end.verdict() {
            Some(Verdict::Pass) => self.verify(&head, &result, json!({"verdict": Verdict::Pass})),
            Some(Verdict::Fail) => {
                let feedback = review_feedback(
                    self.record.review(),
                    &head,
                    &result.findings,
                    &result.unchecked,
                    &reason,
                );
                self.fix_round(feedback, REVIEW_FAILED, "")
            }
            None => {
                let reason = reason + &note;
                self.record_review(&head, &result, &reason)?;
                let status = result.end.status();
                let reason = format!("verifier {status}: {reason}");
                self.block(RunState::BlockedVerifierUnavailable, reason)
            }
        }
    }

    /// Starts a verifier on the head. Its verdict is in the ledger before the attempt ends.
    fn ask_verifier(&self, head: &CommitId) -> Result<VerifierResult, EngineError> {
        let (drivers, base) = (&self.repo.drivers, &self.record.base_sha);
        let diff = self.mirror.diff(base, head)?;
        let artifact_dir = self.artifact_dir(AttemptRole::Verifier)?;
        let config = drivers.verifier();
        let reads_checkout = config.driver() == DriverName::Claude;
        let read_only_dirs = drivers.read_only_dirs_for(config.driver());
        let brief = VerifierBrief {
            spec: self.spec,
            diff: &diff,
            tier1_summary: &self.tier1_summary,
            head,
            base_failures: &self.base_failures,
            review: self.record.review(),
            reads_checkout,
            read_only_dirs,
            rules: None,
            first_step: None,
        };
        let (role, brief) = (AttemptRole::Verifier, brief.text());
        self.attempt(role, Some(head), &artifact_dir, |on_beat, ending| {
            let folder = self.scratch.temp_folder("hstack-t3-")?;
            let checkout = folder.path().join("checkout");
            let cwd = if reads_checkout {
                self.mirror.checkout(head, &checkout, None)?;
                // The verifier gets the files of one commit and no history to look things up in.
                delete_git_data(&checkout)?;
                &checkout
            } else {
                folder.path()
            };
            let before = FolderState::of(cwd)?;
            let result = self.verifier.run_verifier(&VerifierRequest {
                brief: &brief,
                cwd,
                model: config.model(),
                effort: config.effort(),
                timeout: self.repo.budgets.max_worker_timeout(),
                artifact_dir: &artifact_dir,
                on_beat: Some(on_beat),
                read_only_dirs,
            })?;
            let changed = before.changed_in(&FolderState::of(cwd)?);
            drop(folder);
            let result = refuse_unsound(result, &changed);
            if result.end.verdict().is_some() {
                self.record_review(head, &result, &redact_secrets(&result.reason))?;
            }
            ending.reviewed(&result);
            Ok(result)
        })
    }

    /// Goes on from a verdict that is in the ledger, because hStack was killed right after it.
    fn finish_existing_verdict(
        &mut self,
        head: &CommitId,
        attempt: &AttemptRecord,
        verdict: Verdict,
    ) -> Result<RunRecord, EngineError> {
        let notes = history::last_review_notes(&self.events()?, head);
        let reason = notes
            .reason
            .unwrap_or_else(|| format!("recovered verdict {verdict}"));
        if verdict == Verdict::Fail {
            let kind = self.record.review();
            let (findings, unchecked) = (&notes.findings, &notes.unchecked);
            let feedback = review_feedback(kind, head, findings, unchecked, &reason);
            return self.fix_round(feedback, REVIEW_FAILED, "");
        }
        let outcome = attempt.outcome.as_ref();
        let recovered = VerifierResult {
            end: VerifierEnd::Judged(verdict),
            findings: notes.findings,
            reason,
            duration_s: outcome.and_then(|end| end.duration_s).unwrap_or(0.0),
            denials: Vec::new(),
            session_id: None,
            artifact_dir: attempt.artifact_dir.as_str().into(),
            cost_usd: None,
            unchecked: notes.unchecked,
        };
        let detail = json!({"verdict": verdict, "reconciled": true});
        self.verify(head, &recovered, detail)
    }

    /// Writes the pull request text and makes the run VERIFIED at the head.
    fn verify(
        &self,
        head: &CommitId,
        review: &VerifierResult,
        detail: Value,
    ) -> Result<RunRecord, EngineError> {
        let input = DraftInput {
            spec: self.spec,
            run: &self.record,
            head,
            tier1_summary: &self.tier1_summary,
            base_failures: &self.base_failures,
            holdouts: &self.holdouts,
            hider: self.hider,
        };
        let draft = input.reviewed(review)?;
        self.ledger.save_pr_draft(&self.record.run_id, &draft)?;
        self.advance(Transition {
            detail: fields(self.marked(detail)),
            ..Transition::to(RunState::Verified)
        })
    }

    fn record_review(
        &self,
        head: &CommitId,
        result: &VerifierResult,
        reason: &str,
    ) -> Result<(), EngineError> {
        let findings: Vec<VerifierFinding> = result
            .findings
            .iter()
            .map(|finding| VerifierFinding {
                severity: finding.severity,
                path: redact_secrets(&finding.path),
                message: redact_secrets(&finding.message),
                line: finding.line,
                rule: finding.rule.clone(),
            })
            .collect();
        let unchecked: Vec<UncheckedRule> = result
            .unchecked
            .iter()
            .map(|rule| UncheckedRule {
                rule: redact_secrets(&rule.rule),
                reason: redact_secrets(&rule.reason),
                concerns: rule.concerns,
            })
            .collect();
        let verdict = result.end.verdict();
        let detail = json!({
            "gate": GateName::Tier3,
            "passed": verdict == Some(Verdict::Pass),
            "status": result.end.status(),
            "verdict": verdict,
            "reason": reason,
            "denials": result.denials,
            "findings": findings,
            "unchecked": unchecked,
        });
        self.record_gate(Some(head), self.marked(detail))
    }

    /// Marks what comes from a review by the builder's own vendor, because its PASS is advice only.
    fn marked(&self, mut detail: Value) -> Value {
        let review = self.record.review();
        if review == ReviewKind::SameVendor {
            detail["review"] = json!(review);
        }
        detail
    }
}

/// Takes the verdict away if the verifier wrote to its folder, named in `changed`, and if its PASS
/// does not fit what it says beside it.
fn refuse_unsound(result: VerifierResult, changed: &[String]) -> VerifierResult {
    let failed = |reason: String, result| VerifierResult {
        end: VerifierEnd::Failed,
        reason,
        ..result
    };
    if !changed.is_empty() {
        let changed = changed.join(", ");
        let reason = format!("unexpected verifier write in clean review cwd: {changed}");
        return failed(reason, result);
    }
    if result.end.verdict() != Some(Verdict::Pass) {
        return result;
    }
    let mut severities = result.findings.iter().map(|finding| finding.severity);
    if severities.any(|severity| severity == Severity::Blocking) {
        let reason = "verifier returned PASS alongside a blocking finding";
        return failed(reason.to_owned(), result);
    }
    // Only the owner can accept such a rule unchecked.
    let sensitive: Vec<String> = result
        .unchecked
        .iter()
        .filter(|rule| rule.concerns != Concern::Other)
        .map(unchecked_text)
        .collect();
    if !sensitive.is_empty() {
        let rules = sensitive.join("; ");
        let reason = format!("verifier returned PASS but could not check: {rules}");
        return failed(reason, result);
    }
    result
}

fn delete_git_data(checkout: &Path) -> Result<(), FsError> {
    let git = checkout.join(".git");
    fs::remove_dir_all(&git).map_err(|source| FsError::new(git, source))
}
