use std::collections::BTreeSet;
use std::ffi::c_int;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use crate::os::fs::{FsError, Readers, create_file, publish, sync_folder};
use crate::store::schema::{self, SCHEMA_VERSION};
use crate::store::{Fault, StoreError, file};
use crate::types::RunState;

/// Gets a ledger that was just opened ready for use.
///
/// It sets what each connection needs, compares the schema with the one that it knows by its text,
/// and upgrades an older one. Before an upgrade it keeps a copy, `ledger.db.v<n>-backup`. If two
/// programs try at once, one upgrades and the other finds the work done.
///
/// # Errors
///
/// For a schema that it does not know, and for an older one if `read_only` is set or if it has a run
/// that is not finished.
pub(super) fn prepare(db: &Connection, ledger: &Path, read_only: bool) -> Result<(), Fault> {
    db.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000")?;
    let version = version_of(db)?;
    if version != SCHEMA_VERSION && schema::statements(version).is_some() {
        if read_only {
            return refuse(format!(
                "ledger {} has schema version {version}, and a read-only view needs version \
                 {SCHEMA_VERSION}; run hstack status once to upgrade it",
                ledger.display()
            ));
        }
        upgrade(db, ledger)?;
    }
    let version = version_of(db)?;
    if version != SCHEMA_VERSION {
        return refuse(unknown_version(ledger, version));
    }
    if objects(db)? != *CURRENT {
        return refuse(other_schema(ledger, version));
    }
    if read_only {
        return Ok(());
    }
    let mode: String = db.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if mode != "wal" {
        return refuse(format!(
            "ledger {} cannot use WAL journaling, got '{mode}'",
            ledger.display()
        ));
    }
    db.execute_batch("PRAGMA synchronous = FULL")?;
    Ok(())
}

fn refuse<T>(why: String) -> Result<T, Fault> {
    Err(StoreError::Refused(why).into())
}

fn unknown_version(ledger: &Path, version: i64) -> String {
    let ledger = ledger.display();
    format!(
        "ledger {ledger} has schema version {version}; this hStack reads version \
         {SCHEMA_VERSION} only"
    )
}

fn other_schema(ledger: &Path, version: i64) -> String {
    let ledger = ledger.display();
    format!("ledger {ledger} does not hold the version {version} schema")
}

fn version_of(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("PRAGMA user_version", [], |row| row.get(0))
}

/// Type, name, table and text of everything in a database.
type Objects = BTreeSet<(String, String, String, Option<String>)>;

static CURRENT: LazyLock<Objects> = LazyLock::new(|| {
    let known = schema::statements(SCHEMA_VERSION).expect("it is the schema of this program");
    objects_after(&known).expect("SQLite takes the schema that it holds in each ledger")
});

/// The objects of an empty ledger that these statements make.
fn objects_after(statements: &[&str]) -> rusqlite::Result<Objects> {
    let db = Connection::open_in_memory()?;
    for statement in statements {
        db.execute_batch(statement)?;
    }
    objects(&db)
}

/// Everything but what `ANALYZE` adds.
fn objects(db: &Connection) -> rusqlite::Result<Objects> {
    db.prepare(
        "SELECT type, name, tbl_name, sql FROM sqlite_schema WHERE name NOT LIKE 'sqlite_stat%'",
    )?
    .query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?
    .collect()
}

/// Rebuilds the two tables that differ, because SQLite cannot change the rules of a table in place.
fn upgrade(db: &Connection, ledger: &Path) -> Result<(), Fault> {
    // SQLite ignores this inside a transaction, and with it on, `DROP TABLE runs` would fail.
    run(db, "PRAGMA foreign_keys = OFF")?;
    let upgraded = upgrade_rows(db, ledger);
    let restored = run(db, "PRAGMA foreign_keys = ON");
    let upgraded = upgraded?;
    restored?;
    if let Some((version, copy)) = upgraded {
        log::warn!(
            "upgraded ledger {} from schema version {version} to {SCHEMA_VERSION}; the old ledger \
             is kept at {}",
            ledger.display(),
            copy.display()
        );
    }
    Ok(())
}

/// Gives the old version and the copy, or `None` if another hStack has upgraded the ledger.
fn upgrade_rows(db: &Connection, ledger: &Path) -> Result<Option<(i64, PathBuf)>, Fault> {
    run(db, "PRAGMA legacy_alter_table = OFF")?;
    reached("BEGIN IMMEDIATE");
    let change = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let version = version_of(&change)?;
    if version == SCHEMA_VERSION {
        return Ok(None);
    }
    let Some(old) = schema::statements(version) else {
        return refuse(unknown_version(ledger, version));
    };
    if objects(&change)? != objects_after(&old)? {
        return refuse(other_schema(ledger, version));
    }
    refuse_unfinished_runs(&change, ledger, version)?;
    let copy = keep_copy(ledger, version)?;
    rebuild(&change, "runs", schema::RUNS)?;
    run(&change, schema::RUNS_INDEX)?;
    run(&change, schema::RUN_VENDOR_TRIGGER)?;
    rebuild(&change, "attempts", schema::ATTEMPTS)?;
    for statement in schema::AROUND_ATTEMPTS {
        run(&change, statement)?;
    }
    reached("PRAGMA foreign_key_check");
    if change.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return refuse(format!(
            "ledger {} failed foreign key check after migration",
            ledger.display()
        ));
    }
    run(&change, &format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
    reached("COMMIT");
    change.commit()?;
    Ok(Some((version, copy)))
}

/// The last hStack that works on a run of the older schemas.
const LAST_BEFORE_PLAYBOOKS: &str = "0.11.1";

/// Refuses a ledger with a run that has work before it. Such a run knows neither its playbook nor
/// its step, so this hStack cannot go on with it.
fn refuse_unfinished_runs(db: &Connection, ledger: &Path, version: i64) -> Result<(), Fault> {
    let unfinished = RunState::ALL.iter().filter(|state| state.is_unfinished());
    let words: Vec<String> = unfinished.map(|state| format!("'{state}'")).collect();
    let found: Vec<String> = db
        .prepare(&format!(
            "SELECT run_id || ' (' || state || ')' FROM runs WHERE state IN ({}) \
             ORDER BY created_at, run_id",
            words.join(", ")
        ))?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if found.is_empty() {
        return Ok(());
    }
    refuse(format!(
        "ledger {} stays at schema version {version}, because these runs are not finished: {}. \
         Use hStack {LAST_BEFORE_PLAYBOOKS} to finish each with `hstack resume <run_id>` or to \
         end it with `hstack close <run_id> --reason \"<text>\"`, and then try again",
        ledger.display(),
        found.join(", ")
    ))
}

/// Gives a table a new definition and keeps its rows with their rowids.
///
/// The rows go to a copy and back, because a renamed table would leave other text in the schema.
fn rebuild(db: &Connection, table: &str, definition: &str) -> rusqlite::Result<()> {
    let columns: Vec<String> = db
        .prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?
        .query_map([table], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let columns = columns.join(", ");
    let copy = format!("{table}_copy");
    let copy_definition = definition.replacen(
        &format!("CREATE TABLE {table} "),
        &format!("CREATE TABLE {copy} "),
        1,
    );
    for (from, to, definition) in [
        (table, &*copy, &*copy_definition),
        (&*copy, table, definition),
    ] {
        run(db, definition)?;
        run(
            db,
            &format!(
                "INSERT INTO {to} (rowid, {columns}) SELECT rowid, {columns} FROM {from} \
                 ORDER BY rowid"
            ),
        )?;
        run(db, &format!("DROP TABLE {from}"))?;
    }
    Ok(())
}

/// Copies a ledger whose write lock the caller holds, and gives the path of the copy.
///
/// It never replaces an older copy. It takes the next free name, or an older copy that is equal.
fn keep_copy(ledger: &Path, version: i64) -> Result<PathBuf, StoreError> {
    let name = format!("ledger.db.v{version}-backup");
    let temporary = ledger.with_file_name(format!(".{name}.tmp"));
    file::discard(&temporary);
    let kept = fill_copy(ledger, &temporary).and_then(|()| name_copy(&temporary, &name));
    reached("remove the temporary copy");
    file::discard(&temporary);
    kept
}

fn not_copied(ledger: &Path) -> String {
    let ledger = ledger.display();
    format!("cannot copy ledger {ledger}, so it was not upgraded")
}

/// The pages that one step of a copy takes. In a test few, so that the test can stop in between.
const PAGES_PER_STEP: c_int = if cfg!(test) { 4 } else { 1024 };

fn fill_copy(ledger: &Path, temporary: &Path) -> Result<(), StoreError> {
    reached("create the temporary copy");
    create_file(temporary, b"", Readers::Owner).map_err(|source| StoreError::File {
        task: not_copied(ledger),
        source,
    })?;
    let copy = || {
        reached("open both ledgers");
        let from = file::open(ledger, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut to = file::open(temporary, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        Backup::new(&from, &mut to)?.run_to_completion(
            PAGES_PER_STEP,
            Duration::from_millis(1),
            Some(|_| reached("copying")),
        )?;
        to.close().map_err(|(_, error)| error)
    };
    copy().map_err(|source| StoreError::Sqlite {
        task: not_copied(ledger),
        source,
    })
}

fn name_copy(temporary: &Path, name: &str) -> Result<PathBuf, StoreError> {
    let ledger = temporary.with_file_name("ledger.db");
    let failed = |source| StoreError::File {
        task: not_copied(&ledger),
        source,
    };
    let read = |path: &Path| fs::read(path).map_err(|source| failed(FsError::new(path, source)));
    let mut number = 1;
    let copy = loop {
        let copy = temporary.with_file_name(match number {
            1 => name.to_owned(),
            _ => format!("{name}-{number}"),
        });
        reached("name the copy");
        if publish(temporary, &copy).map_err(failed)?
            || (file::is_plain_file(&copy)? && read(temporary)? == read(&copy)?)
        {
            break copy;
        }
        number += 1;
    };
    reached("save the folder");
    sync_folder(copy.parent().unwrap_or(Path::new("."))).map_err(failed)?;
    Ok(copy)
}

fn run(db: &Connection, sql: &str) -> rusqlite::Result<()> {
    reached(sql);
    db.execute_batch(sql)
}

/// Marks a step of an upgrade. A test stops the program here, to see what that leaves behind.
#[cfg(not(test))]
fn reached(_step: &str) {}
#[cfg(test)]
use tests::reached;

#[cfg(test)]
mod tests;
