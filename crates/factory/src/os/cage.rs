//! What a worker, a check or a hidden test may do on this computer.
//!
//! A cage says what is allowed, in words that hold on every system. All else is refused, also to
//! every program that the caged one starts. How a system enforces it stays in that system's file.
//!
//! Every cage keeps three promises. A system that cannot keep one of them has no cage:
//!
//! 1. The program reads nothing in the user's home folder but what the cage names. So it sees no
//!    hidden test, no `.ssh` and no token.
//! 2. A worker changes nothing in a folder called `.git` and brings none in, not even by copying or
//!    moving a folder that holds one. hStack runs Git there later, without a cage, and Git would
//!    run a planted hook.
//! 3. Nothing that the program starts outlives it, because [`super::process::run_caged`] stops it.
//!    That page names the one gap, which 0.3.1 has too.

use std::path::{Path, PathBuf};

use crate::os::fs::FsError;
use crate::os::system::{Cages, Confinement};
use crate::os::{CurrentCages, Unsupported};
use crate::types::{DoctorCheck, SandboxAllow};

/// The rules for one start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cage {
    Worker(WorkerCage),
    Check(CheckCage),
}

/// The rules for `claude` or `agy`. It may reach port 443 of any computer, and nothing else of the
/// network that this does not name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerCage {
    /// The folder that it works in. It cannot rename or delete the folder itself.
    pub workspace: PathBuf,
    pub workspace_access: Access,
    /// A folder of its own for temporary files, which it may change.
    pub tmp: PathBuf,
    /// Its `HOME`. Neither `workspace` nor `tmp` nor a folder of `read_dirs` may hold it.
    pub home: PathBuf,
    pub login: Login,
    /// The only programs that it may start, by their path and by what a link there leads to. At
    /// least one.
    pub programs: Vec<PathBuf>,
    /// Files elsewhere that it may read.
    pub read_files: Vec<PathBuf>,
    /// Folders elsewhere that it may read, with everything in them.
    pub read_dirs: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    ReadWrite,
}

/// How a worker proves who it is to its vendor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Login {
    /// `home` is a folder that hStack made for this one start and put a copy of the login in. The
    /// worker may change everything in it, and it may listen on this computer's own address, which
    /// its login needs. It cannot use the password store of the system.
    OwnHome,
    /// `home` is the user's. The worker may use the password store of the system, and open Unix
    /// sockets below `tmp`. Of the home folder it gets only what is named here and what the
    /// password store itself needs.
    UserHome {
        /// Files in the home folder that it may read.
        read: Vec<PathBuf>,
        /// Lock files in the home folder that it may make, read and change, to renew its login
        /// while another program of the same tool runs.
        locks: Vec<PathBuf>,
    },
}

/// The rules for a command of a repo: Tier 1, a formatter or a hidden test.
///
/// It may start any program. On macOS it reads everything outside `hidden_home`, on Linux only the
/// programs and settings of the system and what this names. It may write only below `checkout` and
/// `tmp`, and it has no network. `allow` adds what the repo config asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckCage {
    pub checkout: PathBuf,
    pub tmp: PathBuf,
    /// The user's home folder. The command can read nothing in it but `checkout` and `tmp`, if they
    /// lie there. Neither of them may hold it.
    pub hidden_home: PathBuf,
    /// Folders elsewhere that it may read, with everything in them. None of them may hold
    /// `hidden_home`.
    pub read_dirs: Vec<PathBuf>,
    /// The same folders under the names that the user wrote below the home folder. Each becomes a
    /// link in the command's own home, which is `home` in `tmp`.
    pub home_links: Vec<HomeLink>,
    pub allow: Vec<SandboxAllow>,
}

/// A link in the own home of a command, so that a tool finds its folder there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeLink {
    /// Where it lies below the home, such as `.rustup`.
    pub name: PathBuf,
    /// The real folder.
    pub target: PathBuf,
}

/// Rules that this system enforces on every program that [`super::process::run_caged`] starts under
/// them. Dropping it takes back what the system had to change for them.
pub struct ReadyCage(pub(super) Box<dyn Confinement>);

/// Why there is no cage. Then nothing starts.
#[derive(Debug, thiserror::Error)]
pub enum CageError {
    #[error("{0}")]
    Unsupported(#[from] Unsupported),
    #[error("a worker profile needs at least one binary")]
    NoProgram,
    #[error("a rule of a sandbox profile needs at least one path")]
    NoPath,
    #[error("path {} contains a character unsafe in a sandbox profile", crate::pystr::repr(.0))]
    UnsafePath(String),
    #[error("sandbox root {} would expose the home directory {}", folder.display(), home.display())]
    ExposesHome { folder: PathBuf, home: PathBuf },
    /// A file that the rules need could not be read or written.
    #[error("{0}")]
    File(#[from] FsError),
    /// The system did not answer a question that the rules depend on.
    #[error("{0}")]
    System(String),
}

impl Cage {
    /// Turns the rules into what this system enforces.
    ///
    /// `rules_file` is a path without an extension. The system writes its form of the rules there
    /// and adds its own extension, such as `worker.sb` on macOS. With a worker they stay as
    /// evidence of the attempt.
    ///
    /// # Errors
    ///
    /// Refuses a folder that holds the home folder, and a path with a character that the rules
    /// cannot quote. [`CageError::Unsupported`] if this system has no cage yet.
    pub fn ready(&self, rules_file: &Path) -> Result<ReadyCage, CageError> {
        CurrentCages::ready(self, rules_file).map(ReadyCage)
    }
}

/// Whether this system has a cage at all. If not, no worker and no check can start.
pub const IS_SUPPORTED: bool = CurrentCages::IS_SUPPORTED;

/// Refuses a path with a character that the rules of a cage could not quote.
///
/// # Errors
///
/// [`CageError::UnsafePath`].
pub fn check_path(path: &Path) -> Result<(), CageError> {
    match path.to_str() {
        Some(text) if !text.contains(CurrentCages::UNSAFE_IN_PATHS) => Ok(()),
        _ => Err(CageError::UnsafePath(path.to_string_lossy().into_owned())),
    }
}

/// Starts two small programs in a [`CheckCage`] and says whether it let one work and kept the other
/// out of a home folder made for this. `hstack doctor` shows the answer.
///
/// Fails, and never skips, on a system without a cage. On macOS the check is called `sandbox_exec`.
pub fn check() -> DoctorCheck {
    CurrentCages::check()
}

/// One attempt to break out of a cage, or to do what it allows. `passed` means that the cage held.
pub type Probe = DoctorCheck;

/// Tries to break out of a [`CheckCage`] around the real home folder: to read logins and keys, to
/// write in the home folder and among the system's programs, and to use the network, the clipboard
/// and other programs. Only the live tests call it.
///
/// # Errors
///
/// If the cage could not be made. A probe that got through is no error but a failed check.
pub fn prove(allow: &[SandboxAllow], toolchain: &Path) -> Result<Vec<Probe>, CageError> {
    CurrentCages::prove(allow, toolchain)
}
