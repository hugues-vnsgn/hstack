//! Starting `claude` and `agy` as builder or verifier, and reading what they answer.
//!
//! From `factory/drivers.py` after `redact_command`. The engine knows only the traits, so a test
//! can pass a worker of its own.
//!
//! A driver starts its tool through [`crate::os::process::run_caged`] with a
//! [`crate::os::cage::WorkerCage`]. In the folder of the attempt it leaves the evidence, all
//! without secrets: `brief.md`, `raw.json`, `stderr.txt`, the rules of the cage and `result.json`.
//! While the tool runs, `<driver>.child` there names it. `agy` also gets a `home` there with a
//! copy of its login, which the driver deletes at the end.

mod agy;
mod claude;

use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use agy::{AgyDriver, AgyQuota, agy_model_id, check_agy_quota};
pub use claude::{ClaudeDriver, renew_claude_login};

use crate::os::cage::CageError;
use crate::os::fs::FsError;
use crate::os::process::{Env, Leftover, PathEntryError, ProcessError};
use crate::pystr::repr;
use crate::scratch::ScratchError;
use crate::types::{
    BuilderResult, DriverName, EffortLevel, ModelName, Vendor, VerifierResult, WorkerBeat,
};

/// Why a driver did not even start its tool, or could not keep the evidence.
///
/// A tool that ran and failed is no error but a result that says so.
#[derive(Debug, thiserror::Error)]
pub enum DriverError {
    #[error("{driver} driver does not support vendor '{vendor}'")]
    Vendor { driver: DriverName, vendor: Vendor },
    /// The driver was made for models of another vendor.
    #[error("{driver} driver runs only {vendor} models, got {}", repr(model))]
    Model {
        driver: DriverName,
        vendor: Vendor,
        model: String,
    },
    #[error("PATH entry {} must not contain ':'", repr(&.0.folder.to_string_lossy()))]
    PathEntry(#[from] PathEntryError),
    /// A brief, a limit or a model name that no tool can take. The text is the whole message.
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Cage(#[from] CageError),
    #[error("{0}")]
    Process(#[from] ProcessError),
    /// The evidence could not be written.
    #[error("{0}")]
    File(#[from] FsError),
    #[error("{0}")]
    Scratch(#[from] ScratchError),
    #[error("cannot find the user: {0}")]
    NoUser(#[from] std::io::Error),
}

/// Gets each sign of life of a worker, from the thread that called the driver.
pub type OnBeat<'a> = &'a dyn Fn(&WorkerBeat);

/// What a builder has to do.
#[derive(Clone, Copy)]
pub struct BuilderRequest<'a> {
    pub brief: &'a str,
    /// The clone of the run, the only folder that the builder may change.
    pub cwd: &'a Path,
    pub model: &'a ModelName,
    pub effort: EffortLevel,
    pub max_turns: NonZeroU64,
    /// At least one cent.
    pub max_budget_usd: f64,
    pub timeout: Duration,
    /// Where the evidence goes. The driver makes the folder.
    pub artifact_dir: &'a Path,
    pub on_beat: Option<OnBeat<'a>>,
    /// Folders elsewhere that the builder may read.
    pub read_only_dirs: &'a [PathBuf],
}

/// What a verifier has to judge.
#[derive(Clone, Copy)]
pub struct VerifierRequest<'a> {
    pub brief: &'a str,
    /// The folder that it starts in and may not change. For `claude` it holds the files of the
    /// commit, for `agy` nothing.
    pub cwd: &'a Path,
    pub model: &'a ModelName,
    pub effort: EffortLevel,
    pub timeout: Duration,
    /// Where the evidence goes. The driver makes the folder.
    pub artifact_dir: &'a Path,
    pub on_beat: Option<OnBeat<'a>>,
    /// Folders elsewhere that the verifier may read.
    pub read_only_dirs: &'a [PathBuf],
}

/// A command-line tool that runs a model of one vendor.
pub trait WorkerDriver {
    fn driver_name(&self) -> DriverName;

    fn vendor(&self) -> Vendor;
}

pub trait BuilderDriver: WorkerDriver {
    /// Lets a builder work until it ends or its time is up.
    ///
    /// # Errors
    ///
    /// If the request cannot be met, before anything starts, and if hStack must end. A tool
    /// that is missing or cannot start is a result with [`crate::types::BuilderEnd::Failed`].
    fn run_builder(&self, request: &BuilderRequest<'_>) -> Result<BuilderResult, DriverError>;
}

pub trait VerifierDriver: WorkerDriver {
    /// Lets a verifier judge a commit until it ends or its time is up.
    ///
    /// Only an answer that has exactly the asked form counts as a verdict.
    ///
    /// # Errors
    ///
    /// As [`BuilderDriver::run_builder`].
    fn run_verifier(&self, request: &VerifierRequest<'_>) -> Result<VerifierResult, DriverError>;
}

/// Where a driver finds its tool and the login for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerTools {
    /// The toolchain folder of the repo, which comes first on the worker's `PATH`.
    pub toolchain: PathBuf,
    /// The home folder of the user whose login the tool uses. `.local/bin` in it is on the `PATH`.
    pub user_home: PathBuf,
}

/// The builder that a repo config names.
///
/// # Errors
///
/// [`DriverError::Vendor`] if the tool runs no model of that vendor.
pub fn make_builder_driver(
    driver: DriverName,
    vendor: Vendor,
    tools: WorkerTools,
) -> Result<Box<dyn BuilderDriver>, DriverError> {
    Ok(match driver {
        DriverName::Claude => Box::new(ClaudeDriver::new(vendor, tools)?),
        DriverName::Agy => Box::new(AgyDriver::new(vendor, tools)?),
    })
}

/// The verifier that a repo config names.
///
/// # Errors
///
/// [`DriverError::Vendor`] if the tool runs no model of that vendor.
pub fn make_verifier_driver(
    driver: DriverName,
    vendor: Vendor,
    tools: WorkerTools,
) -> Result<Box<dyn VerifierDriver>, DriverError> {
    Ok(match driver {
        DriverName::Claude => Box::new(ClaudeDriver::new(vendor, tools)?),
        DriverName::Agy => Box::new(AgyDriver::new(vendor, tools)?),
    })
}

/// All variables that a worker gets. `first` are the folders before `.local/bin` on its `PATH`.
///
/// `hstack doctor` starts both tools with the same variables, to find what a worker would find.
///
/// # Errors
///
/// If a folder is not absolute or cannot stand in a `PATH`, and if the system does not know the
/// user.
pub fn worker_env(tmp: &Path, first: &[&Path], user_home: &Path) -> Result<Env, DriverError> {
    let _ = (tmp, first, user_home);
    todo!()
}

/// Stops the worker that a killed hStack left running in this attempt, and deletes the copy of its
/// login.
pub fn stop_leftover_worker(artifact_dir: &Path, driver: DriverName) -> Leftover {
    let _ = (artifact_dir, driver);
    todo!()
}
