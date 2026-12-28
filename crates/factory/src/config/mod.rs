//! Reading what the owner wrote: repo configs, work item specs and hidden test sets.
//!
//! From `factory/config.py`. Everything is checked here, at the border. What the other modules get
//! is a type of [`crate::types`] that keeps its own rules.
//!
//! An unknown key is refused, because a typo in a rule must not switch the rule off. The keys of a
//! file are checked in the order of 0.3.1, so a file with two faults names the same one.

mod holdout;
mod repo;
mod spec;

use std::path::{Path, PathBuf};

pub use holdout::load_holdout_set;
pub use repo::{load_repo_config, resolve_repo_config};
pub use spec::{load_spec_and_repo, load_work_item_spec, parse_work_item_spec};

use crate::os::fs::FsError;
use crate::pystr::repr;
use crate::types::HstackHome;

/// Why a file of the owner cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// `what` is `repo config` or `spec`.
    #[error("{}: cannot read {what}: {source}", path.display())]
    Unreadable {
        path: PathBuf,
        what: &'static str,
        source: FsError,
    },
    /// `problem` names the key or the line, and what is wrong there.
    #[error("{}: {problem}", path.display())]
    Invalid { path: PathBuf, problem: String },
    #[error("holdout set {} at {}: {problem}", repr(name), folder.display())]
    HoldoutSet {
        name: String,
        folder: PathBuf,
        problem: String,
    },
    /// A name that no config file can have.
    #[error("repo id must be a lowercase slug, got {}", repr(.0))]
    RepoId(String),
    #[error("cannot find the home folder: {0}")]
    NoUserHome(#[from] std::io::Error),
}

/// The hStack home as the user named it: `--home`, else `HSTACK_HOME`, else `~/.hstack`.
///
/// A leading `~` is filled in. An `HSTACK_HOME` of only spaces counts as not set. Links stay, so
/// [`resolve_home`] must follow before anything uses it.
///
/// # Errors
///
/// If it needs the user's home folder and the system does not know it.
pub fn hstack_home(given: Option<&Path>) -> Result<PathBuf, ConfigError> {
    let _ = given;
    todo!()
}

/// The hStack home without links, as every other module needs it. The folder may not exist yet.
pub fn resolve_home(home: &Path) -> HstackHome {
    HstackHome::new(crate::os::fs::resolve(home))
}
