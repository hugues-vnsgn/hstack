//! Starting `claude` and `agy` as builder or verifier, and reading what they answer.
//!
//! The engine knows only the traits, so a test can pass a worker of its own.
//!
//! A driver starts its tool through [`crate::os::process::run_caged`] with a
//! [`crate::os::cage::WorkerCage`]. In the folder of the attempt it leaves the evidence, all
//! without secrets: `brief.md`, `raw.json`, `stderr.txt`, the rules of the cage and `result.json`.
//! While the tool runs, `<driver>.child` there names it. `agy` also leaves what it said about its
//! quota in `quota.json`. It gets a `home` there with a copy of its login, which the driver deletes
//! at the end. So does `claude` where it keeps its login in a file.

pub mod answer;

mod activity;
mod agy;
mod attempt;
mod claude;
mod design;
mod home;
#[cfg(test)]
pub(crate) mod tests;

use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

pub use activity::Activity;
pub use agy::{AgyDriver, AgyQuota, agy_model_id, check_agy_quota, read_quota};
pub use claude::{ClaudeDriver, renew_claude_login};
pub use design::read_design;

use crate::os::cage::{self, CageError, LoginStore};
use crate::os::fs::{FsError, resolve};
use crate::os::process::{
    Env, Leftover, NameCheck, PathEntryError, ProcessError, SystemTools, search_path, stop_leftover,
};
use crate::os::user;
use crate::pystr::{self, repr};
use crate::scratch::ScratchError;
use crate::types::{
    BuilderResult, Concern, DesignResult, DriverName, EffortLevel, ModelName, Vendor,
    VerifierResult, WorkerBeat,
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
    /// The clone of the run, the only folder that the builder may change. For a design it is as in
    /// [`VerifierRequest`].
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
    /// Folders elsewhere that the builder may read. `agy` cannot open them.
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
    /// Folders elsewhere that the verifier may read. `agy` cannot open them.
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

    /// Lets the builder's model plan the work. It has the tools and the cage of a verifier, so it
    /// can change nothing.
    ///
    /// Only an answer that has exactly the asked form counts as a design. If anything in the
    /// folder has changed, the worker has failed. `agy` knows no limit for turns or dollars.
    ///
    /// # Errors
    ///
    /// As [`BuilderDriver::run_builder`].
    fn run_design(&self, request: &BuilderRequest<'_>) -> Result<DesignResult, DriverError>;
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
    /// Where `claude` keeps the login of that user, see [`crate::os::cage::CLAUDE_LOGIN`].
    pub claude_login: LoginStore,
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

/// Whether the tool can take a brief of this size.
pub fn takes_brief(driver: DriverName, brief: &str) -> bool {
    match driver {
        DriverName::Claude => true,
        DriverName::Agy => brief.len() <= agy::BRIEF_LIMIT,
    }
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
    let home = resolve(user_home);
    let own = home.join(".local").join("bin");
    let folders: Vec<&Path> = first.iter().copied().chain([own.as_path()]).collect();
    let path = search_path(&folders, SystemTools::WithPackages)?;
    if let Some(folder) = folders.iter().find(|folder| !folder.is_absolute()) {
        let folder = repr(&folder.to_string_lossy());
        return Err(DriverError::Refused(format!(
            "PATH entry {folder} must be absolute"
        )));
    }
    let env = [
        ("PATH", path),
        ("HOME", home.into()),
        ("USER", user::name()?.into()),
        ("TMPDIR", resolve(tmp).into()),
        ("LANG", "en_US.UTF-8".into()),
        ("LC_ALL", "en_US.UTF-8".into()),
        ("TERM", "dumb".into()),
        ("HINDSIGHT_DISABLE_HOOKS", "1".into()),
    ];
    Ok(env.map(|(name, value)| (name.to_owned(), value)).into())
}

/// Stops the worker that a killed hStack left running in this attempt, and deletes the copy of its
/// login and what its cage left.
pub fn stop_leftover_worker(artifact_dir: &Path, driver: DriverName) -> Leftover {
    let record = artifact_dir.join(attempt::child_record(driver));
    let leftover = stop_leftover(&record, NameCheck::MustMatch);
    home::remove_home(&artifact_dir.join(home::HOME));
    cage::clear_leftover(artifact_dir);
    leftover
}

/// Refuses what no tool can take. The words are those of the flags of 0.3.1.
fn check_common(brief: &str, timeout: Duration) -> Result<(), DriverError> {
    let problem = if pystr::strip(brief).is_empty() {
        "brief must not be empty"
    } else if timeout.as_secs() == 0 {
        "timeout_s must be an integer > 0"
    } else {
        return Ok(());
    };
    Err(DriverError::Refused(problem.to_owned()))
}

fn check_builder_request(request: &BuilderRequest<'_>) -> Result<(), DriverError> {
    check_common(request.brief, request.timeout)?;
    // The tool gets the number with two digits, and nothing must not become no limit there.
    let budget = request.max_budget_usd;
    if budget.is_finite() && budget > 0.0 && format!("{budget:.2}") != "0.00" {
        Ok(())
    } else {
        Err(DriverError::Refused(
            "max_budget_usd must be a finite number >= 0.01".to_owned(),
        ))
    }
}

fn check_model(driver: &impl WorkerDriver, model: &ModelName) -> Result<(), DriverError> {
    if model.vendor() == driver.vendor() {
        Ok(())
    } else {
        Err(DriverError::Model {
            driver: driver.driver_name(),
            vendor: driver.vendor(),
            model: model.as_str().to_owned(),
        })
    }
}

/// The form that a verifier must give its answer, as JSON Schema. [`answer::Judgement`] checks it
/// again, because a tool can ignore it.
fn verdict_schema() -> Value {
    let concerns: Vec<&str> = Concern::ALL.iter().map(|word| word.as_str()).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["verdict", "findings", "unchecked"],
        "properties": {
            "verdict": {"type": "string", "enum": ["PASS", "FAIL"]},
            "findings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["severity", "path", "message"],
                    "properties": {
                        "severity": {"type": "string", "enum": ["blocking", "non-blocking"]},
                        "path": {"type": "string"},
                        "line": {"type": ["integer", "null"]},
                        "message": {"type": "string"},
                        "rule": {"type": ["string", "null"]},
                    },
                },
            },
            "unchecked": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["rule", "reason", "concerns"],
                    "properties": {
                        "rule": {"type": "string"},
                        "reason": {"type": "string"},
                        "concerns": {"type": "string", "enum": concerns},
                    },
                },
            },
        },
    })
}
