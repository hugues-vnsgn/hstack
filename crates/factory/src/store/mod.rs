//! What hStack remembers: the ledger with every run, and the lock that one run at a time holds.
//!
//! From `factory/store.py`. The ledger is an SQLite file that 0.3.1 and this program share, so the
//! schema is the same down to its text, which both programs compare. Every row is checked when it
//! is read and before it is written.

#[cfg(test)]
mod both_programs;
mod file;
mod json_import;
mod ledger;
mod lock;
mod migrate;
mod rows;
mod schema;
#[cfg(test)]
mod testing;

use std::path::{Path, PathBuf};

pub use ledger::{
    Ledger, NewAttempt, NextState, PrLink, SafeOutputEnd, SafeOutputOutcome, Transition,
};
pub use lock::RepoLock;
pub use schema::SCHEMA_VERSION;

use crate::os::fs::FsError;
use crate::types::{PendingAction, RunId, RunState, Slug, TypesError};

/// Why the ledger or a lock did not do what was asked.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("no run {run_id} in {}", ledger.display())]
    NoRun { run_id: RunId, ledger: PathBuf },
    #[error("run {0} already exists")]
    RunExists(RunId),
    /// No step leads from one state to the other.
    #[error("run {run_id}: illegal transition {from} -> {to}")]
    IllegalTransition {
        run_id: RunId,
        from: RunState,
        to: RunState,
    },
    /// The run has moved on since the caller looked.
    #[error("run {run_id} is {state}, not {expected}")]
    Moved {
        run_id: RunId,
        state: RunState,
        expected: RunState,
    },
    #[error("run {run_id} still has pending action {action}")]
    Pending {
        run_id: RunId,
        action: PendingAction,
    },
    #[error("run {0} has no pending action to clear")]
    NothingPending(RunId),
    #[error("run {run_id} has no attempt {attempt_id}")]
    NoAttempt { run_id: RunId, attempt_id: u64 },
    /// Another hStack works on the repo.
    #[error("repo {repo_id} is locked by another run: {}", path.display())]
    Locked { repo_id: Slug, path: PathBuf },
    /// SQLite refused a step. `task` says which, or only names the ledger.
    #[error("{task}: {source}")]
    Sqlite {
        task: String,
        source: rusqlite::Error,
    },
    /// A value that a rule forbids, in a row or in a file. `place` says where.
    #[error("{place}: {source}")]
    Value { place: String, source: TypesError },
    /// A file or folder could not be read or written. `task` says what for, such as `cannot open
    /// ledger <path>`.
    #[error("{task}: {source}")]
    File { task: String, source: FsError },
    /// Any other rule that a file, a row or a call broke. The text is the whole message.
    #[error("{0}")]
    Refused(String),
}

/// What stopped a step inside a ledger that is open. SQLite does not say which ledger that is, so
/// [`Fault::in_ledger`] adds it once, where the ledger was opened.
#[derive(Debug)]
enum Fault {
    Sqlite(rusqlite::Error),
    Store(StoreError),
}

impl Fault {
    fn in_ledger(self, ledger: &Path) -> StoreError {
        match self {
            Self::Sqlite(source) => StoreError::Sqlite {
                task: format!("ledger {}", ledger.display()),
                source,
            },
            Self::Store(error) => error,
        }
    }
}

impl From<rusqlite::Error> for Fault {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<StoreError> for Fault {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}
