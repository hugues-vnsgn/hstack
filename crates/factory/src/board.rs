//! What a person or a chat sees of the runs, as values that become JSON.
//!
//! From `factory/board.py`. `hstack status --json` and `hstack mcp` print these, so the names and
//! the order of the fields are part of the interface. All text in them is free of secrets.

use serde::Serialize;

use crate::store::{Ledger, StoreError};
use crate::types::{
    AttemptRole, AttemptStatus, CommitId, DriverName, EffortLevel, EventRecord, PendingAction,
    ReviewKind, RunId, RunState, Slug, Timestamp, Verdict,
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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EventPage {
    /// Where the next page starts. The cursor that was given if there is no newer event.
    pub events_cursor: i64,
    pub events: Vec<EventRecord>,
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
    let _ = (ledger, now, alive);
    todo!()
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
    let _ = (ledger, run_id, now, alive);
    todo!()
}

/// At most [`EVENT_PAGE`] events of all runs after a cursor, the oldest first.
///
/// # Errors
///
/// If the ledger cannot be read.
pub fn events_since(ledger: &Ledger, cursor: i64) -> Result<EventPage, StoreError> {
    let _ = (ledger, cursor);
    todo!()
}
