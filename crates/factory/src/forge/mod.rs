//! GitHub, through `gh` and `git push`. Nothing else in hStack changes something on GitHub.
//!
//! From `factory/safe_output.py`. A write goes out only for a commit that a run has verified, and
//! only after the checks here. The engine notes it in the ledger before it begins and when it
//! ends, so [`ForgeError::Unknown`] tells it that only GitHub knows how it ended.

mod github;
pub mod ingest;

pub use github::{
    Forge, check_publishable, parse_github_repo, read_token, verify_merge_preconditions,
    verify_publish_preconditions, with_gh_timeout,
};

use crate::os::fs::FsError;
use crate::os::stop::Stopped;
use crate::scratch::ScratchError;
use crate::types::CommitId;

/// Why GitHub was not asked, or did not do what was asked. A token never shows in it.
#[derive(Debug, thiserror::Error)]
pub enum ForgeError {
    /// Nothing on GitHub has changed. The text is the whole message.
    #[error("{0}")]
    Refused(String),
    /// A write failed at a point where GitHub may have done it all the same.
    #[error("{0}")]
    Unknown(String),
    #[error("PR head commit is {actual}, expected {expected}; refusing due to drift")]
    Drifted {
        expected: CommitId,
        actual: CommitId,
    },
    #[error("{0}")]
    Scratch(#[from] ScratchError),
    #[error("{0}")]
    File(#[from] FsError),
    #[error("{0}")]
    Stopped(#[from] Stopped),
}
