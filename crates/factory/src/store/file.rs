//! The ledger as a file: making it, opening it, and refusing a link in its place.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::os::fs::{FsError, Readers, create_file, publish, random_name};
use crate::store::{StoreError, migrate, schema};
use crate::text::json;

/// Opens a ledger that exists and gets it ready for use.
pub(super) fn connect(ledger: &Path, read_only: bool) -> Result<Connection, StoreError> {
    let access = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let db = open(ledger, access).map_err(|source| StoreError::Sqlite {
        task: format!("cannot open ledger {}", ledger.display()),
        source,
    })?;
    migrate::prepare(&db, ledger, read_only).map_err(|fault| fault.in_ledger(ledger))?;
    Ok(db)
}

/// Opens an SQLite file as it is. It must exist.
pub(super) fn open(path: &Path, access: OpenFlags) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(path, access | OpenFlags::SQLITE_OPEN_NO_MUTEX)
}

/// Makes an empty ledger, unless another hStack makes one first.
///
/// The file gets its name once it is complete, so nobody can open half a ledger.
pub(super) fn create(ledger: &Path) -> Result<(), StoreError> {
    let task = || format!("cannot create ledger {}", ledger.display());
    let failed = |source| StoreError::File {
        task: task(),
        source,
    };
    if let Some(home) = ledger.parent() {
        fs::create_dir_all(home).map_err(|source| failed(FsError::new(home, source)))?;
    }
    let temporary = ledger.with_file_name(format!(".ledger.db.{}.tmp", random_name()));
    create_file(&temporary, b"", Readers::Owner).map_err(failed)?;
    let made = fill(&temporary)
        .map_err(|source| StoreError::Sqlite {
            task: task(),
            source,
        })
        .and_then(|()| publish(&temporary, ledger).map_err(failed));
    discard(&temporary);
    made.map(|_| ())
}

fn fill(path: &Path) -> rusqlite::Result<()> {
    let db = open(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.execute_batch("PRAGMA journal_mode = DELETE")?;
    db.execute_batch("BEGIN IMMEDIATE")?;
    for statement in schema::statements(schema::SCHEMA_VERSION)
        .into_iter()
        .flatten()
    {
        db.execute_batch(statement)?;
    }
    db.pragma_update(None, "user_version", schema::SCHEMA_VERSION)?;
    db.execute_batch("COMMIT")?;
    db.execute_batch("PRAGMA journal_mode = WAL")?;
    db.close().map_err(|(_, error)| error)
}

/// Whether there is a ledger. SQLite would follow a link in the place of it or of a file beside it.
pub(super) fn exists(ledger: &Path) -> Result<bool, StoreError> {
    let found = is_plain_file(ledger)?;
    for beside in files_beside(ledger) {
        is_plain_file(&beside)?;
    }
    Ok(found)
}

/// Whether the file exists. An error if something else has its name.
pub(super) fn is_plain_file(path: &Path) -> Result<bool, StoreError> {
    match fs::symlink_metadata(path) {
        Ok(known) if known.is_file() => Ok(true),
        Ok(known) if known.is_symlink() => Err(link_refused(path)),
        Ok(_) => Err(StoreError::Refused(format!(
            "{} is not a regular file",
            path.display()
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(StoreError::File {
            task: format!("cannot open ledger {}", path.display()),
            source: FsError::new(path, source),
        }),
    }
}

fn files_beside(database: &Path) -> [PathBuf; 3] {
    ["-wal", "-shm", "-journal"].map(|suffix| {
        let mut name = database.as_os_str().to_owned();
        name.push(suffix);
        name.into()
    })
}

/// Deletes a database that nobody else knows, and what SQLite left beside it.
pub(super) fn discard(database: &Path) {
    let _ = fs::remove_file(database);
    for beside in files_beside(database) {
        let _ = fs::remove_file(beside);
    }
}

pub(super) fn refuse_link(path: &Path) -> Result<(), StoreError> {
    if path.is_symlink() {
        Err(link_refused(path))
    } else {
        Ok(())
    }
}

fn link_refused(path: &Path) -> StoreError {
    StoreError::Refused(format!(
        "{} is a symlink; refusing to follow it",
        path.display()
    ))
}

/// Reads a JSON file of a run. `what` names it in a message, such as `run run0001`.
pub(super) fn read_json(path: &Path, what: &str) -> Result<Value, StoreError> {
    let text = fs::read(path).map_err(|source| {
        if source.kind() == io::ErrorKind::NotFound {
            StoreError::Refused(format!("no {what} at {}", path.display()))
        } else {
            StoreError::File {
                task: format!("cannot read {what} at {}", path.display()),
                source: FsError::new(path, source),
            }
        }
    })?;
    parse_json(&text, &path.display().to_string())
}

pub(super) fn parse_json(text: &[u8], place: &str) -> Result<Value, StoreError> {
    json::parse_unique(text)
        .map_err(|error| StoreError::Refused(format!("{place}: corrupt JSON: {error}")))
}
