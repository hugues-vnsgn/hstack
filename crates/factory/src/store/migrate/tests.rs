use std::cell::Cell;
use std::collections::BTreeMap;
use std::env;
use std::process::{Command, Stdio};

use rusqlite::types::Value as SqlValue;

use super::*;
use crate::os::testing::mode_of;
use crate::store::Ledger;
use crate::store::testing::{T1, files_in, id, make_old_ledger, new_home, raw, rows_of};
use crate::types::{AttemptLiveness, HstackHome, RunState};

const OLD_VERSIONS: [i64; 4] = [1, 2, 3, 4];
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
fn an_upgrade_keeps_every_row() {
    for version in OLD_VERSIONS {
        let (_folder, home) = new_home();
        make_old_ledger(&home, version);
        // Rowids are cursors, so they must not move.
        raw(&home.ledger())
            .execute_batch(
                "UPDATE attempts SET rowid = 70 WHERE attempt_id = 1;
                 UPDATE runs SET rowid = 50; UPDATE events SET rowid = 9",
            )
            .unwrap();
        let before = old_rows(&home);
        let ledger = Ledger::new(home.clone());
        assert_eq!(ledger.runs().unwrap().len(), 1);
        assert_eq!(ledger.last_event_cursor().unwrap(), 9);

        let own = raw(&home.ledger());
        assert_eq!(version_of(&own).unwrap(), SCHEMA_VERSION);
        assert_eq!(objects(&own).unwrap(), *CURRENT);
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
        assert_eq!(copies(&home), BTreeMap::from([(name, before)]));
        assert_eq!(hidden_files(&home), Vec::<PathBuf>::new());

        let seen = if version >= 3 {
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

/// This hStack does not know in which step such a run is, and the one that began it does.
#[test]
fn a_run_that_is_not_finished_stops_the_upgrade_before_the_copy() {
    let finished = [
        RunState::Verified,
        RunState::PrOpened,
        RunState::Merged,
        RunState::BlockedBaseline,
        RunState::BlockedDiffGate,
        RunState::BlockedCircuitBreaker,
        RunState::BlockedPrDrifted,
        RunState::FailedWorker,
        RunState::Aborted,
    ];
    for (at, state) in RunState::ALL.iter().enumerate() {
        let version = OLD_VERSIONS[at % 4];
        let (_folder, home) = new_home();
        make_old_ledger(&home, version);
        raw(&home.ledger())
            .execute("UPDATE runs SET state = ?1", [state.as_str()])
            .unwrap();
        let before = files_in(home.root());
        let opened = Ledger::new(home.clone()).runs();
        if finished.contains(state) {
            assert_eq!(opened.unwrap()[0].state, *state);
            assert_eq!(old_rows(&home).0, SCHEMA_VERSION);
            continue;
        }
        assert_eq!(
            opened.unwrap_err().to_string(),
            format!(
                "ledger {} stays at schema version {version}, because these runs are not \
                 finished: run0001 ({state}). Use hStack 0.11.1 to finish each with `hstack \
                 resume <run_id>` or to end it with `hstack close <run_id> --reason \
                 \"<text>\"`, and then try again",
                home.ledger().display()
            )
        );
        assert_eq!(files_in(home.root()), before, "{state}");
    }
}

#[test]
fn each_run_that_is_not_finished_is_named_and_the_others_are_not() {
    let (_folder, home) = new_home();
    make_old_ledger(&home, 4);
    let db = raw(&home.ledger());
    for (run_id, state) in [("run0002", "EXECUTING"), ("run0003", "INTAKE")] {
        db.execute_batch(&format!(
            "CREATE TEMP TABLE copied AS SELECT * FROM runs WHERE run_id = 'run0001';
             UPDATE copied SET run_id = '{run_id}', state = '{state}';
             INSERT INTO runs SELECT * FROM copied; DROP TABLE copied;"
        ))
        .unwrap();
    }
    let ledger = Ledger::new(home.clone());
    let refused = ledger.runs().unwrap_err().to_string();
    let named = "not finished: run0002 (EXECUTING), run0003 (INTAKE). Use";
    assert!(refused.contains(named), "{refused}");

    db.execute_batch("UPDATE runs SET state = 'ABORTED' WHERE state != 'VERIFIED'")
        .unwrap();
    assert_eq!(ledger.runs().unwrap().len(), 3);
    assert_eq!(copies(&home).len(), 1);
}

#[test]
fn a_reader_does_not_upgrade_but_says_how_to() {
    for version in OLD_VERSIONS {
        let (_folder, home) = new_home();
        make_old_ledger(&home, version);
        let set_state = |state: &str| {
            let db = raw(&home.ledger());
            db.execute("UPDATE runs SET state = ?1", [state]).unwrap();
        };
        // It says the same of a ledger that no command can upgrade yet.
        set_state("EXECUTING");
        let bytes = fs::read(home.ledger()).unwrap();
        let reader = Ledger::read_only(home.clone());
        assert_eq!(
            reader.runs().unwrap_err().to_string(),
            format!(
                "ledger {} has schema version {version}, and a read-only view needs version 5; \
                 run hstack status once to upgrade it",
                home.ledger().display()
            )
        );
        assert_eq!(fs::read(home.ledger()).unwrap(), bytes);
        assert_eq!(copies(&home), BTreeMap::new());
        set_state("VERIFIED");
        Ledger::new(home.clone()).runs().unwrap();
        assert_eq!(reader.runs().unwrap().len(), 1);
    }
}

#[test]
fn many_programs_may_find_an_old_ledger_at_once() {
    for round in 0..8 {
        let version = OLD_VERSIONS[round % 4];
        let (_folder, home) = new_home();
        make_old_ledger(&home, version);
        let before = old_rows(&home);
        let programs = [(); 4].map(|()| {
            let mut program = Command::new(env::current_exe().unwrap());
            program.args(["--exact", A_PROGRAM]).stdout(Stdio::null());
            let program = program.env(HOME, home.root()).env(STOP_AT, "0");
            program.spawn().unwrap()
        });
        for mut program in programs {
            assert!(program.wait().unwrap().success());
        }
        assert_eq!(old_rows(&home).0, SCHEMA_VERSION);
        let name = format!("ledger.db.v{version}-backup");
        assert_eq!(copies(&home), BTreeMap::from([(name, before)]));
        assert_eq!(hidden_files(&home), Vec::<PathBuf>::new());
    }
}

const A_PROGRAM: &str = "store::migrate::tests::a_program_that_stops_at_a_step";

/// Does nothing in a normal run. Other tests start it as a program of its own.
#[test]
fn a_program_that_stops_at_a_step() {
    let (Some(home), Ok(step)) = (env::var_os(HOME), env::var(STOP_AT)) else {
        return;
    };
    STEPS_LEFT.set(step.parse().unwrap());
    Ledger::new(HstackHome::new(home.into())).runs().unwrap();
}

/// Lets the next command open what a stopped upgrade left, and checks that nothing is lost.
fn check_recovery(home: &HstackHome, before: &(i64, Rows), step: &str) {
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
    opens(home);
    assert_eq!(old_rows(home).0, SCHEMA_VERSION, "{step}");
    assert!(kept(&copies(home)), "{step}");
    assert_eq!(old_rows(home).1.len(), before.1.len(), "{step}");
    assert_eq!(hidden_files(home), Vec::<PathBuf>::new(), "{step}");
}

fn opens(home: &HstackHome) {
    let (ledger, run_id) = (Ledger::new(home.clone()), id("run0001"));
    assert_eq!(ledger.runs().unwrap().len(), 1);
    assert_eq!(ledger.attempts(&run_id).unwrap().len(), 2);
    assert_eq!(ledger.events(&run_id).unwrap().len(), 1);
}

#[test]
fn a_stop_at_any_step_leaves_a_ledger_for_the_next_command() {
    for version in OLD_VERSIONS {
        let mut steps: Vec<String> = Vec::new();
        loop {
            let (_folder, home) = new_home();
            make_old_ledger(&home, version);
            let before = old_rows(&home);
            let done = Command::new(env::current_exe().unwrap())
                .args(["--exact", "--nocapture"])
                .arg(A_PROGRAM)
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
            check_recovery(&home, &before, step);
            steps.push(step.lines().next().unwrap().to_owned());
        }
        for expected in [
            "copying",
            "name the copy",
            "DROP TABLE runs",
            "DROP TABLE runs_copy",
            "DROP TABLE attempts",
            "DROP TABLE attempts_copy",
            "COMMIT",
        ] {
            assert!(steps.iter().any(|step| step == expected), "{steps:?}");
        }
    }
}
