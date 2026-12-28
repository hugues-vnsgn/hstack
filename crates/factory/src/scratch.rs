//! The temporary folders of a run, and what a killed hStack left of them.
//!
//! From `factory/scratch.py`. A run keeps all its temporary folders below one, `hst-` and 8 hex
//! digits, and writes the name of that one to `runs/<run id>/temporary-folders.json` before it
//! makes it. So the next hStack that works on the run can delete them, even after a power cut.
//!
//! 0.3.1 finds the folder of the active run in a `ContextVar`. Here whoever needs one gets a
//! [`Scratch`], so a function without that parameter cannot leave a folder behind.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use crate::os::fs::FsError;
use crate::os::process::Leftover;
use crate::types::{HstackHome, RunId, Slug};

/// Why there is no temporary folder.
#[derive(Debug, thiserror::Error)]
pub enum ScratchError {
    #[error("{0}")]
    File(#[from] FsError),
    /// Such a folder must be recorded, and without a run there is no record.
    #[error("a {0} folder needs an active run")]
    NoRun(&'static str),
}

/// The start of the name of a folder that a run records. 8 hex digits follow.
///
/// A program may open a Unix socket below such a folder, and the path of a socket can be only about
/// 100 bytes long. So the names stay this short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prefix {
    /// Holds all other temporary folders of a run.
    Run,
    /// Holds a hidden test set while it runs, in the hStack home.
    Holdout,
    /// Holds a new entry of the dependency cache while it is built, beside its final place.
    CacheEntry,
}

impl Prefix {
    pub const ALL: [Self; 3] = [Self::Run, Self::Holdout, Self::CacheEntry];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Run => "hst-",
            Self::Holdout => "hstack-holdout-",
            Self::CacheEntry => ".work-",
        }
    }
}

/// Makes temporary folders. Dropping it deletes those that are left.
///
/// Only the process that holds the lock of the repo may use the scratch of a run.
#[derive(Debug)]
pub struct Scratch {
    /// The folder with the evidence of the run, or `None` for a command without a run.
    run_dir: Option<PathBuf>,
    /// What this process made and still has to delete. The first one with [`Prefix::Run`] holds
    /// the folders of [`Scratch::temp_folder`].
    claimed: RefCell<Vec<PathBuf>>,
}

impl Scratch {
    pub fn for_run(home: &HstackHome, run_id: &RunId) -> Self {
        Self::recorded_in(home.run(run_id))
    }

    /// For `hstack check-holdout`, which works like a run but leaves none.
    ///
    /// No run can have the name of its record, because a run id starts with a letter or a digit.
    pub fn for_holdout_check(home: &HstackHome, repo_id: &Slug) -> Self {
        Self::recorded_in(home.runs().join(format!(".check-holdout-{repo_id}")))
    }

    /// For a command that belongs to no run, such as `hstack doctor`. Its folders lie side by side
    /// in the temporary folder of the system, and nothing records them.
    pub fn unrecorded() -> Self {
        Self {
            run_dir: None,
            claimed: RefCell::default(),
        }
    }

    fn recorded_in(run_dir: PathBuf) -> Self {
        Self {
            run_dir: Some(run_dir),
            claimed: RefCell::default(),
        }
    }

    /// Stops the command that a killed hStack left running, and deletes the folders that it
    /// recorded. Call it before the first folder is made.
    ///
    /// Of a folder that stays it logs a warning, and it stays in the record.
    pub fn clear_earlier(&self) -> Leftover {
        let _ = (&self.run_dir, &self.claimed);
        todo!("os::process::stop_leftover with NameCheck::Ignore, then os::fs::remove_folder")
    }

    /// The file that names the running Tier 1 command, for [`crate::os::process::ChildRecord`].
    /// `None` without a run.
    pub fn command_record(&self) -> Option<PathBuf> {
        self.run_dir.as_ref().map(|dir| dir.join("command.child"))
    }

    /// A new folder in the folder of the run. The first call makes that one too.
    ///
    /// `prefix` can be empty where the path must stay short, because a socket will lie in it.
    ///
    /// # Errors
    ///
    /// If the temporary folder of the system takes no new one.
    pub fn temp_folder(&self, prefix: &str) -> Result<TempFolder<'_>, ScratchError> {
        let _ = prefix;
        todo!()
    }

    /// A new folder in `parent`, which the run records before it exists.
    ///
    /// # Errors
    ///
    /// [`ScratchError::NoRun`] for an unrecorded scratch, and if `parent` takes no new folder.
    pub fn recorded_folder(
        &self,
        parent: &Path,
        prefix: Prefix,
    ) -> Result<TempFolder<'_>, ScratchError> {
        let _ = (parent, prefix);
        todo!()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.claimed.borrow().is_empty() {
            todo!("delete the folders and take them out of the record")
        }
    }
}

/// A temporary folder that is deleted with everything in it when this value is dropped.
#[derive(Debug)]
pub struct TempFolder<'a> {
    scratch: &'a Scratch,
    path: PathBuf,
}

impl TempFolder<'_> {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFolder<'_> {
    fn drop(&mut self) {
        let _ = &self.scratch.claimed;
        todo!("os::fs::remove_folder, and take it out of the record if it is there")
    }
}
