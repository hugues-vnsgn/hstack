//! What a run does, step by step, and what the owner can do with it.
//!
//! A run is a chain of states in the ledger. Each step reads the state, does its work and writes
//! the next one. So a kill costs one step at most, and `hstack resume` goes on from the ledger.
//!
//! Every function here opens the ledger, takes the lock of the repo and gives the run as it is at
//! the end. That a run stopped in a blocked state is an answer and no error.

pub mod briefs;
pub mod design;

mod close;
mod doctor;
mod github;
mod holdout;
mod locked;
mod merge;
mod override_verifier;
mod publish;
mod reconcile;
mod resume;
mod run;

pub use close::close_run;
pub use doctor::run_doctor;
pub use holdout::check_holdout;
pub use merge::merge_verified_run;
pub use override_verifier::override_verifier;
pub use publish::publish_verified_run;
pub use resume::resume_run;
pub use run::run_work_item;

use crate::config::ConfigError;
use crate::drivers::{BuilderDriver, DriverError, VerifierDriver};
use crate::forge::ForgeError;
use crate::gates::GateError;
use crate::git::GitError;
use crate::os::fs::FsError;
use crate::os::stop::Stopped;
use crate::scratch::ScratchError;
use crate::store::StoreError;
use crate::types::{CommitId, EventRecord, TypesError, VerifierFinding};

/// Why a command could not do its work.
///
/// Whoever turns one of these into a state of the run must first ask
/// [`crate::os::stop::Stopped::cause_of`].
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// The run is not in a state for this, or the owner changed something under it. The text is the
    /// whole message.
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Config(#[from] ConfigError),
    #[error("{0}")]
    Store(#[from] StoreError),
    #[error("{0}")]
    Git(#[from] GitError),
    #[error("{0}")]
    Gate(#[from] GateError),
    #[error("{0}")]
    Driver(#[from] DriverError),
    #[error("{0}")]
    Forge(#[from] ForgeError),
    #[error("{0}")]
    Scratch(#[from] ScratchError),
    #[error("{0}")]
    File(#[from] FsError),
    #[error("{0}")]
    Value(#[from] TypesError),
    #[error("cannot find the home folder: {0}")]
    NoUserHome(#[from] std::io::Error),
    #[error("{0}")]
    Stopped(#[from] Stopped),
}

/// What the last review of a commit found.
pub fn last_findings(events: &[EventRecord], commit: &CommitId) -> Vec<VerifierFinding> {
    run::history::last_review_notes(events, commit).findings
}

fn refused<T>(text: String) -> Result<T, EngineError> {
    Err(EngineError::Refused(text))
}

/// Workers that stand in for those of the repo config, so that a test needs no `claude`.
///
/// Each must have the driver name and the vendor that the config names.
#[derive(Clone, Copy, Default)]
pub struct Workers<'a> {
    pub builder: Option<&'a dyn BuilderDriver>,
    pub verifier: Option<&'a dyn VerifierDriver>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::process::ProcessError;
    use crate::os::stop::StopSignal;

    #[test]
    fn a_stop_shows_through_every_error_that_can_hold_one() {
        let stopped = Stopped(StopSignal::Terminate);
        let process = || ProcessError::from(stopped);
        let errors: [EngineError; 6] = [
            stopped.into(),
            GitError::from(stopped).into(),
            GateError::from(process()).into(),
            GateError::from(GitError::from(stopped)).into(),
            DriverError::from(process()).into(),
            ForgeError::from(stopped).into(),
        ];
        for error in errors {
            assert_eq!(Stopped::cause_of(&error), Some(stopped), "{error:?}");
        }
        let other = EngineError::Refused("no".to_owned());
        assert_eq!(Stopped::cause_of(&other), None);
    }
}
