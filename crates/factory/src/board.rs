//! What a person or a chat sees of the runs, as values that become JSON.
//!
//! `hstack status --json` and `hstack mcp` print these, so the names and the order of the fields
//! are part of the interface. All text in them is free of secrets.

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

use crate::pystr;
use crate::store::{Ledger, RepoLock, StoreError};
use crate::text::redact::redact_secrets;
use crate::types::{
    AttemptLiveness, AttemptRecord, AttemptRole, AttemptStatus, CommitId, DriverName, EffortLevel,
    EventRecord, PendingAction, Playbook, Progress, ReviewKind, RunId, RunRecord, RunState, Slug,
    Step, Timestamp, Verdict,
};

/// How many seconds a sign of life counts.
pub const BEAT_FRESH_S: u32 = 30;
/// The most events that one page holds.
pub const EVENT_PAGE: usize = 50;

/// Whether a worker that should run gives signs of life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Liveness {
    Live,
    /// No sign for a while, or its process is gone.
    Stale,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AttemptView {
    pub attempt_id: u64,
    pub role: AttemptRole,
    /// What a builder did in this attempt. `None` for a verifier and before 0.12.0.
    pub step: Option<Step>,
    pub driver: DriverName,
    pub model: String,
    pub effort: EffortLevel,
    pub status: AttemptStatus,
    /// `None` once the attempt has ended.
    pub liveness: Option<Liveness>,
    /// The last tool and the file it worked on, below the clone of the run.
    pub last_activity: Option<String>,
    pub heartbeat_at: Option<Timestamp>,
    /// Seconds since the last sign of life, with one digit after the point.
    pub age_s: Option<f64>,
    /// The hStack version whose rules the attempt got. `None` before 0.12.0.
    pub hstack_version: Option<String>,
    /// The checksum of the rules that the attempt got. `None` before 0.12.0.
    pub rules_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AttemptDetail {
    #[serde(flatten)]
    pub view: AttemptView,
    pub verdict: Option<Verdict>,
    pub head_sha: Option<CommitId>,
}

/// A run on the board.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunView {
    pub run_id: RunId,
    pub repo_id: Slug,
    pub work_item_id: Slug,
    pub state: RunState,
    pub playbook: Option<Playbook>,
    pub step: Option<Step>,
    pub step_sha: Option<CommitId>,
    pub review: ReviewKind,
    pub pr_url: Option<String>,
    /// Whether an hStack works on the repo now.
    pub repo_busy: bool,
    /// The command to run next, or what to do about a run that is final.
    pub next: Option<String>,
    /// The latest one.
    pub attempt: Option<AttemptView>,
}

/// Every run that can still move.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Board {
    pub generated_at: Timestamp,
    pub events_cursor: i64,
    pub runs: Vec<RunView>,
}

/// All about one run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunDetail {
    pub run_id: RunId,
    pub state: RunState,
    pub playbook: Option<Playbook>,
    pub step: Option<Step>,
    pub step_sha: Option<CommitId>,
    pub review: ReviewKind,
    pub work_item_id: Slug,
    pub repo_id: Slug,
    pub base_branch: String,
    pub base_sha: CommitId,
    pub branch_name: String,
    pub head_sha: Option<CommitId>,
    pub fix_rounds_used: u64,
    pub pending_action: Option<PendingAction>,
    pub override_sha: Option<CommitId>,
    pub block_reason: Option<String>,
    pub pr_url: Option<String>,
    pub attempts: Vec<AttemptDetail>,
    /// Only of a VERIFIED run, and `None` if the draft cannot be read.
    pub pr_draft_title: Option<String>,
    pub repo_busy: bool,
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventPage {
    /// Where the next page starts. The cursor that was given if there is no newer event.
    pub events_cursor: i64,
    pub events: Vec<EventRecord>,
}

#[derive(Serialize)]
struct EventOut<'a> {
    event_id: u64,
    run_id: &'a RunId,
    kind: crate::types::EventKind,
    head_sha: Option<&'a CommitId>,
    from_state: Option<RunState>,
    to_state: Option<RunState>,
    created_at: &'a Timestamp,
    detail: &'a crate::types::Detail,
}

impl Serialize for EventPage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("EventPage", 2)?;
        state.serialize_field("events_cursor", &self.events_cursor)?;
        let events: Vec<EventOut<'_>> = self
            .events
            .iter()
            .map(|event| EventOut {
                event_id: event.event_id,
                run_id: &event.run_id,
                kind: event.kind,
                head_sha: event.head_sha.as_ref(),
                from_state: event.from_state,
                to_state: event.to_state,
                created_at: &event.created_at,
                detail: &event.detail,
            })
            .collect();
        state.serialize_field("events", &events)?;
        state.end()
    }
}

/// Whether a process with this number runs. This is [`crate::os::process::is_running`], which
/// tests can replace with a closure.
pub fn pid_alive(pid: u32) -> bool {
    crate::os::process::is_running(pid)
}

fn in_progress(state: RunState) -> bool {
    matches!(
        state,
        RunState::Intake
            | RunState::BaselineChecking
            | RunState::Executing
            | RunState::DiffGate
            | RunState::Tier1Checking
            | RunState::Tier3Reviewing
    )
}

fn redact_opt(value: &Option<String>) -> Option<String> {
    value.as_ref().map(|text| redact_secrets(text))
}

fn redact_json(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => *text = redact_secrets(text),
        serde_json::Value::Array(items) => {
            for item in items {
                redact_json(item);
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values_mut() {
                redact_json(item);
            }
        }
        _ => {}
    }
}

fn redacted_attempt(mut view: AttemptView) -> AttemptView {
    view.model = redact_secrets(&view.model);
    view.last_activity = redact_opt(&view.last_activity);
    view.hstack_version = redact_opt(&view.hstack_version);
    view.rules_sha256 = redact_opt(&view.rules_sha256);
    view
}

/// The playbook, the step and the commit of the step before the build, if the run has a progress.
fn progress_parts(
    progress: Option<&Progress>,
) -> (Option<Playbook>, Option<Step>, Option<CommitId>) {
    progress.map_or((None, None, None), |progress| {
        (
            Some(progress.playbook()),
            Some(progress.step()),
            progress.step_sha().cloned(),
        )
    })
}

fn redacted_event(mut event: EventRecord) -> EventRecord {
    for value in event.detail.values_mut() {
        redact_json(value);
    }
    event
}

fn inside_clone(activity: Option<&str>, clone_path: &str) -> Option<String> {
    let activity = activity?;
    match activity.split_once(' ') {
        None => Some(activity.to_owned()),
        Some((tool, path)) => {
            let prefix = format!("{clone_path}/");
            let kept = path.strip_prefix(&prefix).unwrap_or(path);
            Some(format!("{tool} {kept}"))
        }
    }
}

fn round_one_digit(value: f64) -> f64 {
    format!("{value:.1}").parse().unwrap_or(value)
}

fn attempt_view(
    run: &RunRecord,
    attempt: &AttemptRecord,
    seen: &std::collections::BTreeMap<u64, AttemptLiveness>,
    now: &Timestamp,
    alive: &impl Fn(u32) -> bool,
) -> AttemptView {
    let beat = &seen[&attempt.attempt_id];
    let mut liveness = None;
    let mut age_s = None;
    if attempt.status() == AttemptStatus::Running {
        let last_sign = beat.heartbeat_at.as_ref().unwrap_or(&attempt.started_at);
        let age = now.seconds_since(last_sign).max(0.0);
        age_s = Some(age);
        let fresh = age <= f64::from(BEAT_FRESH_S);
        let live = fresh && beat.pid.is_none_or(&alive);
        liveness = Some(if live {
            Liveness::Live
        } else {
            Liveness::Stale
        });
    }
    AttemptView {
        attempt_id: attempt.attempt_id,
        role: attempt.role,
        step: attempt.step,
        driver: attempt.driver,
        model: attempt.model.clone(),
        effort: attempt.effort,
        status: attempt.status(),
        liveness,
        last_activity: inside_clone(beat.last_activity.as_deref(), &run.clone_path),
        heartbeat_at: beat.heartbeat_at.clone(),
        age_s: age_s.map(round_one_digit),
        hstack_version: attempt
            .rules
            .as_ref()
            .map(|rules| rules.hstack_version.clone()),
        rules_sha256: attempt
            .rules
            .as_ref()
            .map(|rules| rules.rules_sha256.clone()),
    }
}

/// What the owner can do about a run that nothing continues.
fn final_step(ledger: &Ledger, run: &RunRecord) -> Option<String> {
    let base = &run.base_branch;
    let spec = pystr::shell_quote(&run.spec_path);
    let attempts = ledger
        .home()
        .runs()
        .join(run.run_id.as_str())
        .join("attempts");
    let attempts = format!("{}/", attempts.display());
    let step = match run.state {
        RunState::BlockedBaseline => format!(
            "Read the blocker. Fix the failing [setup] command or holdout set, or make Tier 1 \
             green on {base} (see \"Fix a red base\" in docs/FACTORY.md), then hstack run {spec}"
        ),
        RunState::BlockedDiffGate => format!(
            "Read the blocker for each broken rule and path, and the builder attempts in \
             {attempts}. Narrow the work item, or for a protected-path rule list an intended \
             path in allowed_protected_paths, then hstack run {spec}"
        ),
        RunState::BlockedCircuitBreaker => format!(
            "Read the blocker and the attempts in {attempts}. Split or clarify the work item, \
             check the holdout set if it stayed red, or raise [budgets] in the repo config if \
             the builder ran out of budget or time, then hstack run {spec}"
        ),
        // The blocker of a merge into another branch is the only one with these words.
        RunState::BlockedPrDrifted
            if (run.block_reason.as_deref()).is_some_and(|why| why.contains("was merged into")) =>
        {
            format!(
                "The PR was merged into another branch than {base}, where nobody checked it. Read \
                 the blocker and check the PR on GitHub. For more changes, write a new work item \
                 and hstack run it"
            )
        }
        RunState::BlockedPrDrifted => {
            "The PR head no longer matches head_sha, so hstack merge refuses it. Read the \
             blocker and check the PR on GitHub. For more changes, write a new work item and \
             hstack run it"
                .to_owned()
        }
        RunState::FailedWorker => format!(
            "Read the blocker and the last builder attempt in {attempts}. Fix the cause, then \
             hstack run {spec}"
        ),
        RunState::Aborted => format!(
            "It ended without a merge, and the blocker names the cause. To try again, hstack run \
             {spec}"
        ),
        _ => return None,
    };
    Some(step)
}

fn next_hint(ledger: &Ledger, run: &RunRecord) -> Option<String> {
    if run.pending_action.is_some() {
        return Some(format!("hstack resume {}", run.run_id));
    }
    if run.state == RunState::Verified
        && let Some(head) = &run.head_sha
    {
        return Some(format!("hstack publish {} --sha {head}", run.run_id));
    }
    if run.state == RunState::PrOpened
        && let Some(head) = &run.head_sha
    {
        return Some(format!("hstack merge {} --sha {head}", run.run_id));
    }
    if run.state == RunState::BlockedBuilderQuota || in_progress(run.state) {
        return Some(format!("hstack resume {}", run.run_id));
    }
    if run.state == RunState::BlockedVerifierUnavailable {
        let Some(head) = &run.head_sha else {
            return Some(format!("hstack resume {}", run.run_id));
        };
        return Some(format!(
            "hstack resume {} (owner only: hstack override-verifier {} --sha {head} --reason \"<text>\")",
            run.run_id, run.run_id
        ));
    }
    Some(format!("this run is final. {}", final_step(ledger, run)?))
}

fn next_step(ledger: &Ledger, run: &RunRecord, busy: bool) -> Option<String> {
    if busy && !run.state.is_final() {
        return None;
    }
    next_hint(ledger, run)
}

/// The board at a moment. `alive` says whether a process with this number runs, which is
/// [`crate::os::process::is_running`] but in a test.
///
/// # Errors
///
/// If the ledger cannot be read.
pub fn board(
    ledger: &Ledger,
    now: &Timestamp,
    alive: impl Fn(u32) -> bool,
) -> Result<Board, StoreError> {
    let events_cursor = ledger.last_event_cursor()?;
    let mut runs = Vec::new();
    for run in ledger.runs()? {
        if run.state.is_final() {
            continue;
        }
        let attempts = ledger.attempts(&run.run_id)?;
        let seen = ledger.liveness(&run.run_id)?;
        let latest = attempts
            .last()
            .map(|attempt| redacted_attempt(attempt_view(&run, attempt, &seen, now, &alive)));
        let busy = RepoLock::is_busy(ledger.home(), &run.repo_id)?;
        let next = redact_opt(&next_step(ledger, &run, busy));
        let review = run.review();
        let (playbook, step, step_sha) = progress_parts(run.progress.as_ref());
        runs.push(RunView {
            run_id: run.run_id,
            repo_id: run.repo_id,
            work_item_id: run.work_item_id,
            state: run.state,
            playbook,
            step,
            step_sha,
            review,
            pr_url: redact_opt(&run.pr_url),
            repo_busy: busy,
            next,
            attempt: latest,
        });
    }
    Ok(Board {
        generated_at: now.clone(),
        events_cursor,
        runs,
    })
}

/// # Errors
///
/// If there is no such run.
pub fn run_detail(
    ledger: &Ledger,
    run_id: &RunId,
    now: &Timestamp,
    alive: impl Fn(u32) -> bool,
) -> Result<RunDetail, StoreError> {
    let run = ledger.run(run_id)?;
    let records = ledger.attempts(run_id)?;
    let seen = ledger.liveness(run_id)?;
    let attempts: Vec<AttemptDetail> = records
        .iter()
        .map(|attempt| AttemptDetail {
            view: redacted_attempt(attempt_view(&run, attempt, &seen, now, &alive)),
            verdict: attempt.verdict(),
            head_sha: attempt.head_sha.clone(),
        })
        .collect();
    let title = if run.state == RunState::Verified && run.head_sha.is_some() {
        ledger
            .load_pr_draft(run_id)
            .ok()
            .map(|draft| draft.title().to_owned())
    } else {
        None
    };
    let busy = RepoLock::is_busy(ledger.home(), &run.repo_id)?;
    let (playbook, step, step_sha) = progress_parts(run.progress.as_ref());
    Ok(RunDetail {
        run_id: run.run_id.clone(),
        state: run.state,
        playbook,
        step,
        step_sha,
        review: run.review(),
        work_item_id: run.work_item_id.clone(),
        repo_id: run.repo_id.clone(),
        base_branch: redact_secrets(&run.base_branch),
        base_sha: run.base_sha.clone(),
        branch_name: redact_secrets(&run.branch_name),
        head_sha: run.head_sha.clone(),
        fix_rounds_used: run.fix_rounds_used,
        pending_action: run.pending_action,
        override_sha: run.override_sha.clone(),
        block_reason: redact_opt(&run.block_reason),
        pr_url: redact_opt(&run.pr_url),
        attempts,
        pr_draft_title: redact_opt(&title),
        repo_busy: busy,
        next: redact_opt(&next_step(ledger, &run, busy)),
    })
}

/// At most [`EVENT_PAGE`] events of all runs after a cursor, the oldest first.
///
/// # Errors
///
/// If the ledger cannot be read.
pub fn events_since(ledger: &Ledger, cursor: i64) -> Result<EventPage, StoreError> {
    let page = ledger.events_since(cursor, EVENT_PAGE)?;
    let events_cursor = page.last().map_or(cursor, |(at, _)| *at);
    let events = page
        .into_iter()
        .map(|(_, event)| redacted_event(event))
        .collect();
    Ok(EventPage {
        events_cursor,
        events,
    })
}

#[cfg(test)]
pub(crate) mod fixture {
    use std::path::Path;

    use chrono::SecondsFormat;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use crate::config::resolve_home;
    use crate::store::{Ledger, NewAttempt};
    use crate::types::{
        AttemptOutcome, AttemptRecord, AttemptRole, CommitId, Detail, DriverName, EffortLevel,
        EndStatus, RulesStamp, RunId, RunRecord, RunState, Timestamp, Vendor, Verdict, WorkerBeat,
        WorkerConfig,
    };

    pub(crate) const T0: &str = "2026-12-18T10:00:00.000000+00:00";
    pub(crate) const T1: &str = "2026-12-18T10:05:00.000000+00:00";
    pub(crate) const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    pub(crate) const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    pub(crate) const SHA_C: &str = "cccccccccccccccccccccccccccccccccccccccc";
    pub(crate) const PR_URL: &str = "https://github.com/acme/widgets/pull/42";
    pub(crate) const TOKEN: &str = "gho_RigToken0123456789abcdefXYZ";

    pub(crate) struct Fixture {
        pub(crate) _folder: TempDir,
        pub(crate) path: std::path::PathBuf,
        pub(crate) ledger: Ledger,
    }

    pub(crate) fn home() -> Fixture {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("home");
        let ledger = Ledger::new(resolve_home(&path));
        Fixture {
            _folder: folder,
            path,
            ledger,
        }
    }

    pub(crate) fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    pub(crate) fn plus(ts: &Timestamp, millis: i64) -> Timestamp {
        let at = ts.at() + chrono::Duration::milliseconds(millis);
        at.to_rfc3339_opts(SecondsFormat::Micros, false)
            .parse()
            .unwrap()
    }

    pub(crate) fn run(run_id: &str, state: RunState) -> RunRecord {
        RunRecord {
            run_id: run_id.parse().unwrap(),
            work_item_id: "wi-1".parse().unwrap(),
            repo_id: "widgets".parse().unwrap(),
            spec_path: "/specs/wi-1.md".to_owned(),
            spec_sha256: "c".repeat(64),
            base_branch: "main".to_owned(),
            base_sha: SHA_A.parse().unwrap(),
            branch_name: format!("hstack/wi-1-{}", &run_id[..run_id.len().min(8)]),
            clone_path: format!("/home/.hstack/work/{run_id}"),
            head_sha: None,
            builder_vendor: Vendor::Anthropic,
            verifier_vendor: Vendor::Google,
            state,
            block_reason: None,
            pending_action: None,
            fix_rounds_used: 0,
            override_sha: None,
            pr_number: None,
            pr_url: None,
            created_at: at(T0),
            updated_at: at(T0),
            allow_same_vendor_verifier: false,
            progress: None,
        }
    }

    pub(crate) fn worker(role: AttemptRole, same_vendor: bool) -> WorkerConfig {
        match (role, same_vendor) {
            (AttemptRole::Builder, _) => WorkerConfig::new(
                role,
                DriverName::Claude,
                "claude-opus-5-5",
                EffortLevel::High,
            )
            .unwrap(),
            (AttemptRole::Verifier, true) => WorkerConfig::new(
                role,
                DriverName::Claude,
                "claude-opus-5-6",
                EffortLevel::High,
            )
            .unwrap(),
            (AttemptRole::Verifier, false) => {
                WorkerConfig::new(role, DriverName::Agy, "gemini-4-neon", EffortLevel::High)
                    .unwrap()
            }
        }
    }

    fn clear_old_attempt(ledger: &Ledger, run_id: &str, attempt_id: u64) {
        let db = rusqlite::Connection::open(ledger.path()).unwrap();
        db.execute(
            "UPDATE attempts SET step = NULL, hstack_version = NULL, rules_sha256 = NULL \
             WHERE run_id = ?1 AND attempt_id = ?2",
            rusqlite::params![run_id, attempt_id as i64],
        )
        .unwrap();
    }

    pub(crate) fn start_with_rules(
        ledger: &Ledger,
        run_id: &str,
        role: AttemptRole,
        same_vendor: bool,
        rules: &RulesStamp,
    ) -> AttemptRecord {
        let id: RunId = run_id.parse().unwrap();
        let worker = worker(role, same_vendor);
        ledger
            .start_attempt(&NewAttempt {
                run_id: &id,
                role,
                worker: &worker,
                head_sha: None,
                artifact_dir: Path::new("/runs/attempts/1"),
                rules,
            })
            .unwrap()
    }

    pub(crate) fn start(ledger: &Ledger, run_id: &str) -> AttemptRecord {
        let started = start_with_rules(
            ledger,
            run_id,
            AttemptRole::Builder,
            false,
            &RulesStamp::of_this_hstack(&"0".repeat(64)),
        );
        clear_old_attempt(ledger, run_id, started.attempt_id);
        AttemptRecord {
            step: None,
            rules: None,
            ..started
        }
    }

    pub(crate) fn set_started_at(ledger: &Ledger, run_id: &str, attempt_id: u64, at: &str) {
        let db = rusqlite::Connection::open(ledger.path()).unwrap();
        db.execute(
            "UPDATE attempts SET started_at = ?1 WHERE run_id = ?2 AND attempt_id = ?3",
            rusqlite::params![at, run_id, attempt_id as i64],
        )
        .unwrap();
    }

    pub(crate) fn beat(
        ledger: &Ledger,
        run_id: &str,
        pid: u32,
        activity: Option<&str>,
    ) -> Timestamp {
        let id: RunId = run_id.parse().unwrap();
        ledger
            .beat_attempt(
                &id,
                1,
                &WorkerBeat {
                    pid,
                    last_activity: activity.map(str::to_owned),
                },
            )
            .unwrap();
        ledger.liveness(&id).unwrap()[&1]
            .heartbeat_at
            .clone()
            .unwrap()
    }

    pub(crate) fn finish_with_rules(
        ledger: &Ledger,
        run_id: &str,
        role: AttemptRole,
        same_vendor: bool,
        verdict: Option<Verdict>,
        rules: &RulesStamp,
    ) -> AttemptRecord {
        let id: RunId = run_id.parse().unwrap();
        let worker = worker(role, same_vendor);
        let head: CommitId = SHA_B.parse().unwrap();
        let head_arg = (role == AttemptRole::Verifier).then_some(&head);
        let started = ledger
            .start_attempt(&NewAttempt {
                run_id: &id,
                role,
                worker: &worker,
                head_sha: head_arg,
                artifact_dir: Path::new("/runs/attempts/1"),
                rules,
            })
            .unwrap();
        ledger
            .finish_attempt(
                &id,
                started.attempt_id,
                Some(&head),
                AttemptOutcome {
                    status: EndStatus::Done,
                    verdict,
                    cost_usd: (role == AttemptRole::Builder).then_some(0.25),
                    duration_s: Some(12.5),
                    finished_at: at(T1),
                },
            )
            .unwrap()
    }

    pub(crate) fn finish(
        ledger: &Ledger,
        run_id: &str,
        role: AttemptRole,
        same_vendor: bool,
        verdict: Option<Verdict>,
    ) -> AttemptRecord {
        let finished = finish_with_rules(
            ledger,
            run_id,
            role,
            same_vendor,
            verdict,
            &RulesStamp::of_this_hstack(&"0".repeat(64)),
        );
        clear_old_attempt(ledger, run_id, finished.attempt_id);
        AttemptRecord {
            step: None,
            rules: None,
            ..finished
        }
    }

    pub(crate) fn detail(value: Value) -> Detail {
        value.as_object().unwrap().clone()
    }

    pub(crate) fn empty_detail() -> Detail {
        json!({}).as_object().unwrap().clone()
    }

    pub(crate) fn dead_pid() -> u32 {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "exit 0"])
            .spawn()
            .unwrap();
        let pid = child.id();
        child.wait().unwrap();
        pid
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::json;

    use super::fixture::*;
    use super::*;
    use crate::store::RepoLock;
    use crate::types::{
        AttemptRole, CommitId, EventKind, Playbook, Progress, RulesStamp, Step, Verdict,
    };

    fn now_at(text: &str) -> Timestamp {
        at(text)
    }

    #[test]
    fn every_progress_is_in_the_board_and_detail_with_null_fields_for_an_old_run() {
        let fixture = home();
        let ledger = &fixture.ledger;
        let stamp = RulesStamp {
            hstack_version: "0.12.0".to_owned(),
            rules_sha256: "a".repeat(64),
        };
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let cases = [
            ("feature-design", Playbook::Feature, Step::Design, None),
            ("bugfix-test", Playbook::BugFix, Step::Test, None),
            ("refactoring-test", Playbook::Refactoring, Step::Test, None),
            ("feature-build", Playbook::Feature, Step::Build, None),
            ("bugfix-build", Playbook::BugFix, Step::Build, Some(SHA_B)),
            (
                "refactoring-build",
                Playbook::Refactoring,
                Step::Build,
                Some(SHA_B),
            ),
        ];
        for (id, playbook, step, step_sha) in cases {
            let expected_sha: Option<CommitId> = step_sha.map(|sha| sha.parse().unwrap());
            let mut record = run(id, RunState::Executing);
            record.progress = Some(Progress::new(playbook, step, expected_sha.clone()).unwrap());
            ledger.create_run(&record).unwrap();
            finish_with_rules(ledger, id, AttemptRole::Builder, false, None, &stamp);
            let now = now_at(T0);
            let detail = run_detail(ledger, &id.parse().unwrap(), &now, |_| true).unwrap();
            assert_eq!(detail.playbook, Some(playbook));
            assert_eq!(detail.step, Some(step));
            assert_eq!(detail.step_sha, expected_sha);
            let detail_json = serde_json::to_value(&detail).unwrap();
            assert_eq!(detail_json["playbook"], json!(playbook.as_str()));
            assert_eq!(detail_json["step"], json!(step.as_str()));
            match &expected_sha {
                Some(sha) => assert_eq!(detail_json["step_sha"], json!(sha.as_str())),
                None => assert!(detail_json["step_sha"].is_null()),
            }
            let attempt = &detail_json["attempts"][0];
            assert_eq!(attempt["step"], json!(step.as_str()));
            assert_eq!(attempt["hstack_version"], "0.12.0");
            assert_eq!(attempt["rules_sha256"], a);

            let shown = board(ledger, &now, |_| true).unwrap();
            let entry = shown
                .runs
                .iter()
                .find(|entry| entry.run_id.as_str() == id)
                .unwrap();
            assert_eq!(entry.playbook, Some(playbook));
            assert_eq!(entry.step, Some(step));
            assert_eq!(entry.step_sha, expected_sha);
            let entry_json = serde_json::to_value(entry).unwrap();
            assert_eq!(entry_json["playbook"], json!(playbook.as_str()));
            assert_eq!(entry_json["step"], json!(step.as_str()));
            match &expected_sha {
                Some(sha) => assert_eq!(entry_json["step_sha"], json!(sha.as_str())),
                None => assert!(entry_json["step_sha"].is_null()),
            }
            let view = entry.attempt.as_ref().unwrap();
            assert_eq!(view.step, Some(step));
            assert_eq!(view.hstack_version.as_deref(), Some("0.12.0"));
            assert_eq!(view.rules_sha256.as_deref(), Some(a.as_str()));
        }

        let mut old = run("old-run", RunState::Executing);
        old.progress = None;
        ledger.create_run(&old).unwrap();
        finish(ledger, "old-run", AttemptRole::Builder, false, None);
        let now = now_at(T0);
        let detail = run_detail(ledger, &"old-run".parse().unwrap(), &now, |_| true).unwrap();
        assert_eq!(
            (detail.playbook, detail.step, detail.step_sha.as_ref()),
            (None, None, None)
        );
        let detail_json = serde_json::to_value(&detail).unwrap();
        for field in ["playbook", "step", "step_sha"] {
            assert!(detail_json[field].is_null(), "{field}: {detail_json}");
        }
        let attempt = &detail_json["attempts"][0];
        for field in ["step", "hstack_version", "rules_sha256"] {
            assert!(attempt[field].is_null(), "{field}: {attempt}");
        }
        let shown = board(ledger, &now, |_| true).unwrap();
        let entry = shown
            .runs
            .iter()
            .find(|entry| entry.run_id.as_str() == "old-run")
            .unwrap();
        assert_eq!(
            (entry.playbook, entry.step, entry.step_sha.clone()),
            (None, None, None)
        );
        let entry_json = serde_json::to_value(entry).unwrap();
        for field in ["playbook", "step", "step_sha"] {
            assert!(entry_json[field].is_null(), "{field}: {entry_json}");
        }
        let view = entry.attempt.as_ref().unwrap();
        assert_eq!(
            (view.step, &view.hstack_version, &view.rules_sha256),
            (None, &None, &None)
        );

        let mut mixed = run("mixed-rules", RunState::Executing);
        mixed.progress = Some(Progress::BuildFeature);
        ledger.create_run(&mixed).unwrap();
        let first = RulesStamp {
            hstack_version: "0.12.0".to_owned(),
            rules_sha256: a.clone(),
        };
        let second = RulesStamp {
            hstack_version: "0.13.0".to_owned(),
            rules_sha256: b.clone(),
        };
        finish_with_rules(
            ledger,
            "mixed-rules",
            AttemptRole::Builder,
            false,
            None,
            &first,
        );
        finish_with_rules(
            ledger,
            "mixed-rules",
            AttemptRole::Builder,
            false,
            None,
            &second,
        );
        let detail = run_detail(ledger, &"mixed-rules".parse().unwrap(), &now, |_| true).unwrap();
        let stamps: Vec<(&str, &str)> = detail
            .attempts
            .iter()
            .map(|attempt| {
                (
                    attempt.view.hstack_version.as_deref().unwrap(),
                    attempt.view.rules_sha256.as_deref().unwrap(),
                )
            })
            .collect();
        assert_eq!(stamps, [("0.12.0", a.as_str()), ("0.13.0", b.as_str())]);
    }

    #[test]
    fn the_board_shows_a_live_run_with_its_latest_attempt() {
        let fixture = home();
        let ledger = &fixture.ledger;
        ledger
            .create_run(&run("run0001", RunState::Executing))
            .unwrap();
        ledger
            .record_event(
                &"run0001".parse().unwrap(),
                EventKind::GateResult,
                None,
                empty_detail(),
            )
            .unwrap();
        start(ledger, "run0001");
        set_started_at(ledger, "run0001", 1, T0);
        let beat_at = beat(ledger, "run0001", 4242, Some("Edit src/app.txt"));
        let now = plus(&beat_at, 4_000);
        let lock = RepoLock::acquire(ledger.home(), &"widgets".parse().unwrap()).unwrap();
        let shown = board(ledger, &now, |pid| pid == 4242).unwrap();
        drop(lock);
        assert_eq!(shown.events_cursor, 1);
        let [run] = shown.runs.as_slice() else {
            panic!("one run");
        };
        assert_eq!(run.run_id.as_str(), "run0001");
        assert_eq!(run.state, RunState::Executing);
        assert_eq!(run.review, ReviewKind::CrossVendor);
        assert!(run.repo_busy);
        assert!(run.next.is_none());
        let attempt = run.attempt.as_ref().unwrap();
        assert_eq!(attempt.attempt_id, 1);
        assert_eq!(attempt.role, AttemptRole::Builder);
        assert_eq!(attempt.liveness, Some(Liveness::Live));
        assert_eq!(attempt.last_activity.as_deref(), Some("Edit src/app.txt"));
        assert_eq!(attempt.age_s, Some(4.0));
        assert_eq!(attempt.heartbeat_at.as_ref(), Some(&beat_at));
    }

    #[test]
    fn the_board_and_the_detail_mark_a_same_vendor_run() {
        let fixture = home();
        let ledger = &fixture.ledger;
        let mut record = run("run0001", RunState::Intake);
        record.verifier_vendor = crate::types::Vendor::Anthropic;
        record.allow_same_vendor_verifier = true;
        ledger.create_run(&record).unwrap();
        let now = Timestamp::now();
        let shown = board(ledger, &now, |_| true).unwrap();
        assert_eq!(shown.runs[0].review, ReviewKind::SameVendor);
        let detail = run_detail(ledger, &"run0001".parse().unwrap(), &now, |_| true).unwrap();
        assert_eq!(detail.review, ReviewKind::SameVendor);
    }

    #[test]
    fn a_running_attempt_goes_stale_when_its_beat_ages_or_its_pid_dies() {
        for (age_s, alive, expected) in [
            (30.0_f64, true, Liveness::Live),
            (30.001, true, Liveness::Stale),
            (1.0, false, Liveness::Stale),
        ] {
            let fixture = home();
            let ledger = &fixture.ledger;
            ledger
                .create_run(&run("run0001", RunState::Executing))
                .unwrap();
            start(ledger, "run0001");
            set_started_at(ledger, "run0001", 1, T0);
            let beat_at = beat(ledger, "run0001", 4242, None);
            let now = plus(&beat_at, (age_s * 1000.0).round() as i64);
            let shown = board(ledger, &now, |_| alive).unwrap();
            assert_eq!(
                shown.runs[0].attempt.as_ref().unwrap().liveness,
                Some(expected)
            );
            let detail = run_detail(ledger, &"run0001".parse().unwrap(), &now, |_| alive).unwrap();
            assert_eq!(detail.attempts[0].view.liveness, Some(expected));
        }
    }

    #[test]
    fn a_run_has_no_next_command_while_its_repo_is_busy() {
        for (state, command) in [
            (
                RunState::BaselineChecking,
                "hstack resume run0001".to_owned(),
            ),
            (RunState::Executing, "hstack resume run0001".to_owned()),
            (RunState::Tier1Checking, "hstack resume run0001".to_owned()),
            (
                RunState::Verified,
                format!("hstack publish run0001 --sha {SHA_B}"),
            ),
        ] {
            let fixture = home();
            let ledger = &fixture.ledger;
            let mut record = run("run0001", state);
            record.head_sha = Some(SHA_B.parse().unwrap());
            ledger.create_run(&record).unwrap();
            let started = now_at(T0);
            let show = || {
                let shown = board(ledger, &started, |_| true).unwrap();
                let detail =
                    run_detail(ledger, &"run0001".parse().unwrap(), &started, |_| true).unwrap();
                assert_eq!(
                    (detail.repo_busy, detail.next.clone()),
                    (shown.runs[0].repo_busy, shown.runs[0].next.clone())
                );
                (shown.runs[0].repo_busy, shown.runs[0].next.clone())
            };
            {
                let _lock = RepoLock::acquire(ledger.home(), &"widgets".parse().unwrap()).unwrap();
                assert_eq!(show(), (true, None), "{state:?}");
            }
            {
                let _lock = RepoLock::acquire(ledger.home(), &"gadgets".parse().unwrap()).unwrap();
                assert_eq!(show(), (false, Some(command)), "{state:?}");
            }
        }
    }

    #[test]
    fn a_final_run_keeps_its_advice_while_its_repo_is_busy() {
        let fixture = home();
        let ledger = &fixture.ledger;
        ledger
            .create_run(&run("run0001", RunState::FailedWorker))
            .unwrap();
        let detail = {
            let _lock = RepoLock::acquire(ledger.home(), &"widgets".parse().unwrap()).unwrap();
            run_detail(ledger, &"run0001".parse().unwrap(), &now_at(T0), |_| true).unwrap()
        };
        assert!(detail.repo_busy);
        assert!(
            detail
                .next
                .as_deref()
                .unwrap()
                .starts_with("this run is final. Read the blocker")
        );
    }

    #[test]
    fn a_path_that_looks_like_a_placeholder_stays_as_it_is() {
        let fixture = home();
        let mut record = run("run0001", RunState::FailedWorker);
        record.spec_path = "/specs/{attempts}.md".to_owned();
        let next = next_hint(&fixture.ledger, &record).unwrap();
        assert!(
            next.ends_with(", then hstack run '/specs/{attempts}.md'"),
            "{next}"
        );
    }

    #[test]
    fn an_attempt_with_no_beat_yet_ages_from_its_start() {
        for (age_s, expected) in [(30, Liveness::Live), (31, Liveness::Stale)] {
            let fixture = home();
            let ledger = &fixture.ledger;
            ledger
                .create_run(&run("run0001", RunState::Executing))
                .unwrap();
            start(ledger, "run0001");
            set_started_at(ledger, "run0001", 1, T0);
            let now = plus(&now_at(T0), age_s * 1000);
            let shown = board(ledger, &now, |_| false).unwrap();
            let attempt = shown.runs[0].attempt.as_ref().unwrap();
            assert_eq!(attempt.liveness, Some(expected));
            assert_eq!(attempt.age_s, Some(age_s as f64));
            assert!(attempt.heartbeat_at.is_none());
        }
    }

    #[test]
    fn the_latest_attempt_wins_and_a_finished_one_has_no_liveness() {
        let fixture = home();
        let ledger = &fixture.ledger;
        let mut record = run("run0001", RunState::Verified);
        record.head_sha = Some(SHA_B.parse().unwrap());
        ledger.create_run(&record).unwrap();
        finish(ledger, "run0001", AttemptRole::Builder, false, None);
        finish(
            ledger,
            "run0001",
            AttemptRole::Verifier,
            false,
            Some(Verdict::Pass),
        );
        let shown = board(ledger, &now_at(T0), |_| true).unwrap();
        let attempt = shown.runs[0].attempt.as_ref().unwrap();
        assert_eq!(
            (attempt.attempt_id, attempt.role, attempt.status),
            (2, AttemptRole::Verifier, AttemptStatus::Done)
        );
        assert_eq!((attempt.liveness, attempt.age_s), (None, None));
        assert_eq!(
            shown.runs[0].next.as_deref(),
            Some(&format!("hstack publish run0001 --sha {SHA_B}")[..])
        );
    }

    #[test]
    fn the_board_holds_only_the_runs_that_can_still_move() {
        let fixture = home();
        let ledger = &fixture.ledger;
        for state in RunState::ALL {
            let run_id = format!("run-{}", state.as_str().to_lowercase().replace('_', "-"));
            let mut record = run(&run_id, *state);
            record.created_at = Timestamp::now();
            record.updated_at = record.created_at.clone();
            ledger.create_run(&record).unwrap();
        }
        let shown = board(ledger, &now_at(T0), |_| true).unwrap();
        for run in &shown.runs {
            assert!(run.attempt.is_none());
        }
        let states: BTreeSet<&str> = shown.runs.iter().map(|run| run.state.as_str()).collect();
        let expected_final = BTreeSet::from([
            "MERGED",
            "BLOCKED_BASELINE",
            "BLOCKED_DIFF_GATE",
            "BLOCKED_CIRCUIT_BREAKER",
            "BLOCKED_PR_DRIFTED",
            "FAILED_WORKER",
            "ABORTED",
        ]);
        let missing: BTreeSet<&str> = RunState::ALL
            .iter()
            .map(|state| state.as_str())
            .filter(|name| !states.contains(name))
            .collect();
        assert_eq!(missing, expected_final);
    }

    #[test]
    fn a_drifted_run_says_whether_the_commit_or_the_branch_was_another_one() {
        let fixture = home();
        let next_after = |run_id: &str, reason: &str| {
            let mut record = run(run_id, RunState::BlockedPrDrifted);
            record.block_reason = Some(reason.to_owned());
            fixture.ledger.create_run(&record).unwrap();
            let id = run_id.parse().unwrap();
            let detail = run_detail(&fixture.ledger, &id, &now_at(T0), |_| true).unwrap();
            detail.next.unwrap()
        };
        let next = next_after(
            "run0001",
            "PR head commit is a, expected b; refusing due to drift",
        );
        assert!(
            next.contains("The PR head no longer matches head_sha"),
            "{next}"
        );
        let next = next_after(
            "run0002",
            "PR #42 was merged into 'release', but run run0002 was",
        );
        let expected = "The PR was merged into another branch than main, where nobody checked it.";
        assert!(next.contains(expected), "{next}");
        assert!(!next.contains("head_sha"), "{next}");
    }

    #[test]
    fn run_detail_holds_what_status_prints() {
        let fixture = home();
        let ledger = &fixture.ledger;
        let mut record = run("run0001", RunState::Verified);
        record.head_sha = Some(SHA_B.parse().unwrap());
        record.pr_url = Some(PR_URL.to_owned());
        record.fix_rounds_used = 1;
        ledger.create_run(&record).unwrap();
        finish(ledger, "run0001", AttemptRole::Builder, false, None);
        finish(
            ledger,
            "run0001",
            AttemptRole::Verifier,
            false,
            Some(Verdict::Pass),
        );
        ledger
            .save_pr_draft(
                &"run0001".parse().unwrap(),
                &crate::types::PrDraft::new("Greet the whole world".to_owned(), "Body".to_owned())
                    .unwrap(),
            )
            .unwrap();
        let detail =
            run_detail(ledger, &"run0001".parse().unwrap(), &now_at(T0), |_| true).unwrap();
        assert_eq!(
            detail.pr_draft_title.as_deref(),
            Some("Greet the whole world")
        );
        let pairs: Vec<_> = detail
            .attempts
            .iter()
            .map(|attempt| {
                (
                    attempt.view.attempt_id,
                    attempt.verdict,
                    attempt.head_sha.as_ref().map(|sha| sha.as_str()),
                )
            })
            .collect();
        assert_eq!(
            pairs,
            [
                (1, None, Some(SHA_B)),
                (2, Some(Verdict::Pass), Some(SHA_B))
            ]
        );
        assert_eq!(detail.pr_url.as_deref(), Some(PR_URL));
        assert_eq!(
            detail.next.as_deref(),
            Some(&format!("hstack publish run0001 --sha {SHA_B}")[..])
        );
        let json = crate::text::json::dump(&detail);
        assert!(json.contains("\"base_branch\": \"main\""));
    }

    #[test]
    fn the_last_activity_names_a_path_inside_the_clone() {
        let clone = "/home/.hstack/work/run0001";
        for (activity, shown) in [
            (
                format!("Edit {clone}/src/cli.ts"),
                "Edit src/cli.ts".to_owned(),
            ),
            (
                format!("Edit {clone}/my src/cli.ts"),
                "Edit my src/cli.ts".to_owned(),
            ),
            (
                format!("Read {clone}-old/notes.md"),
                format!("Read {clone}-old/notes.md"),
            ),
            (
                format!("Read /backup{clone}/notes.md"),
                format!("Read /backup{clone}/notes.md"),
            ),
            ("Read /etc/hosts".to_owned(), "Read /etc/hosts".to_owned()),
            ("Bash".to_owned(), "Bash".to_owned()),
        ] {
            let fixture = home();
            let ledger = &fixture.ledger;
            ledger
                .create_run(&run("run0001", RunState::Executing))
                .unwrap();
            start(ledger, "run0001");
            set_started_at(ledger, "run0001", 1, T0);
            let now = beat(ledger, "run0001", 4242, Some(&activity));
            let board = board(ledger, &now, |_| true).unwrap();
            let detail = run_detail(ledger, &"run0001".parse().unwrap(), &now, |_| true).unwrap();
            assert_eq!(
                board.runs[0]
                    .attempt
                    .as_ref()
                    .unwrap()
                    .last_activity
                    .as_deref(),
                Some(shown.as_str())
            );
            assert_eq!(
                detail.attempts[0].view.last_activity.as_deref(),
                Some(shown.as_str())
            );
            let kept = ledger.liveness(&"run0001".parse().unwrap()).unwrap()[&1]
                .last_activity
                .clone();
            assert_eq!(kept.as_deref(), Some(activity.as_str()));
        }
    }

    #[test]
    fn no_secret_leaves_through_any_view() {
        let fixture = home();
        let ledger = &fixture.ledger;
        let mut record = run("run0001", RunState::Executing);
        record.block_reason = Some(format!("stopped near {TOKEN}"));
        ledger.create_run(&record).unwrap();
        start(ledger, "run0001");
        set_started_at(ledger, "run0001", 1, T0);
        let now = beat(
            ledger,
            "run0001",
            4242,
            Some(&format!("Read /tmp/{TOKEN}/notes.md")),
        );
        ledger
            .record_event(
                &"run0001".parse().unwrap(),
                EventKind::GateResult,
                None,
                detail(json!({"findings": [{"message": TOKEN}]})),
            )
            .unwrap();
        for view in [
            crate::text::json::dump(&board(ledger, &now, |_| true).unwrap()),
            crate::text::json::dump(
                &run_detail(ledger, &"run0001".parse().unwrap(), &now, |_| true).unwrap(),
            ),
            crate::text::json::dump(&events_since(ledger, 0).unwrap()),
        ] {
            assert!(!view.contains(TOKEN));
            assert!(view.contains("[REDACTED]"));
        }
    }

    #[test]
    fn events_can_be_followed_from_the_board_page_by_page() {
        let fixture = home();
        let ledger = &fixture.ledger;
        ledger
            .create_run(&run("run0001", RunState::Intake))
            .unwrap();
        ledger
            .record_event(
                &"run0001".parse().unwrap(),
                EventKind::GateResult,
                None,
                empty_detail(),
            )
            .unwrap();
        let mut cursor = board(ledger, &now_at(T0), |_| true).unwrap().events_cursor;
        assert_eq!(events_since(ledger, cursor).unwrap().events_cursor, cursor);
        assert!(events_since(ledger, cursor).unwrap().events.is_empty());
        for number in 0..60 {
            ledger
                .record_event(
                    &"run0001".parse().unwrap(),
                    EventKind::GateResult,
                    None,
                    detail(json!({"number": number})),
                )
                .unwrap();
        }
        let mut seen = Vec::new();
        while !events_since(ledger, cursor).unwrap().events.is_empty() {
            let page = events_since(ledger, cursor).unwrap();
            for event in page.events {
                seen.push(event.detail["number"].as_i64().unwrap());
            }
            cursor = page.events_cursor;
        }
        assert_eq!(seen, (0..60).collect::<Vec<_>>());
    }

    #[test]
    fn a_pid_is_alive_until_its_process_ends() {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30"])
            .spawn()
            .unwrap();
        assert!(pid_alive(child.id()));
        let _ = child.kill();
        let _ = child.wait();
        assert!(!pid_alive(child.id()));
        assert!(pid_alive(std::process::id()));
        assert!(pid_alive(1));
    }

    #[test]
    fn the_event_page_prints_created_at_before_detail() {
        let fixture = home();
        let ledger = &fixture.ledger;
        ledger
            .create_run(&run("run0001", RunState::Intake))
            .unwrap();
        ledger
            .record_event(
                &"run0001".parse().unwrap(),
                EventKind::GateResult,
                None,
                empty_detail(),
            )
            .unwrap();
        let page = events_since(ledger, 0).unwrap();
        let text = crate::text::json::dump(&page);
        let created = text.find("\"created_at\"").unwrap();
        let detail_at = text.find("\"detail\"").unwrap();
        assert!(created < detail_at, "{text}");
    }
}
