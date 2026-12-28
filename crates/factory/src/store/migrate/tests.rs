use std::cell::Cell;
use std::collections::BTreeMap;
use std::env;
use std::process::Command;
use std::thread;

use rusqlite::types::Value as SqlValue;

use super::*;
use crate::os::testing::{mode_of, python};
use crate::store::Ledger;
use crate::store::testing::{
    Peer, T1, code, files_in, id, make_old_ledger, new_home, raw, rows_of,
};
use crate::types::{AttemptLiveness, HstackHome};

const OLD_VERSIONS: [i64; 3] = [1, 2, 3];
/// What a program that stopped at a step gives back.
const STOPPED: i32 = 42;
const HOME: &str = "HSTACK_TEST_HOME";
const STOP_AT: &str = "HSTACK_TEST_STOP_AT";

thread_local! {
    /// How many steps are left to the one where the program stops. 0 lets it run.
    static STEPS_LEFT: Cell<u32> = const { Cell::new(0) };
}

/// Ends the program at the chosen step. It closes nothing and takes nothing back.
pub(super) fn reached(step: &str) {
    match STEPS_LEFT.get() {
        0 => {}
        1 => {
            println!("stopped at: {step}");
            std::process::exit(STOPPED);
        }
        left => STEPS_LEFT.set(left - 1),
    }
}

type Rows = Vec<Vec<SqlValue>>;

/// The version and the rows of each copy, by its name.
fn copies(home: &HstackHome) -> BTreeMap<String, (i64, Rows)> {
    let names = fs::read_dir(home.root()).unwrap();
    let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names
        .filter(|name| name.starts_with("ledger.db.v"))
        .map(|name| {
            let path = home.root().join(&name);
            // So SQLite makes no file beside it.
            let uri = format!("file:{}?immutable=1", path.display());
            let db = Connection::open(uri).unwrap();
            (name, (version_of(&db).unwrap(), rows_of(&db)))
        })
        .collect()
}

fn old_rows(home: &HstackHome) -> (i64, Rows) {
    let db = raw(&home.ledger());
    (version_of(&db).unwrap(), rows_of(&db))
}

fn hidden_files(home: &HstackHome) -> Vec<PathBuf> {
    let names = files_in(home.root()).into_keys();
    names
        .filter(|name| name.to_str().unwrap().starts_with('.'))
        .collect()
}

#[test]
fn an_upgrade_keeps_every_row_and_ends_as_0_3_1_does() {
    let mut peer = Peer::start();
    for version in OLD_VERSIONS {
        let (_folder, home) = new_home();
        let (_other_folder, other) = new_home();
        for home in [&home, &other] {
            make_old_ledger(home, version);
            // Rowids are cursors, so they must not move.
            raw(&home.ledger())
                .execute_batch(
                    "UPDATE attempts SET rowid = 70 WHERE attempt_id = 1;
                     UPDATE runs SET rowid = 50; UPDATE events SET rowid = 9",
                )
                .unwrap();
        }
        let before = old_rows(&home);
        let ledger = Ledger::new(home.clone());
        assert_eq!(ledger.runs().unwrap().len(), 1);
        assert_eq!(ledger.last_event_cursor().unwrap(), 9);
        let ask = format!("SqliteRunStore({}).get_run('run0001')", code(other.root()));
        peer.ask(&ask).unwrap();

        let (own, theirs) = (raw(&home.ledger()), raw(&other.ledger()));
        assert_eq!(version_of(&own).unwrap(), SCHEMA_VERSION);
        assert_eq!(objects(&own).unwrap(), objects(&theirs).unwrap());
        assert_eq!(objects(&own).unwrap(), *CURRENT);
        assert_eq!(rows_of(&own), rows_of(&theirs));
        let health: String = own
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(health, "ok");
        assert_eq!(rows_of(&own).len(), before.1.len());
        for (new, old) in rows_of(&own).iter().zip(&before.1) {
            assert!(new.starts_with(old), "{new:?} is no longer {old:?}");
            assert!(
                new[old.len()..]
                    .iter()
                    .all(|added| matches!(added, SqlValue::Null | SqlValue::Integer(0)))
            );
        }

        let name = format!("ledger.db.v{version}-backup");
        assert_eq!(mode_of(&home.root().join(&name)), 0o600);
        assert_eq!(copies(&home), copies(&other));
        assert_eq!(copies(&home), BTreeMap::from([(name, before)]));
        assert_eq!(hidden_files(&home), Vec::<PathBuf>::new());

        let seen = if version == 3 {
            AttemptLiveness {
                pid: Some(4242),
                heartbeat_at: Some(T1.parse().unwrap()),
                last_activity: Some("Read a.txt".to_owned()),
            }
        } else {
            AttemptLiveness {
                pid: None,
                heartbeat_at: None,
                last_activity: None,
            }
        };
        let liveness = ledger.liveness(&id("run0001")).unwrap();
        assert_eq!(liveness, [(1, seen.clone()), (2, seen)].into());
        assert_eq!(ledger.events(&id("run0001")).unwrap().len(), 1);
    }
}

#[test]
fn a_copy_holds_what_is_still_in_the_log_beside_the_ledger() {
    let (_folder, home) = new_home();
    make_old_ledger(&home, 3);
    let writer = raw(&home.ledger());
    writer
        .execute("UPDATE runs SET fix_rounds_used = 2", [])
        .unwrap();
    assert!(
        fs::metadata(home.root().join("ledger.db-wal"))
            .unwrap()
            .len()
            > 0
    );
    let before = (3, rows_of(&writer));
    let runs = Ledger::new(home.clone()).runs().unwrap();
    assert_eq!(runs[0].fix_rounds_used, 2);
    let kept = BTreeMap::from([("ledger.db.v3-backup".to_owned(), before)]);
    assert_eq!(copies(&home), kept);
}

#[test]
fn an_upgrade_never_replaces_an_older_copy() {
    let (_folder, home) = new_home();
    make_old_ledger(&home, 3);
    let first = old_rows(&home);
    let ledger = Ledger::new(home.clone());
    ledger.runs().unwrap();
    let copy = home.root().join("ledger.db.v3-backup");
    let bytes = fs::read(&copy).unwrap();
    let mut kept = BTreeMap::from([("ledger.db.v3-backup".to_owned(), first)]);

    // The owner went back to the old ledger, and nothing was new in it.
    fs::write(home.ledger(), &bytes).unwrap();
    ledger.runs().unwrap();
    assert_eq!(copies(&home), kept);

    fs::write(home.ledger(), &bytes).unwrap();
    raw(&home.ledger())
        .execute("UPDATE runs SET fix_rounds_used = 2", [])
        .unwrap();
    kept.insert("ledger.db.v3-backup-2".to_owned(), old_rows(&home));
    ledger.runs().unwrap();
    assert_eq!(copies(&home), kept);
    assert_eq!(fs::read(&copy).unwrap(), bytes);
}

#[test]
fn an_upgrade_does_not_start_without_a_copy() {
    for name in [".ledger.db.v3-backup.tmp", "ledger.db.v3-backup"] {
        let (_folder, home) = new_home();
        make_old_ledger(&home, 3);
        let before = files_in(home.root());
        fs::create_dir(home.root().join(name)).unwrap();
        let refused = Ledger::new(home.clone()).runs().unwrap_err().to_string();
        let rule = if name.starts_with('.') {
            format!(
                "cannot copy ledger {}, so it was not upgraded: ",
                home.ledger().display()
            )
        } else {
            format!("{name} is not a regular file")
        };
        assert!(refused.contains(&rule), "{refused}");
        assert_eq!(files_in(home.root()), before);
        assert_eq!(old_rows(&home).0, 3);
    }
}

#[test]
fn an_old_ledger_that_someone_changed_is_refused_and_stays_as_it_is() {
    for version in OLD_VERSIONS {
        for (tamper, rule) in [
            (
                "DROP TRIGGER trg_attempt_vendor",
                format!("does not hold the version {version} schema"),
            ),
            (
                "PRAGMA foreign_keys = OFF; UPDATE attempts SET run_id = 'ghost' WHERE attempt_id = 1",
                "failed foreign key check after migration".to_owned(),
            ),
        ] {
            let (_folder, home) = new_home();
            make_old_ledger(&home, version);
            raw(&home.ledger()).execute_batch(tamper).unwrap();
            let before = old_rows(&home);
            let bytes = fs::read(home.ledger()).unwrap();
            let refused = Ledger::new(home.clone()).runs().unwrap_err().to_string();
            assert!(refused.contains(&rule), "{refused}");
            assert_eq!(fs::read(home.ledger()).unwrap(), bytes);
            assert_eq!(old_rows(&home), before);
        }
    }
}

#[test]
fn a_reader_does_not_upgrade_but_says_how_to() {
    for version in OLD_VERSIONS {
        let (_folder, home) = new_home();
        make_old_ledger(&home, version);
        let bytes = fs::read(home.ledger()).unwrap();
        let reader = Ledger::read_only(home.clone());
        assert_eq!(
            reader.runs().unwrap_err().to_string(),
            format!(
                "ledger {} has schema version {version}, and a read-only view needs version 4; \
                 run hstack status once to upgrade it",
                home.ledger().display()
            )
        );
        assert_eq!(fs::read(home.ledger()).unwrap(), bytes);
        assert_eq!(copies(&home), BTreeMap::new());
        Ledger::new(home).runs().unwrap();
        assert_eq!(reader.runs().unwrap().len(), 1);
    }
}

#[test]
fn both_programs_may_find_an_old_ledger_at_once() {
    let mut peers = [Peer::start(), Peer::start()];
    for round in 0..6 {
        let version = OLD_VERSIONS[round % 3];
        let (_folder, home) = new_home();
        make_old_ledger(&home, version);
        let before = old_rows(&home);
        for peer in &mut peers {
            peer.tell(&format!(
                "result = len(SqliteRunStore({}).get_attempts('run0001'))",
                code(home.root())
            ));
        }
        thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    let attempts = Ledger::new(home.clone()).attempts(&id("run0001"));
                    assert_eq!(attempts.unwrap().len(), 2);
                });
            }
        });
        for peer in &mut peers {
            assert_eq!(peer.answer(), Ok(2.into()));
        }
        assert_eq!(old_rows(&home).0, SCHEMA_VERSION);
        let name = format!("ledger.db.v{version}-backup");
        assert_eq!(copies(&home), BTreeMap::from([(name, before)]));
        assert_eq!(hidden_files(&home), Vec::<PathBuf>::new());
    }
}

/// Does nothing in a normal run. [`a_stop_at_any_step_leaves_a_ledger_for_both_programs`] starts it
/// as a program of its own.
#[test]
fn a_program_that_stops_at_a_step() {
    let (Some(home), Ok(step)) = (env::var_os(HOME), env::var(STOP_AT)) else {
        return;
    };
    STEPS_LEFT.set(step.parse().unwrap());
    Ledger::new(HstackHome::new(home.into())).runs().unwrap();
}

fn copy_files(from: &HstackHome, to: &HstackHome) {
    fs::create_dir_all(to.root()).unwrap();
    for (name, data) in files_in(from.root()) {
        fs::write(to.root().join(name), data).unwrap();
    }
}

/// Lets the next command open what a stopped upgrade left, and checks that nothing is lost.
fn check_recovery(home: &HstackHome, before: &(i64, Rows), open: impl FnOnce(), step: &str) {
    let name = format!("ledger.db.v{}-backup", before.0);
    let kept = |copies: &BTreeMap<String, (i64, Rows)>| {
        // Another SQLite writes its own version into a copy, so it can take a second name.
        copies.contains_key(&name) && copies.values().all(|copy| copy == before)
    };
    let found = copies(home);
    let left = old_rows(home);
    if left.0 == SCHEMA_VERSION {
        assert!(kept(&found), "upgraded without a copy at {step}");
    } else {
        assert_eq!(&left, before, "{step}");
        assert!(found.is_empty() || kept(&found), "{step}");
    }
    open();
    assert_eq!(old_rows(home).0, SCHEMA_VERSION, "{step}");
    assert!(kept(&copies(home)), "{step}");
    assert_eq!(old_rows(home).1.len(), before.1.len(), "{step}");
    assert_eq!(hidden_files(home), Vec::<PathBuf>::new(), "{step}");
}

fn python_opens(peer: &mut Peer, home: &HstackHome) {
    let ask = format!(
        "store = SqliteRunStore({})
result = [len(store.list_runs()), len(store.get_attempts('run0001')),
          len(store.get_events('run0001'))]",
        code(home.root())
    );
    assert_eq!(peer.ask(&ask), Ok(serde_json::json!([1, 2, 1])));
}

fn rust_opens(home: &HstackHome) {
    let (ledger, run_id) = (Ledger::new(home.clone()), id("run0001"));
    assert_eq!(ledger.runs().unwrap().len(), 1);
    assert_eq!(ledger.attempts(&run_id).unwrap().len(), 2);
    assert_eq!(ledger.events(&run_id).unwrap().len(), 1);
}

#[test]
fn a_stop_at_any_step_leaves_a_ledger_for_both_programs() {
    let mut peer = Peer::start();
    for version in OLD_VERSIONS {
        let mut steps: Vec<String> = Vec::new();
        loop {
            let (_folder, home) = new_home();
            let (_other_folder, other) = new_home();
            make_old_ledger(&home, version);
            let before = old_rows(&home);
            let done = Command::new(env::current_exe().unwrap())
                .args(["--exact", "--nocapture"])
                .arg("store::migrate::tests::a_program_that_stops_at_a_step")
                .env(HOME, home.root())
                .env(STOP_AT, (steps.len() + 1).to_string())
                .output()
                .unwrap();
            let said = String::from_utf8(done.stdout).unwrap();
            if done.status.success() {
                assert!(said.contains("1 passed"), "{said}");
                break;
            }
            assert_eq!(done.status.code(), Some(STOPPED), "{said}");
            let step = said.split_once("stopped at: ").unwrap().1.trim();
            copy_files(&home, &other);
            check_recovery(&home, &before, || rust_opens(&home), step);
            check_recovery(&other, &before, || python_opens(&mut peer, &other), step);
            steps.push(step.lines().next().unwrap().to_owned());
        }
        for expected in [
            "copying",
            "name the copy",
            "DROP TABLE runs",
            "DROP TABLE runs_copy",
            "COMMIT",
        ] {
            assert!(steps.iter().any(|step| step == expected), "{steps:?}");
        }
        let rebuilds_attempts = steps.iter().any(|step| step == "DROP TABLE attempts");
        assert_eq!(rebuilds_attempts, version < 3);
    }
}

/// `DIE_AT_STEP` of `tests/test_store.py`, in one program that kills a child at each step.
const PYTHON_STOPS_AT_EACH_STEP: &str = "
import os, shutil, signal, sqlite3, sys
from pathlib import Path
from factory.store import SqliteRunStore

left = 0

def step():
    global left
    left -= 1
    if left == 0:
        os.kill(os.getpid(), signal.SIGKILL)

class Connection(sqlite3.Connection):
    def execute(self, sql, *args):
        step()
        return super().execute(sql, *args)

    def backup(self, target):
        super().backup(target, pages=4, progress=lambda *_: step())

connect = sqlite3.connect
old, homes = Path(sys.argv[1]), Path(sys.argv[2])
for number in range(1, 1000):
    home = homes / str(number)
    shutil.copytree(old, home)
    child = os.fork()
    if child == 0:
        sqlite3.connect = lambda *args, **kwargs: connect(*args, factory=Connection, **kwargs)
        sys.addaudithook(
            lambda event, _: step() if event in ('open', 'os.link', 'os.remove') else None
        )
        left = number
        SqliteRunStore(home).list_runs()
        os._exit(0)
    status = os.waitpid(child, 0)[1]
    if status == 0:
        shutil.rmtree(home)
        break
    assert os.WIFSIGNALED(status), 'the upgrade itself failed'
print(number - 1)
";

#[test]
fn this_program_goes_on_where_0_3_1_was_killed() {
    for version in OLD_VERSIONS {
        let (folder, old) = new_home();
        make_old_ledger(&old, version);
        let before = old_rows(&old);
        let homes = folder.path().join("homes");
        let done = python(PYTHON_STOPS_AT_EACH_STEP)
            .args([old.root(), &homes])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&done.stdout);
        let count: usize = said.trim().parse().unwrap_or_else(|_| {
            panic!("{}", String::from_utf8_lossy(&done.stderr));
        });
        assert!(count > 30, "{count} steps");
        for number in 1..=count {
            let home = HstackHome::new(homes.join(number.to_string()));
            let step = format!("step {number} of 0.3.1");
            check_recovery(&home, &before, || rust_opens(&home), &step);
        }
    }
}
