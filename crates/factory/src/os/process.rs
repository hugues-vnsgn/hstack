//! Starting programs, watching them, and ending them with everything they started.
//!
//! There are two ways to start one. [`run`] is for hStack's own tools, such as `git` and `gh`, and
//! for the install commands of a repo. [`run_caged`] is for every worker and every Tier 1, format
//! or hidden test command. Both stop the whole tree of processes when the program ends, when its
//! time is up and when hStack itself must end, so nothing that a program starts outlives it.
//!
//! While a program runs, its [`ChildRecord`] names it on the disk. If hStack is killed, the next
//! hStack that works on the run gives that file to [`stop_leftover`]. The record is the JSON object
//! `{"pid": <number>, "cli": <name>, "started": <seconds since 1970>}`, and the file's time of
//! change is the last sign of life of the hStack that waited. 0.3.1 writes the same, so either
//! program can clean up after the other.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::os::Current;
use crate::os::cage::ReadyCage;
use crate::os::fs::FsError;
use crate::os::stop::Stopped;
use crate::os::system::System;
use crate::types::Ended;

/// How often hStack says that it still waits for a program.
pub const HEARTBEAT: Duration = Duration::from_secs(10);

/// The file that swallows everything written to it and is always empty.
pub const NULL_DEVICE: &str = Current::NULL_DEVICE;

/// All variables that a program gets. It inherits none from hStack.
pub type Env = BTreeMap<String, OsString>;

/// A program to start, and how long it may run.
#[derive(Debug, Clone)]
pub struct Command<'a> {
    /// A path, or a name to look up in the `PATH` of `env`.
    pub program: OsString,
    pub args: Vec<OsString>,
    pub env: &'a Env,
    pub timeout: Duration,
    /// Where it starts, or the folder of hStack itself.
    pub cwd: Option<&'a Path>,
    /// What it can read, or `None` for nothing.
    pub stdin: Option<&'a [u8]>,
    pub until: Until,
    pub record: Option<ChildRecord<'a>>,
}

/// When a program counts as ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Until {
    /// When it has left. What it started is stopped, and its output so far counts.
    #[default]
    Exit,
    /// When it has left and nothing that it started can still write output. So a command that
    /// leaves a program in the background with its output open runs out of time.
    OutputEnds,
}

/// Where a running program is named, so that a later hStack can stop it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChildRecord<'a> {
    pub path: &'a Path,
    /// The name of the program file that will run, such as `claude`, without the cage around it.
    pub name: &'a str,
}

impl<'a> Command<'a> {
    pub fn new(program: impl Into<OsString>, env: &'a Env, timeout: Duration) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env,
            timeout,
            cwd: None,
            stdin: None,
            until: Until::default(),
            record: None,
        }
    }

    #[must_use]
    pub fn args(mut self, args: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    #[must_use]
    pub fn cwd(mut self, folder: &'a Path) -> Self {
        self.cwd = Some(folder);
        self
    }

    #[must_use]
    pub fn stdin(mut self, input: &'a [u8]) -> Self {
        self.stdin = Some(input);
        self
    }

    #[must_use]
    pub fn until(mut self, until: Until) -> Self {
        self.until = until;
        self
    }

    #[must_use]
    pub fn record(mut self, record: ChildRecord<'a>) -> Self {
        self.record = Some(record);
        self
    }
}

/// How a program ended and all that it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub end: Ended,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub duration: Duration,
}

/// Why there is no [`Exit`]. A program that fails or runs out of time is no error here.
#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    /// The program could not start, or its record could not be written.
    #[error("{0}")]
    Start(#[from] FsError),
    /// hStack must end. The program and everything it started are gone already.
    #[error("{0}")]
    Stopped(#[from] Stopped),
}

/// Sees a program while it runs. [`run_caged`] calls it from the thread that waits.
pub trait Watch {
    /// Comes once right after the start and then every [`HEARTBEAT`]. `output` is what the program
    /// wrote to stdout since the last call, and it can end in the middle of a line.
    fn beat(&mut self, pid: u32, output: &[u8]);
}

/// Runs a program without a cage and waits for its end.
///
/// # Errors
///
/// If it cannot start, and if hStack must end.
pub fn run(command: &Command<'_>) -> Result<Exit, ProcessError> {
    let _ = command;
    todo!()
}

/// Runs a program under the rules of a cage and waits for its end.
///
/// # Errors
///
/// If it cannot start, and if hStack must end.
pub fn run_caged(
    command: &Command<'_>,
    cage: &ReadyCage,
    watch: Option<&mut dyn Watch>,
) -> Result<Exit, ProcessError> {
    let _ = (command, cage, watch);
    todo!()
}

/// Whether the name of a leftover program must fit its record too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameCheck {
    /// A worker keeps its name.
    MustMatch,
    /// A command such as `sh -c "exec node"` changes its name, so its number and its start decide.
    Ignore,
}

/// What became of the program that a [`ChildRecord`] names.
#[derive(Debug)]
pub enum Leftover {
    /// There is no record, or none that can be read.
    NoRecord,
    /// It has ended, or a new program has its number.
    Ended,
    Stopped,
    StillRuns(std::io::Error),
}

/// Stops what a killed hStack left running, and deletes the record.
///
/// A number is given to a new process once the old one is gone, so the start time must fit too. A
/// program that ended but left a child behind counts as running if that child started before the
/// last sign of life in the record. If every process of the group started later, nobody can tell
/// whose they are. Then this stops nothing and logs a warning that names the group.
pub fn stop_leftover(record: &Path, name: NameCheck) -> Leftover {
    let _ = (record, name);
    todo!()
}

/// Whether a process with this number runs, no matter whose it is. A system that cannot tell counts
/// it as running.
pub fn is_running(pid: u32) -> bool {
    Current::is_running(pid).unwrap_or(true)
}

/// Looks for a program in the `PATH` of `env`. A name with a folder in it is not looked up there,
/// only checked.
pub fn find_program(name: &str, env: &Env) -> Option<PathBuf> {
    Current::find_program(name, env.get("PATH")?).ok().flatten()
}

/// Which folders of the system a `PATH` ends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemTools {
    /// Only what the system ships. For Git, installs and Tier 1.
    Base,
    /// Also where package managers put programs. For workers and `gh`.
    WithPackages,
}

/// A folder that no `PATH` can hold, because the character between two folders is in its name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{} must not contain '{}'", folder.display(), Current::PATH_SEPARATOR)]
pub struct PathEntryError {
    pub folder: PathBuf,
}

/// Builds a `PATH`: the given folders in their order, then those of the system, each one once.
///
/// # Errors
///
/// Refuses a folder with a `:` in its name, or a `;` on Windows.
pub fn search_path(first: &[&Path], system_tools: SystemTools) -> Result<OsString, PathEntryError> {
    let _ = (first, system_tools);
    todo!()
}
