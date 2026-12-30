//! What the events of a run say, for a step that a later process takes.
//!
//! 0.3.1 and older versions wrote some of them. So a field that is missing or has another form
//! counts as not there.

use serde_json::{Value, json};

use crate::drivers::read_design;
use crate::engine::briefs::review_feedback;
use crate::engine::{EngineError, refused};
use crate::pystr::repr;
use crate::text::json::python_text;
use crate::text::markdown::fenced;
use crate::types::{
    AllowedBaseFailure, CommitId, Design, EventRecord, GateName, HoldoutPin, Progress, RunRecord,
    RunState, Slug, Step, UncheckedRule, Verdict, VerifierFinding, WorkItemSpec,
};

/// How Tier 1 ran on a head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::engine) struct HeadCheck {
    pub(in crate::engine) passed: bool,
    pub(in crate::engine) summary: String,
    /// Empty if the event does not say it.
    pub(in crate::engine) failed_commands: Vec<String>,
}

/// What hStack said about the commit of a first step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::engine) struct StepCheck {
    pub(in crate::engine) passed: bool,
    pub(in crate::engine) summary: String,
}

/// What a review said, without its verdict.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::engine) struct ReviewNotes {
    pub(in crate::engine) findings: Vec<VerifierFinding>,
    pub(in crate::engine) unchecked: Vec<UncheckedRule>,
    pub(in crate::engine) reason: Option<String>,
}

/// The results of one gate on one commit, the oldest first.
fn results<'a>(
    events: &'a [EventRecord],
    gate: GateName,
    sha: Option<&'a CommitId>,
) -> impl DoubleEndedIterator<Item = &'a EventRecord> {
    events
        .iter()
        .filter(move |event| event.gate() == Some(gate) && event.head_sha.as_ref() == sha)
}

/// The text of a field. Python counts an empty value of any kind as none.
fn text(event: &EventRecord, field: &str) -> Option<String> {
    let value = event.detail.get(field)?;
    let is_empty = match value {
        Value::Null | Value::Bool(false) => true,
        Value::Bool(true) => false,
        Value::Number(number) => number.as_f64() == Some(0.0),
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
    };
    (!is_empty).then(|| python_text(value))
}

/// The entries of a list of texts. A list with anything else in it gives none.
fn texts(event: &EventRecord, field: &str) -> Option<Vec<String>> {
    let items = event.detail.get(field)?.as_array()?;
    items
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// The hashes that the hidden test sets of the spec had when the run began.
///
/// # Errors
///
/// If the run did not write down exactly these sets.
pub(in crate::engine) fn holdout_pins(
    events: &[EventRecord],
    run: &RunRecord,
    spec: &WorkItemSpec,
) -> Result<Vec<HoldoutPin>, EngineError> {
    if spec.holdouts.is_empty() {
        return Ok(Vec::new());
    }
    let began = events
        .iter()
        .rev()
        .find(|event| event.to_state == Some(RunState::BaselineChecking));
    let pinned = began
        .and_then(|event| event.detail.get("holdouts")?.as_object())
        .filter(|pinned| pinned.len() == spec.holdouts.len());
    let pin = |name: &Slug| {
        let sha256 = python_text(pinned?.get(name.as_str())?);
        let name = name.clone();
        Some(HoldoutPin { name, sha256 })
    };
    match spec.holdouts.iter().map(pin).collect() {
        Some(pins) => Ok(pins),
        None => {
            let names: Vec<String> = spec
                .holdouts
                .iter()
                .map(|name| repr(name.as_str()))
                .collect();
            let end = if names.len() == 1 { "," } else { "" };
            refused(format!(
                "run {} has no pinned hash for holdout set(s) ({}{end})",
                run.run_id,
                names.join(", ")
            ))
        }
    }
}

/// The failures that the spec allows and that the last check of the base found.
///
/// # Errors
///
/// If the spec allows some and no such check passed.
pub(in crate::engine) fn baseline_failures(
    events: &[EventRecord],
    run: &RunRecord,
    spec: &WorkItemSpec,
) -> Result<Vec<AllowedBaseFailure>, EngineError> {
    if spec.allowed_failing_base_commands.is_empty() {
        return Ok(Vec::new());
    }
    let failure = |item: &Value| {
        Some(AllowedBaseFailure {
            command: item.get("command")?.as_str()?.to_owned(),
            output_tail: item.get("output_tail")?.as_str()?.to_owned(),
        })
    };
    let found = results(events, GateName::BaselineTier1, Some(&run.base_sha))
        .rev()
        .filter(|event| event.passed() == Some(true))
        .find_map(|event| {
            let failures = event.detail.get("allowed_failures")?.as_array()?;
            failures.iter().map(failure).collect()
        });
    match found {
        Some(failures) => Ok(failures),
        None => refused(format!(
            "run {} has no recorded passing baseline_tier1 event for {}",
            run.run_id, run.base_sha
        )),
    }
}

/// How the last check of a head ended.
pub(in crate::engine) fn last_head_check(
    events: &[EventRecord],
    head: &CommitId,
) -> Option<HeadCheck> {
    let last = results(events, GateName::HeadTier1, Some(head)).next_back()?;
    Some(HeadCheck {
        passed: last.passed() == Some(true),
        summary: text(last, "summary").unwrap_or_default(),
        failed_commands: texts(last, "failed_commands").unwrap_or_default(),
    })
}

/// What hStack said about this commit of a first step.
pub(in crate::engine) fn last_step_check(
    events: &[EventRecord],
    sha: &CommitId,
) -> Option<StepCheck> {
    let last = results(events, GateName::FirstStep, Some(sha)).next_back()?;
    Some(StepCheck {
        passed: last.passed() == Some(true),
        summary: text(last, "summary").unwrap_or_default(),
    })
}

/// The design from which the builder of a feature works.
///
/// # Errors
///
/// If the run has none on record.
pub(in crate::engine) fn accepted_design(
    events: &[EventRecord],
    run: &RunRecord,
) -> Result<Design, EngineError> {
    let mut designs = results(events, GateName::Design, Some(&run.base_sha)).rev();
    let accepted = designs.find(|event| event.passed() == Some(true));
    let design = accepted.and_then(|event| read_design(event.detail.get("design")?).ok());
    match design {
        Some(design) => Ok(design),
        None => {
            let run_id = &run.run_id;
            refused(format!(
                "run {run_id} has no readable design in its events; run `hstack close {run_id}` \
                 and start a new run"
            ))
        }
    }
}

/// Whether the last check of the base passed. `None` if there was none.
pub(in crate::engine) fn last_base_check(events: &[EventRecord], base: &CommitId) -> Option<bool> {
    let last = results(events, GateName::BaselineTier1, Some(base)).next_back()?;
    Some(last.passed() == Some(true))
}

/// Whether one check of the base that passed ran all `needed` commands. `configured` are all of
/// the repo.
pub(in crate::engine) fn base_already_passed(
    events: &[EventRecord],
    base: &CommitId,
    needed: &[String],
    configured: &[String],
) -> bool {
    results(events, GateName::BaselineTier1, Some(base))
        .filter(|event| event.passed() == Some(true))
        .any(|event| {
            let ran = match event.detail.get("commands") {
                // An older hStack wrote down no commands and always ran all of them.
                None | Some(Value::Null) => return true,
                Some(Value::Array(ran)) => ran,
                Some(_) => return false,
            };
            // Two commands can share one recorded form. Only the count shows that the later one ran.
            needed.iter().all(|command| {
                let ran = ran.iter().filter(|name| *name == command).count();
                ran >= configured.iter().filter(|name| *name == command).count()
            })
        })
}

/// What the last check of a head that passed said, for the verifier.
pub(in crate::engine) fn last_tier1_summary(events: &[EventRecord], head: &CommitId) -> String {
    let passed = results(events, GateName::HeadTier1, Some(head))
        .rev()
        .filter(|event| event.passed() == Some(true));
    let mut summaries = passed.filter_map(|event| event.detail.get("summary")?.as_str());
    summaries.next().unwrap_or_default().to_owned()
}

/// Why the run went into its last fix round.
///
/// # Errors
///
/// If it is in none.
pub(in crate::engine) fn fix_round_cause(
    events: &[EventRecord],
    run: &RunRecord,
) -> Result<String, EngineError> {
    let mut rounds = events
        .iter()
        .rev()
        .filter(|event| event.detail.contains_key("fix_round"));
    match rounds.next() {
        Some(round) => Ok(python_text(
            round.detail.get("failure").unwrap_or(&Value::Null),
        )),
        None => refused(format!("run {} has no recorded fix round", run.run_id)),
    }
}

/// Why the last design was not accepted. `None` before the first one.
pub(in crate::engine) fn last_design_feedback(
    events: &[EventRecord],
    run: &RunRecord,
) -> Option<String> {
    let last = results(events, GateName::Design, Some(&run.base_sha)).next_back()?;
    text(last, "summary")
}

/// What the next builder has to know about the ones before it in its step. `None` if none failed.
pub(in crate::engine) fn fix_round_feedback(
    events: &[EventRecord],
    run: &RunRecord,
) -> Option<String> {
    match last_refused_edits(events, run) {
        Some(summary) => Some(refused_edits_feedback(events, run, &summary)),
        None if run.is_in_fix_round() => last_failure_feedback(events, run),
        None => None,
    }
}

/// Why hStack committed nothing of the last builder that was done. `None` if it did.
///
/// Such a refusal is on record for the commit that the builder began with. It cannot be about that
/// commit itself, because no builder follows one that the Diff Gate refuses.
pub(in crate::engine) fn last_refused_edits(
    events: &[EventRecord],
    run: &RunRecord,
) -> Option<String> {
    let last = results(events, GateName::DiffGate, Some(run.clean_sha())).next_back()?;
    (last.passed() == Some(false)).then(|| text(last, "summary").unwrap_or_default())
}

/// If the commit that the builder began with has failed a check, that stays the work to do.
pub(in crate::engine) fn refused_edits_feedback(
    events: &[EventRecord],
    run: &RunRecord,
    summary: &str,
) -> String {
    let refused = format!(
        "hStack kept nothing of the last attempt, because of this path in the checkout:\n\n{}\n\n\
         The checkout is as it was before that attempt. Do the work again, and leave no such path.",
        fenced(summary, "text")
    );
    let of_commit = run
        .is_in_fix_round()
        .then(|| last_failure_feedback(events, run));
    match of_commit.flatten() {
        Some(of_commit) => format!("{of_commit}\n\n{refused}"),
        None => refused,
    }
}

/// Why the last check of a head failed, for the builder that goes on with the fix round.
pub(in crate::engine) fn last_failure_feedback(
    events: &[EventRecord],
    run: &RunRecord,
) -> Option<String> {
    let head = run.head_sha.as_ref()?;
    if let Some(Progress::First(_)) = run.progress {
        // It can be about a commit before the head, which hStack took back.
        let mut steps = events.iter().rev();
        let last = steps.find(|event| event.gate() == Some(GateName::FirstStep))?;
        let summary = text(last, "summary").unwrap_or_default();
        return Some(step_feedback(last.head_sha.as_ref()?, &summary, head));
    }
    let of_head = |event: &&EventRecord| event.head_sha.as_ref() == Some(head);
    events
        .iter()
        .rev()
        .filter(of_head)
        .find_map(|event| match (event.gate()?, event.passed()) {
            (GateName::HeadTier1, Some(false)) => Some(tier1_feedback(
                head,
                &text(event, "summary").unwrap_or_default(),
            )),
            (GateName::Holdout, Some(false)) => Some(holdout_feedback(head)),
            (GateName::Tier3, _) if is_fail(event) => {
                let ReviewNotes {
                    findings,
                    unchecked,
                    reason,
                } = review_notes(event);
                let reason = reason.unwrap_or_default();
                Some(review_feedback(
                    run.review(),
                    head,
                    &findings,
                    &unchecked,
                    &reason,
                ))
            }
            _ => None,
        })
}

fn is_fail(event: &EventRecord) -> bool {
    event.detail.get("verdict").and_then(Value::as_str) == Some(Verdict::Fail.as_str())
}

pub(in crate::engine) fn tier1_feedback(head: &CommitId, summary: &str) -> String {
    format!("Tier 1 failed on `{head}`.\n\n{}", fenced(summary, "text"))
}

/// `failed` is the commit that did not end the step, and the next builder goes on from `start`.
pub(in crate::engine) fn step_feedback(
    failed: &CommitId,
    summary: &str,
    start: &CommitId,
) -> String {
    let next = if failed == start {
        "The files that it added are in your checkout. You may change them."
    } else {
        "hStack took the whole commit back, so the checkout has the files of the base again. Add \
         the tests, and nothing else."
    };
    format!(
        "The step `{}` failed on `{failed}`.\n\n{}\n\n{next}",
        Step::Test,
        fenced(summary, "text")
    )
}

/// It names neither the set nor what it printed, because the builder must not learn how it is
/// tested.
pub(in crate::engine) fn holdout_feedback(head: &CommitId) -> String {
    format!(
        "A hidden behavioral test set failed on `{head}`. Its tests and output are not shown. Make \
         the change meet the spec."
    )
}

/// What happened since the last fix round began. Two rounds can begin with the same commit.
fn this_round(events: &[EventRecord]) -> &[EventRecord] {
    let start = events
        .iter()
        .rposition(|event| event.detail.contains_key("fix_round"));
    &events[start.unwrap_or(0)..]
}

/// The tools that an attempt of this round was refused, if that cost the round its one retry.
pub(in crate::engine) fn refused_tools(
    events: &[EventRecord],
    head: Option<&CommitId>,
) -> Vec<String> {
    let mut attempts = results(this_round(events), GateName::Builder, head);
    attempts
        .next()
        .and_then(|event| texts(event, "refused_tools"))
        .unwrap_or_default()
}

/// The commit with the edits that the last stopped builder of this round left, if any.
pub(in crate::engine) fn saved_edits(events: &[EventRecord], run: &RunRecord) -> Option<String> {
    // Only a save that was finished has a `commit`. It is null if there were no edits.
    let last = results(
        this_round(events),
        GateName::UnfinishedWork,
        Some(run.clean_sha()),
    )
    .rev()
    .find_map(|event| event.detail.get("commit"))?;
    last.as_str().map(str::to_owned)
}

/// What the last review of a head said.
pub(in crate::engine) fn last_review_notes(events: &[EventRecord], head: &CommitId) -> ReviewNotes {
    let last = results(events, GateName::Tier3, Some(head)).next_back();
    last.map(review_notes).unwrap_or_default()
}

/// The rules that no review of a head could check, from the last review that named some.
pub(in crate::engine) fn last_unchecked(
    events: &[EventRecord],
    head: &CommitId,
) -> Vec<UncheckedRule> {
    let reviews = results(events, GateName::Tier3, Some(head)).rev();
    let mut named = reviews.map(|event| review_notes(event).unchecked);
    named.find(|rules| !rules.is_empty()).unwrap_or_default()
}

/// Whether the last result of each pinned hidden test set on a head is that it passed.
pub(in crate::engine) fn sets_passed(
    events: &[EventRecord],
    head: &CommitId,
    pins: &[HoldoutPin],
) -> bool {
    pins.iter().all(|HoldoutPin { name, sha256 }| {
        let mut of_set = results(events, GateName::Holdout, Some(head)).rev();
        let last = of_set.find(|event| event.detail.get("set") == Some(&json!(name)));
        let green = json!({"gate": "holdout", "set": name, "sha256": sha256, "passed": true});
        last.is_some_and(|event| Some(&event.detail) == green.as_object())
    })
}

fn review_notes(event: &EventRecord) -> ReviewNotes {
    let items = |field: &str| {
        let items = event.detail.get(field).and_then(Value::as_array);
        items.map_or(&[][..], Vec::as_slice).iter()
    };
    ReviewNotes {
        findings: items("findings").filter_map(finding).collect(),
        unchecked: items("unchecked").filter_map(unchecked_rule).collect(),
        reason: text(event, "reason"),
    }
}

fn finding(item: &Value) -> Option<VerifierFinding> {
    let line = match item.get("line") {
        None | Some(Value::Null) => None,
        Some(line) => Some(line.as_i64()?),
    };
    Some(VerifierFinding {
        severity: item.get("severity")?.as_str()?.parse().ok()?,
        path: item.get("path")?.as_str()?.to_owned(),
        message: item.get("message")?.as_str()?.to_owned(),
        line,
        rule: item.get("rule").and_then(Value::as_str).map(str::to_owned),
    })
}

fn unchecked_rule(item: &Value) -> Option<UncheckedRule> {
    Some(UncheckedRule {
        rule: item.get("rule")?.as_str()?.to_owned(),
        reason: item.get("reason")?.as_str()?.to_owned(),
        concerns: item.get("concerns")?.as_str()?.parse().ok()?,
    })
}

/// Whether the event says that a hidden test set with this hash passed its own check.
pub(in crate::engine) fn proves_set(
    events: &[EventRecord],
    base: &CommitId,
    pin: &HoldoutPin,
) -> bool {
    results(events, GateName::HoldoutReference, Some(base)).any(|event| {
        event.passed() == Some(true)
            && event.detail.get("sha256").and_then(Value::as_str) == Some(&pin.sha256)
    })
}
