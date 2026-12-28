//! Homes, runs and workers for the tests of this module, the same as in `tests/test_store.py`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use rusqlite::Connection;
use rusqlite::types::Value as SqlValue;
use serde_json::Value;
use tempfile::TempDir;

use crate::os::testing::python;
use crate::pystr;
use crate::store::{Ledger, NewAttempt, StoreError, schema};
use crate::types::{
    AttemptOutcome, AttemptRecord, AttemptRole, CommitId, DriverName, EffortLevel, EndStatus,
    EventRecord, HstackHome, RunId, RunRecord, RunState, Vendor, Verdict, WorkerConfig,
};

pub(super) const T0: &str = "2026-12-18T10:00:00.000000+00:00";
pub(super) const T1: &str = "2026-12-18T10:05:00.000000+00:00";

/// An hStack home that does not exist yet, in a folder that goes with the first value.
pub(super) fn new_home() -> (TempDir, HstackHome) {
    let folder = tempfile::tempdir().unwrap();
    let home = HstackHome::new(folder.path().join("home"));
    (folder, home)
}

/// A ledger with the run `run0001`.
pub(super) fn ledger_with(run: &RunRecord) -> (TempDir, Ledger) {
    let (folder, home) = new_home();
    let ledger = Ledger::new(home);
    ledger.create_run(run).unwrap();
    (folder, ledger)
}

pub(super) fn id(text: &str) -> RunId {
    text.parse().unwrap()
}

/// The commit whose name is this digit 40 times.
pub(super) fn sha(digit: &str) -> CommitId {
    digit.repeat(40).parse().unwrap()
}

pub(super) fn a_run(run_id: &str) -> RunRecord {
    RunRecord {
        run_id: id(run_id),
        work_item_id: "wi-1".parse().unwrap(),
        repo_id: "widgets".parse().unwrap(),
        spec_path: "/specs/wi-1.md".to_owned(),
        spec_sha256: "c".repeat(64),
        base_branch: "main".to_owned(),
        base_sha: sha("a"),
        branch_name: format!("hstack/wi-1-{run_id}"),
        clone_path: format!("/home/.hstack/work/{run_id}"),
        head_sha: None,
        builder_vendor: Vendor::Anthropic,
        verifier_vendor: Vendor::Google,
        state: RunState::Intake,
        block_reason: None,
        pending_action: None,
        fix_rounds_used: 0,
        override_sha: None,
        pr_number: None,
        pr_url: None,
        created_at: T0.parse().unwrap(),
        updated_at: T0.parse().unwrap(),
        allow_same_vendor_verifier: false,
    }
}

/// A run in a state that has a commit.
pub(super) fn a_run_at(state: RunState) -> RunRecord {
    RunRecord {
        state,
        head_sha: Some(sha("b")),
        ..a_run("run0001")
    }
}

pub(super) fn worker(role: AttemptRole, driver: DriverName, model: &str) -> WorkerConfig {
    WorkerConfig::new(role, driver, model, EffortLevel::High).unwrap()
}

/// Starts Claude as the builder or Gemini as the verifier of a run.
pub(super) fn start(
    ledger: &Ledger,
    run_id: &str,
    role: AttemptRole,
) -> Result<AttemptRecord, StoreError> {
    let judged = sha("b");
    let (worker, head_sha) = match role {
        AttemptRole::Builder => (worker(role, DriverName::Claude, "claude-opus-5-5"), None),
        AttemptRole::Verifier => (
            worker(role, DriverName::Agy, "gemini-4-neon"),
            Some(&judged),
        ),
    };
    ledger.start_attempt(&NewAttempt {
        run_id: &id(run_id),
        role,
        worker: &worker,
        head_sha,
        artifact_dir: Path::new("/runs/attempts/1"),
    })
}

pub(super) fn ended(status: EndStatus, verdict: Option<Verdict>) -> AttemptOutcome {
    AttemptOutcome {
        status,
        verdict,
        cost_usd: Some(0.25),
        duration_s: Some(12.5),
        finished_at: T1.parse().unwrap(),
    }
}

/// Everything that the ledger says about a run.
pub(super) fn view(
    ledger: &Ledger,
    run_id: &str,
) -> (RunRecord, Vec<AttemptRecord>, Vec<EventRecord>) {
    let run_id = id(run_id);
    (
        ledger.run(&run_id).unwrap(),
        ledger.attempts(&run_id).unwrap(),
        ledger.events(&run_id).unwrap(),
    )
}

/// The ledger as SQLite sees it, without the checks of hStack.
pub(super) fn raw(ledger: &Path) -> Connection {
    let db = Connection::open(ledger).unwrap();
    db.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    db
}

/// Every file below a folder, by its path in there, with its bytes.
pub(super) fn files_in(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut left = vec![folder.to_owned()];
    while let Some(at) = left.pop() {
        for entry in fs::read_dir(at).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                left.push(path);
            } else {
                let name = path.strip_prefix(folder).unwrap().to_owned();
                found.insert(name, fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// Every row of the three tables with its rowid. The first cell names the table.
pub(super) fn all_rows(ledger: &Path) -> Vec<Vec<SqlValue>> {
    rows_of(&raw(ledger))
}

pub(super) fn rows_of(db: &Connection) -> Vec<Vec<SqlValue>> {
    let mut rows = Vec::new();
    for table in ["runs", "attempts", "events"] {
        let sql = format!("SELECT '{table}', rowid, * FROM {table} ORDER BY rowid");
        let mut query = db.prepare(&sql).unwrap();
        let count = query.column_count();
        let found = query.query_map([], |row| (0..count).map(|at| row.get(at)).collect());
        rows.extend(found.unwrap().map(Result::unwrap));
    }
    rows
}

/// A Python program with the `factory` of 0.3.1 that works beside the test.
pub(super) struct Peer {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Peer {
    pub(super) fn start() -> Self {
        let mut child = python(
            "
import json, logging, os, signal, sys
from dataclasses import asdict, replace
from pathlib import Path
from factory.store import *
from factory.types import *
logging.disable()
for line in sys.stdin:
    try:
        scope = dict(globals(), result=None)
        exec(json.loads(line), scope)
        answer = {'result': scope['result']}
    except StoreError as error:
        answer = {'error': str(error)}
    print(json.dumps(answer), flush=True)
",
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut peer = Self {
            child,
            input,
            output,
        };
        peer.ask("").unwrap();
        peer
    }

    /// Lets it run some code and goes on at once.
    pub(super) fn tell(&mut self, code: &str) {
        writeln!(self.input, "{}", serde_json::json!(code)).unwrap();
        self.input.flush().unwrap();
    }

    /// What the code left in `result`, or the text of its `StoreError`.
    pub(super) fn answer(&mut self) -> Result<Value, String> {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let mut answer: Value = serde_json::from_str(&line).expect("the code ends well");
        match answer["error"].take() {
            Value::String(error) => Err(error),
            _ => Ok(answer["result"].take()),
        }
    }

    pub(super) fn ask(&mut self, code: &str) -> Result<Value, String> {
        self.tell(code);
        self.answer()
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A path as Python code.
pub(super) fn code(path: &Path) -> String {
    format!("Path({})", pystr::repr(path.to_str().unwrap()))
}

/// Makes a ledger of an older schema with one run, two attempts and an event, as
/// `_create_old_ledger` of `tests/test_store.py` does.
pub(super) fn make_old_ledger(home: &HstackHome, version: i64) {
    fs::create_dir_all(home.root()).unwrap();
    let db = raw(&home.ledger());
    db.execute_batch("PRAGMA journal_mode = WAL").unwrap();
    for statement in schema::statements(version).unwrap() {
        db.execute_batch(statement).unwrap();
    }
    db.pragma_update(None, "user_version", version).unwrap();
    let (base, head, spec) = ("a".repeat(40), "b".repeat(40), "c".repeat(64));
    db.execute_batch(&format!(
        "INSERT INTO runs (run_id, work_item_id, repo_id, spec_path, spec_sha256, base_branch,
            base_sha, branch_name, clone_path, builder_vendor, verifier_vendor, state,
            fix_rounds_used, created_at, updated_at)
         VALUES ('run0001', 'wi-1', 'widgets', '/specs/wi-1.md', '{spec}', 'main', '{base}',
            'hstack/wi-1-run0001', '/home/.hstack/work/run0001', 'anthropic', 'google', 'INTAKE',
            0, '{T0}', '{T0}');
         INSERT INTO attempts (attempt_id, run_id, role, driver, vendor, model, effort, head_sha,
            status, verdict, cost_usd, duration_s, artifact_dir, started_at, finished_at)
         VALUES (1, 'run0001', 'builder', 'claude', 'anthropic', 'claude-opus-5-5', 'high',
            '{head}', 'done', NULL, 0.25, 12.5, '/runs/1', '{T0}', '{T1}'),
            (2, 'run0001', 'verifier', 'agy', 'google', 'gemini-4-neon', 'high',
            '{head}', 'done', 'PASS', NULL, 12.5, '/runs/2', '{T0}', '{T1}');
         INSERT INTO events VALUES
            (1, 'run0001', 'gate_result', NULL, NULL, NULL, '{{\"path\": \"a\\udcff\"}}', '{T0}');"
    ))
    .unwrap();
    if version == 3 {
        db.execute(
            "UPDATE attempts SET pid = 4242, heartbeat_at = ?1, last_activity = 'Read a.txt'",
            [T1],
        )
        .unwrap();
    }
}
