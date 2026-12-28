//! What 0.3.1 wrote, read and refused, and what this program makes of the same.

use std::fs;
use std::path::Path;

use rusqlite::types::Value as SqlValue;
use serde_json::{Value, json};

use crate::os::testing::{Recorded, another_hstack, make_link, set_mode, soon, with_names};
use crate::store::testing::{
    Peer, T0, T1, a_run, all_rows, code, files_in, id, ledger_with, make_old_ledger, new_home, raw,
    sha, start, view, worker,
};
use crate::store::{
    Ledger, NewAttempt, NextState, PrLink, RepoLock, SafeOutputEnd, SafeOutputOutcome, Transition,
};
use crate::types::{
    AttemptOutcome, AttemptRole, Detail, DriverName, EndStatus, EventKind, HstackHome,
    PendingAction, PrDraft, RunRecord, RunState, Timestamp, Verdict, WorkerBeat,
};

/// What [`python_writes`] does, with this program. Each half ends where a command could end.
fn rust_writes(home: &HstackHome, half: u8) {
    let ledger = Ledger::new(home.clone());
    let run_id = id("run0001");
    let step = |to| Transition::to(to);
    let finish = |number, status, verdict, cost_usd, duration_s| {
        let outcome = AttemptOutcome {
            status,
            verdict,
            cost_usd,
            duration_s,
            finished_at: T1.parse().unwrap(),
        };
        let head = sha("b");
        ledger
            .finish_attempt(&run_id, number, Some(&head), outcome)
            .unwrap();
    };
    if half == 1 {
        ledger.create_run(&a_run("run0001")).unwrap();
        ledger
            .create_run(&RunRecord {
                fix_rounds_used: 3,
                allow_same_vendor_verifier: true,
                ..a_run("run0002")
            })
            .unwrap();
        let blocked = Transition {
            block_reason: Some("\"red\" \u{e9} \u{1f389}\n".to_owned()),
            ..step(RunState::Aborted)
        };
        ledger.transition(&id("run0002"), blocked).unwrap();
        for to in [RunState::BaselineChecking, RunState::Executing] {
            ledger.transition(&run_id, step(to)).unwrap();
        }
        start(&ledger, "run0001", AttemptRole::Builder).unwrap();
        let beat = WorkerBeat {
            pid: 4242,
            last_activity: Some("Read \u{e9}.txt".to_owned()),
        };
        ledger.beat_attempt(&run_id, 1, &beat).unwrap();
        return;
    }
    finish(1, EndStatus::Done, None, Some(0.1), Some(12.0));
    let passed = json!({
        "gate": "diff_gate", "passed": true, "files": ["\u{e9}\u{7f}", "\u{1f389}\t\0"],
        "none": null, "n": [0, -1, 1.5, 0.1, 1e-7, 1e16, 100.0], "deep": {"a": [{}, []]}
    });
    let gated = Transition {
        head_sha: Some(sha("b")),
        detail: passed.as_object().unwrap().clone(),
        ..step(RunState::DiffGate)
    };
    ledger.transition(&run_id, gated).unwrap();
    for to in [RunState::Tier1Checking, RunState::Tier3Reviewing] {
        ledger.transition(&run_id, step(to)).unwrap();
    }
    start(&ledger, "run0001", AttemptRole::Verifier).unwrap();
    finish(2, EndStatus::Done, Some(Verdict::Pass), None, Some(1.25));
    let verified = Transition {
        from: Some(RunState::Tier3Reviewing),
        override_sha: Some(sha("b")),
        fix_rounds_used: Some(1),
        ..step(RunState::Verified)
    };
    ledger.transition(&run_id, verified).unwrap();
    ledger
        .record_event(
            &run_id,
            EventKind::GateResult,
            Some(&sha("b")),
            passed.as_object().unwrap().clone(),
        )
        .unwrap();
    let draft = PrDraft::new("fix: \u{e9}".to_owned(), "\u{1f389}\n".to_owned()).unwrap();
    ledger.save_pr_draft(&run_id, &draft).unwrap();
    let to = json!({"to": "origin"}).as_object().unwrap().clone();
    ledger
        .set_pending_action(&run_id, PendingAction::Push, &sha("b"), to)
        .unwrap();
    let end = SafeOutputEnd {
        outcome: SafeOutputOutcome::Done,
        head_sha: Some(sha("b")),
        detail: Detail::new(),
        pr: Some(PrLink {
            number: 7,
            url: "https://github.com/acme/widgets/pull/7".to_owned(),
        }),
        then: Some(NextState {
            to: RunState::PrOpened,
            block_reason: None,
        }),
    };
    ledger.clear_pending_action(&run_id, end).unwrap();
}

/// The same calls as [`rust_writes`], as code for 0.3.1.
fn python_writes(home: &HstackHome, half: u8) -> String {
    let start = format!(
        "
S, sha = RunState, 'b' * 40
store = SqliteRunStore({})
def start(role, driver, vendor, model, head):
    store.start_attempt(AttemptRecord(0, 'run0001', role, driver, vendor, model, 'high', head,
        'running', None, None, None, '/runs/attempts/1', utc_now(), None))
def finish(number, verdict, cost, duration):
    store.finish_attempt('run0001', number, head_sha=sha, status='done', verdict=verdict,
        cost_usd=cost, duration_s=duration, finished_at='{T1}')
",
        code(home.root())
    );
    let calls = if half == 1 {
        format!(
            "
def run(run_id, **changes):
    store.create_run(replace(RunRecord(run_id, 'wi-1', 'widgets', '/specs/wi-1.md', 'c' * 64,
        'main', 'a' * 40, 'hstack/wi-1-' + run_id, '/home/.hstack/work/' + run_id, None,
        'anthropic', 'google', S.INTAKE, None, None, 0, None, None, None, '{T0}', '{T0}'),
        **changes))
run('run0001')
run('run0002', fix_rounds_used=3, allow_same_vendor_verifier=True)
store.transition_run('run0002', S.ABORTED, block_reason='\"red\" \\u00e9 \\U0001f389\\n')
store.transition_run('run0001', S.BASELINE_CHECKING)
store.transition_run('run0001', S.EXECUTING)
start('builder', 'claude', 'anthropic', 'claude-opus-5-5', None)
store.beat_attempt('run0001', 1, WorkerBeat(4242, 'Read \\u00e9.txt'))
"
        )
    } else {
        "
finish(1, None, 0.1, 12.0)
passed = {'gate': 'diff_gate', 'passed': True, 'files': ['\\u00e9\\x7f', '\\U0001f389\\t\\0'],
    'none': None, 'n': [0, -1, 1.5, 0.1, 1e-7, 1e16, 100.0], 'deep': {'a': [{}, []]}}
store.transition_run('run0001', S.DIFF_GATE, head_sha=sha, detail=passed)
store.transition_run('run0001', S.TIER1_CHECKING)
store.transition_run('run0001', S.TIER3_REVIEWING)
start('verifier', 'agy', 'google', 'gemini-4-neon', sha)
finish(2, 'PASS', None, 1.25)
store.transition_run('run0001', S.VERIFIED, expected_state=S.TIER3_REVIEWING, override_sha=sha,
    fix_rounds_used=1)
store.record_event('run0001', 'gate_result', head_sha=sha, detail=passed)
store.save_pr_draft('run0001', 'fix: \\u00e9', '\\U0001f389\\n')
store.set_pending_action('run0001', 'push', head_sha=sha, detail={'to': 'origin'})
store.clear_pending_action('run0001', event_kind='safe_output_done', head_sha=sha,
    to_state=S.PR_OPENED, pr_number=7, pr_url='https://github.com/acme/widgets/pull/7')
"
        .to_owned()
    };
    start + &calls
}

/// The rows, with one word in the place of each time that a program took from the clock.
fn without_times(home: &HstackHome) -> Vec<Vec<SqlValue>> {
    let mut rows = all_rows(&home.ledger());
    for cell in rows.iter_mut().flatten() {
        if let SqlValue::Text(text) = cell
            && text != T0
            && text != T1
            && text.parse::<Timestamp>().is_ok()
        {
            assert_eq!(text.len(), T0.len(), "{text}");
            *text = "now".to_owned();
        }
    }
    rows
}

/// The rows as JSON, without the times.
fn shown(rows: Vec<Vec<SqlValue>>) -> Value {
    let cell = |cell| match cell {
        SqlValue::Null => Value::Null,
        SqlValue::Integer(number) => json!(number),
        SqlValue::Real(number) => json!(number),
        SqlValue::Text(text) => json!(text),
        SqlValue::Blob(_) => panic!("hStack writes no bytes"),
    };
    let row = |row: Vec<SqlValue>| row.into_iter().map(cell).collect();
    rows.into_iter().map::<Value, _>(row).collect()
}

#[test]
fn a_ledger_is_that_of_0_3_1_and_can_begin_with_it() {
    let recorded = Recorded::of("store/ledger");
    let of_0_3_1 = recorded.next(|| {
        let (_folder, home) = new_home();
        let mut peer = Peer::start();
        peer.ask(&python_writes(&home, 1)).unwrap();
        let dump = format!(
            "import sqlite3
db = sqlite3.connect({} / 'ledger.db')
version = db.execute('PRAGMA user_version').fetchone()[0]
result = '\\n'.join([*db.iterdump(), f'PRAGMA user_version = {{version}};'])",
            code(home.root())
        );
        let half = peer.ask(&dump).unwrap();
        peer.ask(&python_writes(&home, 2)).unwrap();
        let draft = fs::read_to_string(home.runs().join("run0001/pr-draft.json")).unwrap();
        json!({"half": half, "rows": shown(without_times(&home)), "draft": draft})
    });
    let homes = [new_home(), new_home()];
    let [only_here, half_here] = homes.each_ref().map(|home| &home.1);
    rust_writes(only_here, 1);
    fs::create_dir(half_here.root()).unwrap();
    let db = rusqlite::Connection::open(half_here.ledger()).unwrap();
    // The rows of a dump can come before those that they name.
    db.pragma_update(None, "foreign_keys", false).unwrap();
    let half = of_0_3_1["half"].as_str().unwrap();
    db.execute_batch(half).unwrap();
    db.close().unwrap();
    assert_eq!(without_times(half_here), without_times(only_here));
    for home in [only_here, half_here] {
        rust_writes(home, 2);
        assert_eq!(shown(without_times(home)), of_0_3_1["rows"]);
        let draft = fs::read_to_string(home.runs().join("run0001/pr-draft.json")).unwrap();
        assert_eq!(draft, of_0_3_1["draft"]);
        let (_, attempts, events) = view(&Ledger::new(home.clone()), "run0001");
        assert_eq!((attempts.len(), events.len()), (2, 10));
    }
}

/// The old files come from the code that wrote them before 0.2.0, which 0.3.1 still has.
#[test]
fn old_files_become_the_rows_that_0_3_1_makes_of_them() {
    let rows = |home: &HstackHome| {
        // The order of the runs is that of the folder, which each file system picks for itself.
        let mut rows = all_rows(&home.ledger());
        rows.iter_mut().for_each(|row| drop(row.remove(1)));
        rows.sort_by_cached_key(|row| format!("{row:?}"));
        shown(rows)
    };
    let of_0_3_1 = Recorded::of("store/import").next(|| {
        let (_folder, home) = new_home();
        let mut peer = Peer::start();
        for half in [1, 2] {
            let old = python_writes(&home, half).replacen("SqliteRunStore", "JsonRunStore", 1);
            let same_times = "import factory.store
factory.store.utc_now = utc_now = lambda: '2026-12-18T10:01:00.000000+00:00'
";
            peer.ask(&(same_times.to_owned() + &old)).unwrap();
        }
        let files = files_in(home.root()).into_iter().map(|(path, text)| {
            let path = path.to_str().unwrap().to_owned();
            (path, String::from_utf8(text).unwrap().into())
        });
        let files = Value::Object(files.collect());
        let import = format!(
            "result = import_json_runs({0}, SqliteRunStore({0}))",
            code(home.root())
        );
        assert_eq!(peer.ask(&import), Ok(json!(2)));
        json!({"files": files, "rows": rows(&home)})
    });
    let (_folder, home) = new_home();
    for (path, text) in of_0_3_1["files"].as_object().unwrap() {
        let path = home.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text.as_str().unwrap()).unwrap();
    }
    let ledger = Ledger::open(home.clone()).unwrap();
    assert_eq!(rows(&home), of_0_3_1["rows"]);
    assert_eq!(ledger.events(&id("run0001")).unwrap().len(), 10);
}

/// A home in one of the states in which a reader can find it. What the function returns keeps the
/// state alive.
type Scene = fn(&HstackHome) -> Option<rusqlite::Connection>;

fn leave_a_writer(home: &HstackHome) -> Option<rusqlite::Connection> {
    rust_writes(home, 1);
    let writer = raw(&home.ledger());
    writer
        .execute_batch("UPDATE runs SET fix_rounds_used = 5; BEGIN IMMEDIATE")
        .unwrap();
    Some(writer)
}

#[test]
fn a_reader_answers_and_leaves_the_same_as_0_3_1() {
    let quiet: Scene = |home| {
        rust_writes(home, 1);
        None
    };
    let after_a_crash: Scene = |home| {
        let (_folder, busy) = new_home();
        let _writer = leave_a_writer(&busy);
        fs::create_dir(home.root()).unwrap();
        for (name, data) in files_in(busy.root()) {
            fs::write(home.root().join(name), data).unwrap();
        }
        None
    };
    let without_a_log: Scene = |home| {
        rust_writes(home, 1);
        raw(&home.ledger())
            .execute_batch("PRAGMA journal_mode = DELETE")
            .unwrap();
        None
    };
    let in_a_closed_folder: Scene = |home| {
        rust_writes(home, 1);
        set_mode(home.root(), 0o500);
        None
    };
    let with_an_old_ledger: Scene = |home| {
        make_old_ledger(home, 3);
        None
    };
    let with_no_ledger: Scene = |home| {
        fs::create_dir(home.root()).unwrap();
        None
    };
    let recorded = Recorded::of("store/readers");
    for (name, scene) in [
        ("quiet", quiet),
        ("with a writer", leave_a_writer),
        ("after a crash", after_a_crash),
        ("without a log beside it", without_a_log),
        ("in a closed folder", in_a_closed_folder),
        ("with an old ledger", with_an_old_ledger),
        ("with no ledger", with_no_ledger),
    ] {
        let names_left = |home: &HstackHome| {
            let files = files_in(home.root()).into_keys();
            let names: Vec<_> = files
                .map(|path| path.to_str().unwrap().to_owned())
                .collect();
            set_mode(home.root(), 0o700);
            names
        };
        let (_folder, home) = new_home();
        let _alive = scene(&home);
        let before = fs::read(home.ledger()).ok();
        let reader = Ledger::read_only(home.clone());
        let found = reader.runs().and_then(|runs| {
            let rounds: Vec<u64> = runs.iter().map(|run| run.fix_rounds_used).collect();
            Ok(json!([rounds, reader.last_event_cursor()?]))
        });
        let found = found.unwrap_or_else(|error| {
            assert!(error.to_string().contains("ledger"), "{error}");
            json!("refused")
        });
        assert_eq!(fs::read(home.ledger()).ok(), before, "{name}");
        let ask = || {
            let (_folder, home) = new_home();
            let _alive = scene(&home);
            let ask = format!(
                "store = SqliteRunStore({}, read_only=True)
result = [[run.fix_rounds_used for run in store.list_runs()], store.last_event_cursor()]",
                code(home.root())
            );
            let found = Peer::start().ask(&ask).unwrap_or_else(|error| {
                assert!(error.contains("ledger"), "{error}");
                json!("refused")
            });
            json!({"found": found, "left": names_left(&home)})
        };
        let ours = json!({"found": found, "left": names_left(&home)});
        recorded.check(name, &ours, ask);
    }
}

#[test]
fn a_refusal_has_the_words_of_0_3_1() {
    let run = RunRecord {
        state: RunState::Verified,
        head_sha: Some(sha("b")),
        ..a_run("run0001")
    };
    let (folder, ledger) = ledger_with(&run);
    start(&ledger, "run0001", AttemptRole::Builder).unwrap();
    let ended = AttemptOutcome {
        status: EndStatus::Done,
        verdict: None,
        cost_usd: None,
        duration_s: None,
        finished_at: T1.parse().unwrap(),
    };
    let run_id = id("run0001");
    let finish = |number, outcome| ledger.finish_attempt(&run_id, number, None, outcome);
    finish(1, ended.clone()).unwrap();
    start(&ledger, "run0001", AttemptRole::Builder).unwrap();
    let home = ledger.home();
    let end = SafeOutputEnd {
        outcome: SafeOutputOutcome::Failed,
        head_sha: None,
        detail: Detail::new(),
        pr: None,
        then: None,
    };
    let stale = Transition {
        from: Some(RunState::Intake),
        ..Transition::to(RunState::PrOpened)
    };
    let other = |name: &str| HstackHome::new(folder.path().join(name));
    make_old_ledger(&other("old"), 2);
    fs::create_dir(other("text").root()).unwrap();
    fs::write(other("text").ledger(), "not sqlite ".repeat(9)).unwrap();
    fs::create_dir_all(other("linked").runs()).unwrap();
    make_link(folder.path(), &other("linked").runs().join("run0001"));
    make_link(folder.path(), &other("linked").ledger());
    make_link(folder.path(), &other("linked").locks());
    fs::create_dir_all(other("unlocked").locks()).unwrap();
    make_link(
        folder.path(),
        &other("unlocked").locks().join("widgets.lock"),
    );

    let widgets = "widgets".parse().unwrap();
    let held = RepoLock::acquire(home, &widgets).unwrap();
    let beat = WorkerBeat {
        pid: 1,
        last_activity: Some("x".repeat(201)),
    };
    let fresh = |name| Ledger::new(other(name));
    let reader = |name| Ledger::read_only(other(name));
    let own = [
        ledger.run(&id("ghost")).unwrap_err(),
        fresh("gone").run(&id("ghost")).unwrap_err(),
        ledger.create_run(&run).unwrap_err(),
        ledger.transition(&run_id, stale).unwrap_err(),
        ledger
            .transition(&run_id, Transition::to(RunState::Merged))
            .unwrap_err(),
        ledger.clear_pending_action(&run_id, end).unwrap_err(),
        finish(1, ended.clone()).unwrap_err(),
        finish(9, ended).unwrap_err(),
        ledger.beat_attempt(&run_id, 2, &beat).unwrap_err(),
        ledger.load_pr_draft(&run_id).unwrap_err(),
        reader("home").save_pr_draft(&run_id, &draft()).unwrap_err(),
        reader("old").runs().unwrap_err(),
        fresh("text").runs().unwrap_err(),
        fresh("linked").runs().unwrap_err(),
        Ledger::open(other("linked")).unwrap_err(),
        RepoLock::acquire(home, &widgets).unwrap_err(),
        RepoLock::acquire(&other("linked"), &widgets).unwrap_err(),
        RepoLock::acquire(&other("unlocked"), &widgets).unwrap_err(),
        RepoLock::is_busy(&other("linked"), &widgets).unwrap_err(),
        RepoLock::is_busy(&other("unlocked"), &widgets).unwrap_err(),
    ];
    let setup = format!("home = lambda name: {} / name\n", code(folder.path()))
        + "
S = RunState
store = SqliteRunStore(home('home'))
def finish(number):
    store.finish_attempt('run0001', number, head_sha=None, status='done', verdict=None,
        cost_usd=None, duration_s=None, finished_at='2026-12-18T10:05:00+00:00')
";
    let place = folder.path().to_str().unwrap();
    // Each system has its own number for a link that is refused.
    let names = [
        (place, "$ROOT"),
        ("[Errno 62]", "[Errno $LOOP]"),
        ("[Errno 40]", "[Errno $LOOP]"),
    ];
    let ask = || {
        let mut peer = Peer::start();
        let asked = [
            "store.get_run('ghost')",
            "SqliteRunStore(home('gone')).get_run('ghost')",
            "store.create_run(store.get_run('run0001'))",
            "store.transition_run('run0001', S.PR_OPENED, expected_state=S.INTAKE)",
            "store.transition_run('run0001', S.MERGED)",
            "store.clear_pending_action('run0001', event_kind='safe_output_failed')",
            "finish(1)",
            "finish(9)",
            "store.beat_attempt('run0001', 2, WorkerBeat(1, 'x' * 201))",
            "store.load_pr_draft('run0001')",
            "SqliteRunStore(home('home'), read_only=True).save_pr_draft('run0001', 'Title', 'Body')",
            "SqliteRunStore(home('old'), read_only=True).list_runs()",
            "SqliteRunStore(home('text')).list_runs()",
            "SqliteRunStore(home('linked')).list_runs()",
            "import_json_runs(home('linked'), SqliteRunStore(home('linked')))",
            "RepoLock(home('home'), 'widgets').acquire()",
            "RepoLock(home('linked'), 'widgets').acquire()",
            "RepoLock(home('unlocked'), 'widgets').acquire()",
            "RepoLock(home('linked'), 'widgets').is_busy()",
            "RepoLock(home('unlocked'), 'widgets').is_busy()",
        ];
        let refused = asked.map(|asked| peer.ask(&format!("{setup}{asked}")).unwrap_err());
        with_names(&json!(refused), &names)
    };
    let own = json!(own.map(|error| error.to_string()));
    let own = with_names(&own, &names);
    Recorded::of("store/refusals").check("the words", &own, ask);
    drop(held);
}

fn draft() -> PrDraft {
    PrDraft::new("Title".to_owned(), "Body".to_owned()).unwrap()
}

const EACH: usize = 40;

/// Makes a run of its own, then writes to one that all share, for the test below.
#[test]
#[ignore = "another test starts it as a process of its own"]
fn writes_with_others() {
    let Some(home) = std::env::var_os("HSTACK_TEST_HOME") else {
        return;
    };
    let writer = std::env::var("HSTACK_TEST_WRITER").unwrap();
    let ledger = Ledger::new(HstackHome::new(home.into()));
    ledger.create_run(&a_run(&writer)).unwrap();
    // Nobody shares a run before all have made their own.
    assert!(soon(|| ledger.runs().unwrap().len() == WRITERS.len()));
    let worker = worker(AttemptRole::Builder, DriverName::Claude, "claude-opus-5-5");
    let shared = id(WRITERS[0]);
    for n in 0..EACH {
        let detail = json!({"writer": writer, "n": n});
        let detail = detail.as_object().unwrap().clone();
        let gate = EventKind::GateResult;
        ledger.record_event(&shared, gate, None, detail).unwrap();
        let attempt = NewAttempt {
            run_id: &shared,
            role: AttemptRole::Builder,
            worker: &worker,
            head_sha: None,
            artifact_dir: Path::new(&writer),
        };
        ledger.start_attempt(&attempt).unwrap();
    }
}

const WRITERS: [&str; 4] = ["run0001", "run0002", "run0003", "run0004"];

#[test]
fn many_programs_may_write_at_once() {
    let (_folder, home) = new_home();
    // All look for a ledger that nobody has made yet.
    let programs = WRITERS.map(|writer| {
        let mut program = another_hstack(module_path!(), "writes_with_others");
        let program = program.env("HSTACK_TEST_HOME", home.root());
        program.env("HSTACK_TEST_WRITER", writer).spawn().unwrap()
    });
    for mut program in programs {
        assert!(program.wait().unwrap().success());
    }
    // `view` refuses a gap or a double in the numbers of the events.
    let (_, attempts, events) = view(&Ledger::new(home), WRITERS[0]);
    let numbers: Vec<u64> = attempts.iter().map(|attempt| attempt.attempt_id).collect();
    let count = u64::try_from(WRITERS.len() * EACH).unwrap();
    assert_eq!(numbers, Vec::from_iter(1..=count));
    for writer in WRITERS {
        let own = events.iter().filter(|one| one.detail["writer"] == writer);
        let own: Vec<&Value> = own.map(|event| &event.detail["n"]).collect();
        assert_eq!(own, Vec::from_iter(0..EACH), "{writer}");
        let own = attempts.iter().filter(|one| one.artifact_dir == writer);
        assert_eq!(own.count(), EACH, "{writer}");
    }
}
