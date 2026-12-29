use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, Params, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

use crate::os::fs::{FsError, temporary_folder, write_atomic};
use crate::store::json_import::{JsonRun, read_runs};
use crate::store::{Fault, StoreError, file, rows};
use crate::text::json::{dump, dump_pretty, python_text};
use crate::types::{
    AttemptLiveness, AttemptOutcome, AttemptRecord, AttemptRole, CommitId, Detail, EventKind,
    EventRecord, HstackHome, PendingAction, Playbook, PrDraft, Progress, RulesStamp, RunId,
    RunRecord, RunState, Step, Timestamp, Verdict, WorkerBeat, WorkerConfig,
};

const INSERT_RUN: &str = "\
    INSERT INTO runs (run_id, work_item_id, repo_id, spec_path, spec_sha256, base_branch, \
        base_sha, branch_name, clone_path, head_sha, builder_vendor, verifier_vendor, state, \
        block_reason, pending_action, fix_rounds_used, override_sha, pr_number, pr_url, \
        created_at, updated_at, allow_same_vendor_verifier, playbook, step, step_sha) \
    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, \
        ?19, ?20, ?21, ?22, ?23, ?24, ?25) \
    ON CONFLICT (run_id) DO NOTHING";
/// The columns that a run can change. The others stay as the run began.
const UPDATE_RUN: &str = "\
    UPDATE runs SET head_sha = ?2, state = ?3, block_reason = ?4, pending_action = ?5, \
        fix_rounds_used = ?6, override_sha = ?7, pr_number = ?8, pr_url = ?9, updated_at = ?10, \
        step = ?11, step_sha = ?12 \
    WHERE run_id = ?1";
const INSERT_ATTEMPT: &str = "\
    INSERT INTO attempts (attempt_id, run_id, role, driver, vendor, model, effort, head_sha, \
        status, verdict, cost_usd, duration_s, artifact_dir, started_at, finished_at, step, \
        hstack_version, rules_sha256) \
    VALUES ((SELECT COALESCE(MAX(attempt_id), 0) + 1 FROM attempts WHERE run_id = ?1), \
        ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17) \
    RETURNING attempt_id";
const FINISH_ATTEMPT: &str = "\
    UPDATE attempts SET head_sha = ?3, status = ?4, verdict = ?5, cost_usd = ?6, \
        duration_s = ?7, finished_at = ?8 \
    WHERE run_id = ?1 AND attempt_id = ?2";
const BEAT_ATTEMPT: &str = "\
    UPDATE attempts SET pid = ?3, heartbeat_at = ?4, last_activity = ?5 \
    WHERE run_id = ?1 AND attempt_id = ?2 AND status = 'running'";
const PASSING_VERDICT: &str = "\
    SELECT EXISTS (SELECT 1 FROM attempts WHERE run_id = ?1 AND head_sha = ?2 \
        AND role = 'verifier' AND status = 'done' AND verdict = 'PASS')";
const INSERT_EVENT: &str = "\
    INSERT INTO events (event_id, run_id, kind, head_sha, from_state, to_state, detail_json, \
        created_at) \
    VALUES ((SELECT COALESCE(MAX(event_id), 0) + 1 FROM events WHERE run_id = ?1), \
        ?1, ?2, ?3, ?4, ?5, ?6, ?7)";
const LAST_CURSOR: &str = "SELECT COALESCE(MAX(rowid), 0) FROM events";

fn select_runs(rest: &str) -> String {
    format!("SELECT {} FROM runs {rest}", rows::RUN_COLUMNS.join(", "))
}

fn select_attempts(columns: &[&str], rest: &str) -> String {
    format!("SELECT {} FROM attempts {rest}", columns.join(", "))
}

fn select_events(cursor: &str, rest: &str) -> String {
    let columns = rows::EVENT_COLUMNS.join(", ");
    format!("SELECT {cursor}{columns} FROM events {rest}")
}

/// `ledger.db` in the hStack home.
///
/// Each call opens the file for itself and ends with one whole transaction, so a kill at any moment
/// leaves the ledger as it was before the call or after it.
#[derive(Debug, Clone)]
pub struct Ledger {
    home: HstackHome,
    read_only: bool,
}

/// A step of a run to another state. A field that is `None` leaves the value of the run as it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    pub to: RunState,
    /// Refuses the step if the run is in another state by now.
    pub from: Option<RunState>,
    pub head_sha: Option<CommitId>,
    pub fix_rounds_used: Option<u64>,
    pub override_sha: Option<CommitId>,
    pub pr: Option<PrLink>,
    /// The build that follows the first step of the playbook, once that step is accepted.
    pub progress: Option<Progress>,
    /// What a gate said that led to this step. Its event comes right before that of the step, in the
    /// same write.
    pub gate: Option<GateResult>,
    /// Why the run stops there. It replaces the old reason, also if it is `None`.
    pub block_reason: Option<String>,
    /// What the event says beside the reason.
    pub detail: Detail,
}

impl Transition {
    /// A step that only changes the state and forgets why the run had stopped.
    pub fn to(to: RunState) -> Self {
        Self {
            to,
            from: None,
            head_sha: None,
            fix_rounds_used: None,
            override_sha: None,
            pr: None,
            progress: None,
            gate: None,
            block_reason: None,
            detail: Detail::new(),
        }
    }
}

/// A `gate_result` event and the commit that it is about.
#[derive(Debug, Clone, PartialEq)]
pub struct GateResult {
    pub head_sha: Option<CommitId>,
    pub detail: Detail,
}

/// The pull request of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrLink {
    pub number: u64,
    pub url: String,
}

/// A worker that is about to start.
#[derive(Debug, Clone, Copy)]
pub struct NewAttempt<'a> {
    pub run_id: &'a RunId,
    pub role: AttemptRole,
    pub worker: &'a WorkerConfig,
    /// The commit that a verifier judges. A builder has none yet.
    pub head_sha: Option<&'a CommitId>,
    pub artifact_dir: &'a Path,
    pub rules: &'a RulesStamp,
}

/// How a write to GitHub ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeOutputOutcome {
    Done,
    Failed,
}

/// The end of a pending action.
#[derive(Debug, Clone, PartialEq)]
pub struct SafeOutputEnd {
    pub outcome: SafeOutputOutcome,
    pub head_sha: Option<CommitId>,
    /// What the event says. The ledger adds the `action`.
    pub detail: Detail,
    /// `None` leaves the pull request of the run as it is.
    pub pr: Option<PrLink>,
    /// The state that follows, in the same transaction. `None` leaves the run where it is.
    pub then: Option<NextState>,
}

/// The state that a run gets when its pending action ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextState {
    pub to: RunState,
    pub block_reason: Option<String>,
}

impl Ledger {
    /// The ledger for a command that changes it. Touches no file yet.
    ///
    /// The first call upgrades a ledger of an older schema and keeps a copy of it.
    pub fn new(home: HstackHome) -> Self {
        Self {
            home,
            read_only: false,
        }
    }

    /// The ledger for a command that only looks. It makes no file and upgrades none.
    pub fn read_only(home: HstackHome) -> Self {
        Self {
            home,
            read_only: true,
        }
    }

    /// The ledger, with every run that a version before 0.2.0 kept in `runs/<run id>/status.json`.
    /// This is `open_store` of 0.3.1, which every command that works on a run calls first.
    ///
    /// # Errors
    ///
    /// If one of those files is damaged.
    pub fn open(home: HstackHome) -> Result<Self, StoreError> {
        let ledger = Self::new(home);
        let found = read_runs(&ledger.home)?;
        if !found.is_empty() {
            ledger.import(&found)?;
        }
        Ok(ledger)
    }

    pub fn home(&self) -> &HstackHome {
        &self.home
    }

    /// The file itself, for messages.
    pub fn path(&self) -> PathBuf {
        self.home.ledger()
    }

    /// Adds a run. Makes the ledger if there is none.
    ///
    /// # Errors
    ///
    /// [`StoreError::RunExists`].
    pub fn create_run(&self, run: &RunRecord) -> Result<(), StoreError> {
        let run_id = &run.run_id;
        rows::check_run(run, &format!("run {run_id}"))?;
        self.make_sure_it_exists()?;
        self.write(|db| {
            if insert_run(db, run)? {
                Ok(())
            } else {
                Err(StoreError::RunExists(run_id.clone()).into())
            }
        })
    }

    /// # Errors
    ///
    /// [`StoreError::NoRun`], also if there is no ledger. So do all calls that take a run id.
    pub fn run(&self, run_id: &RunId) -> Result<RunRecord, StoreError> {
        self.read_run(run_id, |_, run| Ok(run))
    }

    /// Every run, the newest first. None if there is no ledger.
    ///
    /// # Errors
    ///
    /// If the ledger cannot be read.
    pub fn runs(&self) -> Result<Vec<RunRecord>, StoreError> {
        if !file::exists(&self.path())? {
            return Ok(Vec::new());
        }
        let rest = "ORDER BY created_at DESC, run_id DESC";
        let found = self.read(|db| Ok(objects(db, &select_runs(rest), [])?))?;
        let mut runs: Vec<RunRecord> = found
            .into_iter()
            .map(|row| self.parse_run(row))
            .collect::<Result<_, _>>()?;
        // SQLite sorts the text, in which one moment can have several forms.
        runs.sort_by_cached_key(|run| Reverse((run.created_at.at(), run.run_id.clone())));
        Ok(runs)
    }

    /// Moves a run to another state, writes the event of it and gives the run as it is now.
    ///
    /// # Errors
    ///
    /// [`StoreError::Moved`] and [`StoreError::IllegalTransition`], and if the run is not where
    /// the first step of its playbook can end.
    pub fn transition(&self, run_id: &RunId, step: Transition) -> Result<RunRecord, StoreError> {
        self.change(run_id, |run, now| {
            if let Some(expected) = step.from
                && run.state != expected
            {
                return Err(StoreError::Moved {
                    run_id: run_id.clone(),
                    state: run.state,
                    expected,
                });
            }
            check_move(run, step.to, step.progress.as_ref(), step.fix_rounds_used)?;
            if let Some(sha) = step.head_sha {
                run.head_sha = Some(sha);
            }
            if let Some(rounds) = step.fix_rounds_used {
                run.fix_rounds_used = rounds;
            }
            if let Some(sha) = step.override_sha {
                run.override_sha = Some(sha);
            }
            if let Some(progress) = step.progress {
                run.progress = Some(progress);
            }
            set_pr(run, step.pr);
            let next = NextState {
                to: step.to,
                block_reason: step.block_reason,
            };
            let gate = step.gate.map(|gate| NewEvent {
                kind: EventKind::GateResult,
                head_sha: gate.head_sha,
                from: None,
                to: None,
                detail: gate.detail,
            });
            let moved = move_run(run, next, step.detail, now);
            Ok(gate.into_iter().chain([moved]).collect())
        })
    }

    /// Adds an attempt that runs from now on. The ledger gives it its number, and a builder the step
    /// in which the run is. A run that follows no playbook is only built.
    ///
    /// # Errors
    ///
    /// If the vendor of the worker is not the one that the run began with.
    pub fn start_attempt(&self, attempt: &NewAttempt<'_>) -> Result<AttemptRecord, StoreError> {
        let place = format!("new attempt of run {}", attempt.run_id);
        let Some(artifact_dir) = attempt.artifact_dir.to_str() else {
            return Err(StoreError::Refused(format!(
                "{place}.artifact_dir must be UTF-8 text"
            )));
        };
        let mut started = AttemptRecord {
            attempt_id: 0,
            run_id: attempt.run_id.clone(),
            role: attempt.role,
            driver: attempt.worker.driver(),
            vendor: attempt.worker.model().vendor(),
            model: attempt.worker.model().to_string(),
            effort: attempt.worker.effort(),
            head_sha: attempt.head_sha.cloned(),
            artifact_dir: artifact_dir.to_owned(),
            started_at: Timestamp::now(),
            outcome: None,
            step: None,
            rules: Some(attempt.rules.clone()),
        };
        self.write_run(attempt.run_id, |db, run| {
            if attempt.role == AttemptRole::Builder {
                let step = run.progress.as_ref().map(Progress::step);
                started.step = Some(step.unwrap_or(Step::Build));
            }
            rows::check_attempt(&started, &run, &place)?;
            started.attempt_id = insert_attempt(db, &started)?;
            Ok(started)
        })
    }

    /// Writes how an attempt ended. `head_sha` is what a builder committed or a verifier judged.
    ///
    /// # Errors
    ///
    /// If it has ended before, and if a second verdict on one commit would exist.
    pub fn finish_attempt(
        &self,
        run_id: &RunId,
        attempt_id: u64,
        head_sha: Option<&CommitId>,
        outcome: AttemptOutcome,
    ) -> Result<AttemptRecord, StoreError> {
        self.write_run(run_id, |db, run| {
            let known = select_attempts(
                &rows::ATTEMPT_COLUMNS,
                "WHERE run_id = ?1 AND attempt_id = ?2",
            );
            let number = i64::try_from(attempt_id).ok();
            let row = objects(db, &known, params![run_id.as_str(), number])?.pop();
            let Some(row) = row else {
                let run_id = run_id.clone();
                return Err(StoreError::NoAttempt { run_id, attempt_id }.into());
            };
            let mut attempt = self.parse_attempt(row, &run)?;
            if attempt.outcome.is_some() {
                return Err(StoreError::Refused(format!(
                    "attempt {attempt_id} of run {run_id} already finished as {}",
                    attempt.status()
                ))
                .into());
            }
            attempt.head_sha = head_sha.cloned();
            attempt.outcome = Some(outcome.clone());
            let place = format!("attempt {attempt_id} of run {run_id}");
            rows::check_attempt(&attempt, &run, &place)?;
            db.execute(
                FINISH_ATTEMPT,
                params![
                    run_id.as_str(),
                    number,
                    head_sha.map(CommitId::as_str),
                    outcome.status.as_str(),
                    outcome.verdict.map(Verdict::as_str),
                    outcome.cost_usd,
                    outcome.duration_s,
                    outcome.finished_at.as_str(),
                ],
            )?;
            Ok(attempt)
        })
    }

    /// Writes a sign of life of a running attempt. Does nothing once it has ended.
    ///
    /// # Errors
    ///
    /// If the ledger cannot be written. The worker goes on, so the caller ignores this.
    pub fn beat_attempt(
        &self,
        run_id: &RunId,
        attempt_id: u64,
        beat: &WorkerBeat,
    ) -> Result<(), StoreError> {
        self.write_run(run_id, |db, _| {
            db.execute(
                BEAT_ATTEMPT,
                params![
                    run_id.as_str(),
                    i64::try_from(attempt_id).ok(),
                    beat.pid,
                    Timestamp::now().as_str(),
                    beat.last_activity,
                ],
            )?;
            Ok(())
        })
    }

    /// The attempts of a run, the first one first.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`].
    pub fn attempts(&self, run_id: &RunId) -> Result<Vec<AttemptRecord>, StoreError> {
        let all = select_attempts(
            &rows::ATTEMPT_COLUMNS,
            "WHERE run_id = ?1 ORDER BY attempt_id",
        );
        self.read_run(run_id, |db, run| {
            let found = objects(db, &all, [run_id.as_str()])?;
            let attempts = found.into_iter().map(|row| self.parse_attempt(row, &run));
            Ok(attempts.collect::<Result<_, _>>()?)
        })
    }

    /// The last sign of life of each attempt, by its number.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`].
    pub fn liveness(&self, run_id: &RunId) -> Result<BTreeMap<u64, AttemptLiveness>, StoreError> {
        let all = select_attempts(
            &rows::LIVENESS_COLUMNS,
            "WHERE run_id = ?1 ORDER BY attempt_id",
        );
        self.read_run(run_id, |db, run| {
            let found = objects(db, &all, [run_id.as_str()])?;
            let seen = found.into_iter().map(|row| {
                let place = self.place("attempt", &row["attempt_id"], &run.run_id);
                rows::parse_liveness(row.into(), &place)
            });
            Ok(seen.collect::<Result<_, _>>()?)
        })
    }

    /// Whether a verifier that was done gave this commit a PASS.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`].
    pub fn has_passing_verdict(
        &self,
        run_id: &RunId,
        head_sha: &CommitId,
    ) -> Result<bool, StoreError> {
        self.read_run(run_id, |db, _| {
            let given = [run_id.as_str(), head_sha.as_str()];
            Ok(db.query_row(PASSING_VERDICT, given, |row| row.get(0))?)
        })
    }

    /// Adds an event that changes nothing else about the run.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`].
    pub fn record_event(
        &self,
        run_id: &RunId,
        kind: EventKind,
        head_sha: Option<&CommitId>,
        detail: Detail,
    ) -> Result<(), StoreError> {
        self.change(run_id, |_, _| {
            Ok(vec![NewEvent {
                kind,
                head_sha: head_sha.cloned(),
                from: None,
                to: None,
                detail,
            }])
        })
        .map(|_| ())
    }

    /// The events of a run, the first one first.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`].
    pub fn events(&self, run_id: &RunId) -> Result<Vec<EventRecord>, StoreError> {
        let all = select_events("", "WHERE run_id = ?1 ORDER BY event_id");
        self.read_run(run_id, |db, _| {
            let found = objects(db, &all, [run_id.as_str()])?;
            let events = (1..).zip(found).map(|(number, row)| {
                let place = self.place("event", &number, run_id);
                let event = rows::parse_event_row(row, &place)?;
                rows::check_event(&event, number, run_id, &place)?;
                Ok(event)
            });
            Ok(events.collect::<Result<_, StoreError>>()?)
        })
    }

    /// Notes a write to GitHub before it begins. The ledger adds the `action` to the event.
    ///
    /// # Errors
    ///
    /// [`StoreError::Pending`] if another one has not ended.
    pub fn set_pending_action(
        &self,
        run_id: &RunId,
        action: PendingAction,
        head_sha: &CommitId,
        detail: Detail,
    ) -> Result<RunRecord, StoreError> {
        self.change(run_id, |run, now| {
            if let Some(action) = run.pending_action {
                let run_id = run_id.clone();
                return Err(StoreError::Pending { run_id, action });
            }
            run.pending_action = Some(action);
            run.updated_at = now.clone();
            Ok(vec![NewEvent {
                kind: EventKind::SafeOutputIntent,
                head_sha: Some(head_sha.clone()),
                from: None,
                to: None,
                detail: with_action(detail, action),
            }])
        })
    }

    /// Notes how the pending write ended, and moves the run if that follows from it.
    ///
    /// # Errors
    ///
    /// [`StoreError::NothingPending`] and [`StoreError::IllegalTransition`].
    pub fn clear_pending_action(
        &self,
        run_id: &RunId,
        end: SafeOutputEnd,
    ) -> Result<RunRecord, StoreError> {
        self.change(run_id, |run, now| {
            let Some(action) = run.pending_action.take() else {
                return Err(StoreError::NothingPending(run_id.clone()));
            };
            set_pr(run, end.pr);
            run.updated_at = now.clone();
            let mut events = vec![NewEvent {
                kind: match end.outcome {
                    SafeOutputOutcome::Done => EventKind::SafeOutputDone,
                    SafeOutputOutcome::Failed => EventKind::SafeOutputFailed,
                },
                head_sha: end.head_sha,
                from: None,
                to: None,
                detail: with_action(end.detail, action),
            }];
            if let Some(next) = end.then {
                check_move(run, next.to, None, None)?;
                events.push(move_run(run, next, Detail::new(), now));
            }
            Ok(events)
        })
    }

    /// Writes the title and text for the pull request to `runs/<run id>/pr-draft.json`.
    ///
    /// # Errors
    ///
    /// As [`Ledger::run`], and if the file cannot be written.
    pub fn save_pr_draft(&self, run_id: &RunId, draft: &PrDraft) -> Result<(), StoreError> {
        self.refuse_read_only()?;
        self.run(run_id)?;
        let path = self.draft_file(run_id)?;
        let failed = |source| StoreError::File {
            task: format!("cannot write {}", path.display()),
            source,
        };
        let folder = self.home.run(run_id);
        fs::create_dir_all(&folder).map_err(|source| failed(FsError::new(&folder, source)))?;
        let text = dump_pretty(&json!({"title": draft.title(), "body": draft.body()})) + "\n";
        write_atomic(&path, text.as_bytes()).map_err(failed)
    }

    /// # Errors
    ///
    /// As [`Ledger::run`], and if the file is missing or damaged.
    pub fn load_pr_draft(&self, run_id: &RunId) -> Result<PrDraft, StoreError> {
        self.run(run_id)?;
        let path = self.draft_file(run_id)?;
        let place = path.display();
        let raw = file::read_json(&path, &format!("PR draft for run {run_id}"))?;
        let mut parts = rows::object_in(raw, &place.to_string())?;
        let mut keys: Vec<String> = parts.keys().cloned().collect();
        let (title, body) = (parts.remove("title"), parts.remove("body"));
        let (Some(title), Some(body), true) = (title, body, parts.is_empty()) else {
            keys.sort();
            return Err(StoreError::Refused(format!(
                "{place}: keys are {}, expected title and body",
                python_text(&json!(keys))
            )));
        };
        let (Value::String(title), Value::String(body)) = (title, body) else {
            return Err(StoreError::Refused(format!(
                "{place}: title and body must be strings"
            )));
        };
        PrDraft::new(title, body)
            .map_err(|problem| StoreError::Refused(format!("PR draft for run {run_id} {problem}")))
    }

    /// The cursor of the newest event of all runs, or 0. See [`Ledger::events_since`].
    ///
    /// # Errors
    ///
    /// If the ledger cannot be read.
    pub fn last_event_cursor(&self) -> Result<i64, StoreError> {
        if !file::exists(&self.path())? {
            return Ok(0);
        }
        self.read(|db| Ok(db.query_row(LAST_CURSOR, [], |row| row.get(0))?))
    }

    /// At most `limit` events of all runs that came after `cursor`, each with its own cursor.
    ///
    /// # Errors
    ///
    /// If the ledger cannot be read.
    pub fn events_since(
        &self,
        cursor: i64,
        limit: usize,
    ) -> Result<Vec<(i64, EventRecord)>, StoreError> {
        if !file::exists(&self.path())? {
            return Ok(Vec::new());
        }
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let next = select_events("rowid, ", "WHERE rowid > ?1 ORDER BY rowid LIMIT ?2");
        let found = self.read(|db| Ok(objects(db, &next, [cursor, limit])?))?;
        let events = found.into_iter().map(|mut row| {
            let cursor = row.remove("rowid").and_then(|rowid| rowid.as_i64());
            let cursor = cursor.expect("SQLite gives each row a rowid");
            let run_id = python_text(&row["run_id"]);
            let place = self.place("event", &row["event_id"], &run_id);
            let event = rows::parse_event_row(row, &place)?;
            Ok((cursor, event))
        });
        events.collect()
    }

    /// The journal mode of the ledger and whether it checks foreign keys. Without a ledger it tries
    /// both on a new one that it deletes again. `hstack doctor` shows the answer.
    ///
    /// # Errors
    ///
    /// If the ledger is damaged, and if SQLite cannot make one here.
    pub fn check_health(&self) -> Result<(String, bool), StoreError> {
        let modes = |db: &Connection| {
            let mode = db.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
            let checks_keys = db.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
            Ok((mode, checks_keys))
        };
        if file::exists(&self.path())? {
            return self.read(modes);
        }
        let home = self.home.root();
        let failed = |source| StoreError::File {
            task: format!("cannot verify ledger under {}", home.display()),
            source: FsError::new(home, source),
        };
        let mut folder = tempfile::Builder::new();
        folder.prefix(".ledger-check-");
        let place = if home.is_dir() {
            Some(home.to_owned())
        } else {
            temporary_folder()
        };
        let folder = place
            .ok_or_else(|| ErrorKind::NotFound.into())
            .and_then(|place| folder.tempdir_in(place))
            .map_err(failed)?;
        let probe = Self::new(HstackHome::new(folder.path().to_owned()));
        probe.make_sure_it_exists()?;
        let found = probe.read(modes)?;
        folder.close().map_err(failed)?;
        Ok(found)
    }

    fn refuse_read_only(&self) -> Result<(), StoreError> {
        if self.read_only {
            let ledger = self.path();
            return Err(StoreError::Refused(format!(
                "ledger {} is open read-only",
                ledger.display()
            )));
        }
        Ok(())
    }

    fn make_sure_it_exists(&self) -> Result<(), StoreError> {
        self.refuse_read_only()?;
        if file::exists(&self.path())? {
            Ok(())
        } else {
            file::create(&self.path())
        }
    }

    /// Opens the ledger, which must exist, for `work`.
    fn read<T>(&self, work: impl FnOnce(&Connection) -> Result<T, Fault>) -> Result<T, StoreError> {
        let ledger = self.path();
        let db = file::connect(&ledger, self.read_only)?;
        work(&db).map_err(|fault| fault.in_ledger(&ledger))
    }

    /// Opens the ledger, which must exist, and keeps all that `work` writes or nothing of it.
    fn write<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, Fault>,
    ) -> Result<T, StoreError> {
        self.refuse_read_only()?;
        self.read(|db| {
            // It takes the write lock before the first read, so no other writer comes in between.
            let change = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
            let done = work(&change)?;
            change.commit()?;
            Ok(done)
        })
    }

    fn read_run<T>(
        &self,
        run_id: &RunId,
        work: impl FnOnce(&Connection, RunRecord) -> Result<T, Fault>,
    ) -> Result<T, StoreError> {
        self.refuse_missing_ledger(run_id)?;
        self.read(|db| work(db, self.find(db, run_id)?))
    }

    fn write_run<T>(
        &self,
        run_id: &RunId,
        work: impl FnOnce(&Connection, RunRecord) -> Result<T, Fault>,
    ) -> Result<T, StoreError> {
        self.refuse_missing_ledger(run_id)?;
        self.write(|db| work(db, self.find(db, run_id)?))
    }

    fn no_run(&self, run_id: &RunId) -> StoreError {
        StoreError::NoRun {
            run_id: run_id.clone(),
            ledger: self.path(),
        }
    }

    fn refuse_missing_ledger(&self, run_id: &RunId) -> Result<(), StoreError> {
        if file::exists(&self.path())? {
            Ok(())
        } else {
            Err(self.no_run(run_id))
        }
    }

    fn find(&self, db: &Connection, run_id: &RunId) -> Result<RunRecord, Fault> {
        let found = objects(db, &select_runs("WHERE run_id = ?1"), [run_id.as_str()])?.pop();
        let row = found.ok_or_else(|| self.no_run(run_id))?;
        Ok(self.parse_run(row)?)
    }

    /// Changes a run as `work` says and adds the events of it, all with the same time.
    fn change(
        &self,
        run_id: &RunId,
        work: impl FnOnce(&mut RunRecord, &Timestamp) -> Result<Vec<NewEvent>, StoreError>,
    ) -> Result<RunRecord, StoreError> {
        self.write_run(run_id, |db, before| {
            let now = Timestamp::now();
            let mut after = before.clone();
            let events = work(&mut after, &now)?;
            if after != before {
                rows::check_run(&after, &format!("run {run_id}"))?;
                update_run(db, &after)?;
            }
            for event in events {
                insert_event(db, run_id, &event, &now)?;
            }
            Ok(after)
        })
    }

    /// Adds the runs that the ledger does not have. It leaves the others as they are.
    fn import(&self, found: &[JsonRun]) -> Result<(), StoreError> {
        self.make_sure_it_exists()?;
        self.write(|db| {
            for JsonRun {
                run,
                attempts,
                events,
            } in found
            {
                if !insert_run(db, run)? {
                    continue;
                }
                for attempt in attempts {
                    insert_attempt(db, attempt)?;
                }
                for event in events {
                    let new = NewEvent {
                        kind: event.kind,
                        head_sha: event.head_sha.clone(),
                        from: event.from_state,
                        to: event.to_state,
                        detail: event.detail.clone(),
                    };
                    insert_event(db, &run.run_id, &new, &event.created_at)?;
                }
            }
            Ok(())
        })
    }

    /// The draft of a run, after a look for a link in its path that would lead elsewhere.
    fn draft_file(&self, run_id: &RunId) -> Result<PathBuf, StoreError> {
        let folder = self.home.run(run_id);
        let path = folder.join("pr-draft.json");
        for part in [&self.home.runs(), &folder, &path] {
            file::refuse_link(part)?;
        }
        Ok(path)
    }

    /// Where a row stands, for messages.
    fn place(&self, kind: &str, number: &impl Display, run_id: &impl Display) -> String {
        format!("{}: {kind} {number} of run {run_id}", self.path().display())
    }

    fn parse_run(&self, row: Detail) -> Result<RunRecord, StoreError> {
        let run_id = python_text(&row["run_id"]);
        let place = format!("{}: run {run_id}", self.path().display());
        rows::parse_run(row.into(), &rows::RUN_COLUMNS, &place)
    }

    fn parse_attempt(&self, row: Detail, run: &RunRecord) -> Result<AttemptRecord, StoreError> {
        let place = self.place("attempt", &row["attempt_id"], &run.run_id);
        rows::parse_attempt(row.into(), &rows::ATTEMPT_COLUMNS, run, &place)
    }
}

/// An event before the ledger gives it its number.
struct NewEvent {
    kind: EventKind,
    head_sha: Option<CommitId>,
    from: Option<RunState>,
    to: Option<RunState>,
    detail: Detail,
}

/// Refuses a step that the run cannot take from where it is. `progress` and `rounds` are what the
/// step gives the run beside the state.
fn check_move(
    run: &RunRecord,
    to: RunState,
    progress: Option<&Progress>,
    rounds: Option<u64>,
) -> Result<(), StoreError> {
    let from = run.state;
    if let Some(next) = progress {
        let is_accepted = run.progress == Some(Progress::First(next.playbook()))
            && match next {
                Progress::First(_) => false,
                Progress::BuildFeature => from == RunState::Executing,
                Progress::BuildBugFix { .. } | Progress::BuildRefactoring { .. } => {
                    from == RunState::Tier1Checking
                }
            };
        if is_accepted && to == RunState::Executing {
            return Ok(());
        }
        return Err(StoreError::Refused(format!(
            "run {} is {}, so it cannot go to {}",
            run.run_id,
            place_in_playbook(from, run.progress.as_ref()),
            place_in_playbook(to, progress)
        )));
    }
    let is_next_round = rounds == Some(run.fix_rounds_used + 1);
    let is_allowed = match run.progress {
        // hStack kept nothing of what the worker of this round did.
        _ if (from, to) == (RunState::Executing, RunState::Executing) => is_next_round,
        Some(Progress::First(playbook)) => {
            can_move_in_first_step(playbook, from, to, is_next_round)
        }
        _ => from.can_move_to(to),
    };
    if is_allowed {
        Ok(())
    } else {
        let run_id = run.run_id.clone();
        Err(StoreError::IllegalTransition { run_id, from, to })
    }
}

/// The moves of a run that stays in its first step. That step can only fail, so it leads to its own
/// next round or to an end. [`check_move`] knows the way to the build.
fn can_move_in_first_step(
    playbook: Playbook,
    from: RunState,
    to: RunState,
    is_next_round: bool,
) -> bool {
    use RunState::{
        BaselineChecking, BlockedBuilderQuota, BlockedCircuitBreaker, DiffGate, Executing, Merged,
        PrOpened, Tier1Checking, Tier3Reviewing, Verified,
    };
    let makes_a_commit = match playbook {
        Playbook::Feature => false,
        Playbook::BugFix | Playbook::Refactoring => true,
    };
    match (from, to) {
        (BaselineChecking | BlockedBuilderQuota, Executing) => true,
        (DiffGate | Tier1Checking, Executing) => makes_a_commit && is_next_round,
        (_, Executing) => false,
        (_, Tier3Reviewing | Verified | PrOpened | Merged) => false,
        (_, DiffGate | Tier1Checking) => makes_a_commit && from.can_move_to(to),
        // The commit does more than add tests, and no fix round is left.
        (DiffGate, BlockedCircuitBreaker) => makes_a_commit,
        _ => from.can_move_to(to),
    }
}

fn place_in_playbook(state: RunState, progress: Option<&Progress>) -> String {
    match progress {
        Some(at) => format!("{state} in step {} of {}", at.step(), at.playbook()),
        None => state.to_string(),
    }
}

/// Moves a run to a state that [`check_move`] allows, and gives the event of it.
fn move_run(run: &mut RunRecord, next: NextState, mut detail: Detail, now: &Timestamp) -> NewEvent {
    let (from, to) = (run.state, next.to);
    if let Some(reason) = next.block_reason.as_ref().filter(|text| !text.is_empty()) {
        detail.insert("reason".to_owned(), reason.as_str().into());
    }
    run.state = to;
    run.block_reason = next.block_reason;
    run.updated_at = now.clone();
    NewEvent {
        kind: EventKind::Transition,
        head_sha: run.head_sha.clone(),
        from: Some(from),
        to: Some(to),
        detail,
    }
}

fn set_pr(run: &mut RunRecord, pr: Option<PrLink>) {
    if let Some(pr) = pr {
        run.pr_number = Some(pr.number);
        run.pr_url = Some(pr.url);
    }
}

fn with_action(mut detail: Detail, action: PendingAction) -> Detail {
    detail.insert("action".to_owned(), action.as_str().into());
    detail
}

/// Every row that a query finds, as an object with a key for each column.
fn objects(db: &Connection, sql: &str, given: impl Params) -> rusqlite::Result<Vec<Detail>> {
    db.prepare(sql)?.query_map(given, rows::object)?.collect()
}

/// SQLite has no number above `i64::MAX`.
fn whole(number: u64) -> Result<i64, StoreError> {
    i64::try_from(number)
        .map_err(|_| StoreError::Refused(format!("{number} is too large for the ledger")))
}

fn step_of(run: &RunRecord) -> Option<&'static str> {
    run.progress.as_ref().map(|at| at.step().as_str())
}

fn step_sha_of(run: &RunRecord) -> Option<&str> {
    run.progress.as_ref()?.step_sha().map(CommitId::as_str)
}

/// Says whether the run is new. The one that the ledger has stays as it is.
fn insert_run(db: &Connection, run: &RunRecord) -> Result<bool, Fault> {
    let added = db.execute(
        INSERT_RUN,
        params![
            run.run_id.as_str(),
            run.work_item_id.as_str(),
            run.repo_id.as_str(),
            run.spec_path,
            run.spec_sha256,
            run.base_branch,
            run.base_sha.as_str(),
            run.branch_name,
            run.clone_path,
            run.head_sha.as_ref().map(CommitId::as_str),
            run.builder_vendor.as_str(),
            run.verifier_vendor.as_str(),
            run.state.as_str(),
            run.block_reason,
            run.pending_action.map(PendingAction::as_str),
            whole(run.fix_rounds_used)?,
            run.override_sha.as_ref().map(CommitId::as_str),
            run.pr_number.map(whole).transpose()?,
            run.pr_url,
            run.created_at.as_str(),
            run.updated_at.as_str(),
            run.allow_same_vendor_verifier,
            run.progress.as_ref().map(|at| at.playbook().as_str()),
            step_of(run),
            step_sha_of(run),
        ],
    )?;
    Ok(added == 1)
}

fn update_run(db: &Connection, run: &RunRecord) -> Result<(), Fault> {
    db.execute(
        UPDATE_RUN,
        params![
            run.run_id.as_str(),
            run.head_sha.as_ref().map(CommitId::as_str),
            run.state.as_str(),
            run.block_reason,
            run.pending_action.map(PendingAction::as_str),
            whole(run.fix_rounds_used)?,
            run.override_sha.as_ref().map(CommitId::as_str),
            run.pr_number.map(whole).transpose()?,
            run.pr_url,
            run.updated_at.as_str(),
            step_of(run),
            step_sha_of(run),
        ],
    )?;
    Ok(())
}

/// Gives the number of the new attempt, which is the next one of its run.
fn insert_attempt(db: &Connection, attempt: &AttemptRecord) -> Result<u64, Fault> {
    let (end, rules) = (attempt.outcome.as_ref(), attempt.rules.as_ref());
    let number: i64 = db.query_row(
        INSERT_ATTEMPT,
        params![
            attempt.run_id.as_str(),
            attempt.role.as_str(),
            attempt.driver.as_str(),
            attempt.vendor.as_str(),
            attempt.model,
            attempt.effort.as_str(),
            attempt.head_sha.as_ref().map(CommitId::as_str),
            attempt.status().as_str(),
            attempt.verdict().map(Verdict::as_str),
            end.and_then(|end| end.cost_usd),
            end.and_then(|end| end.duration_s),
            attempt.artifact_dir,
            attempt.started_at.as_str(),
            end.map(|end| end.finished_at.as_str()),
            attempt.step.map(Step::as_str),
            rules.map(|rules| rules.hstack_version.as_str()),
            rules.map(|rules| rules.rules_sha256.as_str()),
        ],
        |row| row.get(0),
    )?;
    Ok(number.unsigned_abs())
}

/// Adds an event with the next number of its run.
fn insert_event(
    db: &Connection,
    run_id: &RunId,
    event: &NewEvent,
    at: &Timestamp,
) -> rusqlite::Result<()> {
    db.execute(
        INSERT_EVENT,
        params![
            run_id.as_str(),
            event.kind.as_str(),
            event.head_sha.as_ref().map(CommitId::as_str),
            event.from.map(RunState::as_str),
            event.to.map(RunState::as_str),
            dump(&event.detail),
            at.as_str(),
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
