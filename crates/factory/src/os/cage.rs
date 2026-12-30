//! What a worker, a check or a hidden test may do on this computer.
//!
//! A cage says what is allowed, in words that hold on every system. All else is refused, also to
//! every program that the caged one starts. How a system enforces it stays in that system's file.
//!
//! Every cage keeps three promises. A system that cannot keep one of them has no cage:
//!
//! 1. The program reads nothing in the user's home folder but what the cage names. So it sees no
//!    hidden test, no `.ssh` and no token.
//! 2. A worker changes nothing in the `.git` of its workspace. hStack runs Git there later, without
//!    a cage, and Git would run a planted hook. On macOS a worker cannot make another `.git`
//!    either. On Linux it can, and the search in [`crate::git`] finds it before Git reads the
//!    folder.
//! 3. Nothing that the program starts outlives it, because [`super::process::run_caged`] stops it.
//!    That page names the one gap, which 0.3.1 has too. A cage on Linux does not have it.

use std::path::{Component, Path, PathBuf};

use crate::os::fs::FsError;
use crate::os::system::{Cages, Confinement, System};
use crate::os::{Current, CurrentCages, Unsupported};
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
    /// The programs that it may start, by their path and by what a link there leads to. At least
    /// one. macOS refuses every other program. On Linux the others are not there, but nothing stops
    /// the worker from starting a file that it can read or made itself. That one is in the same
    /// cage.
    pub programs: Vec<PathBuf>,
    /// Files elsewhere that it may read. They must exist before [`Cage::ready`], because on Linux it
    /// refuses one that does not.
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
    /// password store itself needs. A cage on Linux has no such login.
    UserHome {
        /// Files in the home folder that it may read.
        read: Vec<PathBuf>,
        /// Lock files in the home folder that it may make, read and change, to renew its login
        /// while another program of the same tool runs.
        locks: Vec<PathBuf>,
    },
}

/// Where `claude` keeps the login of its user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginStore {
    /// In the password store of the system. A worker can read it there, see [`Login::UserHome`].
    Passwords,
    /// In a file in the home folder, beside what renews it. A worker gets [`Login::OwnHome`].
    File,
}

/// Where it is on this system.
pub const CLAUDE_LOGIN: LoginStore = CurrentCages::CLAUDE_LOGIN;

/// The variable that names the folder of the user's desktop session, if a cage hides that folder.
///
/// The password store is reached through it. So a tool outside a cage gets an empty folder there, or
/// it would find another login than a worker does.
pub const HIDDEN_SESSION: Option<&str> = CurrentCages::HIDDEN_SESSION;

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
    #[error("a link in the home of a check needs a path below it, got {}", crate::pystr::repr(.0))]
    LinkOutsideHome(String),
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
    /// The own home of a check gets its [`HomeLink`]s now. Something that has one of these names
    /// already stays, such as a folder from the cache of the repo.
    ///
    /// # Errors
    ///
    /// Refuses a folder that holds the home folder, and a path with a character that the rules
    /// cannot quote. [`CageError::Unsupported`] if this system has no cage yet.
    pub fn ready(&self, rules_file: &Path) -> Result<ReadyCage, CageError> {
        let ready = CurrentCages::ready(self, rules_file).map(ReadyCage)?;
        if let Self::Check(cage) = self {
            let home = cage.tmp.join("home");
            for link in &cage.home_links {
                make_home_link(&home, link)?;
            }
        }
        Ok(ready)
    }
}

/// Makes a link below `home`, unless its place is taken. Follows no link on the way, because what
/// a command left in the cache could lead out of the home.
fn make_home_link(home: &Path, link: &HomeLink) -> Result<(), CageError> {
    let mut parts = link.name.components().peekable();
    let is_below = |part| matches!(part, Component::Normal(_));
    if parts.peek().is_none() || !link.name.components().all(is_below) {
        let name = link.name.to_string_lossy().into_owned();
        return Err(CageError::LinkOutsideHome(name));
    }
    let mut at = home.to_owned();
    std::fs::create_dir_all(&at).map_err(|source| FsError::new(&at, source))?;
    while let Some(part) = parts.next() {
        at.push(part);
        let is_last = parts.peek().is_none();
        match at.symlink_metadata() {
            Ok(known) if known.is_dir() && !is_last => {}
            Ok(_) => break,
            Err(_) if is_last => {
                Current::make_link(&link.target, &at)
                    .map_err(|source| FsError::new(&at, source))?;
            }
            Err(_) => std::fs::create_dir(&at).map_err(|source| FsError::new(&at, source))?,
        }
    }
    Ok(())
}

/// Deletes what the cage of a killed hStack left in the folder of its rules file, but keeps the
/// evidence. On macOS there is nothing.
pub fn clear_leftover(folder: &Path) {
    CurrentCages::clear_leftover(folder);
}

/// Does the work of an hStack that a cage started inside itself, and never returns, if this is one.
/// `main` calls it before all else. On macOS there is none.
pub fn run_if_inside() {
    CurrentCages::run_if_inside();
}

/// Refuses a folder that a program would see if the home folder lies in it.
pub(super) fn refuse_home_inside<'a>(
    home: &Path,
    folders: impl IntoIterator<Item = &'a PathBuf>,
) -> Result<(), CageError> {
    match folders.into_iter().find(|folder| home.starts_with(folder)) {
        Some(folder) => Err(CageError::ExposesHome {
            folder: folder.clone(),
            home: home.to_owned(),
        }),
        None => Ok(()),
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

/// Starts small programs in a cage and says whether it let one work and kept another out of a home
/// folder made for this. `hstack doctor` shows the answer.
///
/// On macOS it tries a [`CheckCage`] and is called `sandbox_exec`. On Linux it tries both cages, is
/// called `sandbox`, and names the commands that repair a missing or forbidden `bwrap`. It fails,
/// and never skips, on a system without a cage.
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

#[cfg(all(test, unix))]
mod tests {
    use std::fs;

    use super::*;
    use crate::os::testing::make_link;

    #[test]
    fn a_link_in_the_home_of_a_check_replaces_nothing_and_leaves_it_nowhere() {
        let folder = tempfile::tempdir().unwrap();
        let root = crate::os::fs::resolve(folder.path());
        let (home, tools, elsewhere) = (root.join("home"), root.join("tools"), root.join("other"));
        for folder in [&home.join(".cached/bin"), &tools, &elsewhere] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(home.join("file"), "from the cache").unwrap();
        make_link(&elsewhere, &home.join("leads-out"));
        let link = |name: &str| {
            let (name, target) = (name.into(), tools.clone());
            make_home_link(&home, &HomeLink { name, target })
        };
        for name in [".rustup", ".cargo/bin", ".rustup", "a/b/c"] {
            link(name).unwrap();
            assert_eq!(home.join(name).read_link().unwrap(), tools, "{name}");
        }
        for name in [
            ".cached",
            ".cached/bin",
            "file",
            "file/bin",
            "leads-out/bin",
        ] {
            link(name).unwrap();
        }
        assert!(
            home.join(".cached/bin")
                .symlink_metadata()
                .unwrap()
                .is_dir()
        );
        assert_eq!(fs::read(home.join("file")).unwrap(), b"from the cache");
        assert_eq!(home.join("leads-out").read_link().unwrap(), elsewhere);
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
        for name in ["", ".", "..", "a/../../b", "/etc"] {
            let refused = link(name).unwrap_err();
            assert!(matches!(refused, CageError::LinkOutsideHome(_)), "{name}");
        }
    }
}
