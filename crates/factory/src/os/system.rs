use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::os::Unsupported;
use crate::os::cage::{Cage, CageError, LoginStore, Probe};
use crate::os::fs::FsError;
use crate::os::process::{Command, SystemTools};
use crate::os::stop::StopSignal;
use crate::types::{DoctorCheck, SandboxAllow};

/// What a system does for programs, files, locks and the user. [`Cages`] is the other half.
///
/// The two are the whole list for a new system. A default body answers [`Unsupported`], so an
/// `impl` can start small and grow. Everything that needs no call of the system, such as the loop
/// that waits for a program, lies in the public modules of [`crate::os`] and is not repeated here.
pub(super) trait System {
    /// The file that swallows everything written to it and is always empty.
    const NULL_DEVICE: &'static str;
    /// The character between two folders of a `PATH`.
    const PATH_SEPARATOR: char;
    /// Where every user may make temporary files, the best one first.
    const SHARED_TEMPORARY: &'static [&'static str];
    /// How far apart two changes of a file must be to get different [`System::change_marks`].
    const CHANGE_STEP: Duration = Duration::ZERO;

    /// The system's own folders with programs.
    fn tool_folders(tools: SystemTools) -> &'static [&'static str];

    /// Starts a program without a cage, so that [`Child::stop_all`] reaches everything it starts.
    ///
    /// The program gets the given variables and no others, and it cannot read from the terminal.
    ///
    /// The error names what could not be found, the program or its folder.
    fn start(command: &Command<'_>) -> Result<Box<dyn Child>, FsError> {
        Err(FsError::new(
            &command.program,
            not_yet("starting a program"),
        ))
    }

    /// Looks for a program by name in the folders of a `PATH`.
    fn find_program(_name: &OsStr, _path: &OsStr) -> io::Result<Option<PathBuf>> {
        Err(not_yet("finding a program"))
    }

    /// Whether a process with this number runs, no matter whose it is.
    fn is_running(_pid: u32) -> io::Result<bool> {
        Err(not_yet("looking for a process"))
    }

    /// Every running process that belongs together with the process `leader`, with it.
    ///
    /// For macOS and Linux that is the process group. A system on which nothing outlives a dead
    /// hStack gives an empty list.
    fn group_of(_leader: u32) -> io::Result<Vec<GroupMember>> {
        Err(not_yet("looking for a leftover process"))
    }

    /// Stops the group that [`System::group_of`] listed.
    fn stop_group(_leader: u32) -> io::Result<()> {
        Err(not_yet("stopping a leftover process"))
    }

    /// Makes a folder that only its owner can open. The parent exists and the folder does not.
    fn create_private_folder(_path: &Path) -> io::Result<()> {
        Err(not_yet("creating a private folder"))
    }

    /// Makes a file that did not exist, for its owner only or for everyone to read. Follows no
    /// link.
    fn create_file(_path: &Path, _for_everyone: bool) -> io::Result<File> {
        Err(not_yet("creating a file"))
    }

    /// Opens `path` below `root`. Fails if a part of it, the first one included, is a link, or if
    /// it is not a plain file with one name.
    fn open_beneath(_root: &Path, _path: &Path) -> io::Result<File> {
        Err(not_yet("reading a file below a folder"))
    }

    /// Copies a folder with everything in it, links as links. Shares the data on the disk if the
    /// disk can, so a copy of a large folder is quick.
    fn copy_folder(_from: &Path, _to: &Path) -> io::Result<()> {
        Err(not_yet("copying a folder"))
    }

    /// Gives a file a second name, unless something has that name already.
    fn link_new(_from: &Path, _to: &Path) -> io::Result<()> {
        Err(not_yet("naming a finished file"))
    }

    /// Makes a link with a name that is free.
    fn make_link(_target: &Path, _link: &Path) -> io::Result<()> {
        Err(not_yet("making a link"))
    }

    /// Makes sure that the names in a folder survive a power cut.
    fn sync_folder(_path: &Path) -> io::Result<()> {
        Err(not_yet("saving a folder"))
    }

    /// Lets the owner change and delete what is in a folder, whatever a tool did to its rights.
    fn make_writable(_folder: &Path) -> io::Result<()> {
        Err(not_yet("changing the rights of a folder"))
    }

    /// Values that change whenever a file, a folder or a link changes, even if someone resets the
    /// time of the last change. Does not follow a link.
    fn change_marks(_path: &Path) -> io::Result<[u64; 4]> {
        Err(not_yet("watching a file"))
    }

    /// Whether both names lead to the same file or folder.
    fn is_same_file(_one: &Path, _other: &Path) -> io::Result<bool> {
        Err(not_yet("comparing two files"))
    }

    /// Opens the file of a lock without following a link, and makes it for its owner only if
    /// `create` is set.
    fn open_lock(_path: &Path, _create: bool) -> io::Result<File> {
        Err(not_yet("a file lock"))
    }

    /// The home folder of a user, or of the one who runs hStack.
    fn home_of(_user: Option<&str>) -> io::Result<PathBuf> {
        Err(not_yet("finding the home folder"))
    }

    /// The login name of the user who runs hStack.
    fn user_name() -> io::Result<String> {
        Err(not_yet("finding the user name"))
    }

    /// Starts to note the signals that ask hStack to end. See [`crate::os::stop::listen`].
    fn listen_for_stop() -> io::Result<()> {
        Err(not_yet("a clean stop"))
    }

    /// Lets each of these signals end hStack at once. See [`crate::os::stop::end_at_once`].
    fn end_at_once(_ctrl_c: u8) -> io::Result<()> {
        Err(not_yet("a stop with an exit code"))
    }

    /// The first signal that came since [`System::listen_for_stop`].
    fn stop_signal() -> Option<StopSignal> {
        None
    }
}

/// How a system confines a program. See [`crate::os::cage`] for what the rules mean.
///
/// The default bodies refuse, so a system without its own `impl` starts no worker and no check.
pub(super) trait Cages {
    /// Characters of a path that could change the meaning of the rules.
    const UNSAFE_IN_PATHS: &'static [char] = &['\0'];
    const IS_SUPPORTED: bool = false;
    /// See [`crate::os::cage::CLAUDE_LOGIN`].
    const CLAUDE_LOGIN: LoginStore = LoginStore::File;
    /// See [`crate::os::cage::HIDDEN_SESSION`].
    const HIDDEN_SESSION: Option<&'static str> = None;

    /// Turns the rules into what this system enforces, and writes its form of them to
    /// `rules_file` plus its own extension.
    fn ready(_cage: &Cage, _rules_file: &Path) -> Result<Box<dyn Confinement>, CageError> {
        Err(CageError::Unsupported(NO_CAGE))
    }

    /// See [`crate::os::cage::clear_leftover`].
    fn clear_leftover(_folder: &Path) {}

    /// See [`crate::os::cage::check`].
    fn check() -> DoctorCheck {
        DoctorCheck {
            name: "sandbox".to_owned(),
            passed: false,
            detail: NO_CAGE.to_string(),
        }
    }

    /// See [`crate::os::cage::run_if_inside`].
    fn run_if_inside() {}

    /// See [`crate::os::cage::prove`].
    fn prove(_allow: &[SandboxAllow], _toolchain: &Path) -> Result<Vec<Probe>, CageError> {
        Err(CageError::Unsupported(NO_CAGE))
    }
}

const NO_CAGE: Unsupported = Unsupported {
    what: "a cage for workers and checks",
};

fn not_yet(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, Unsupported { what })
}

/// The rules of a cage, ready to start programs under. Dropping it takes back what it changed.
pub(super) trait Confinement {
    /// Starts a program as [`System::start`] does, under the rules from its first instruction on.
    fn start(&self, command: &Command<'_>) -> Result<Box<dyn Child>, FsError>;
}

/// A program that hStack started, together with everything that it starts.
pub(super) trait Child {
    fn pid(&self) -> u32;

    /// The name of the program with this number, if that is a part of the cage and stays one.
    fn leader(&self) -> Option<&'static str> {
        None
    }

    /// The way to the program's input. `None` if the command gave none, and after the first call.
    fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>>;

    fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>>;

    fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>>;

    /// Waits at most `limit` for the program to end, and gives its exit code. A signal that ended
    /// it counts as its number below zero.
    fn wait(&mut self, limit: Duration) -> io::Result<Option<i32>>;

    /// Why the cage did not start the program, if it did not. Only asked after
    /// [`Child::stop_all`].
    fn why_not_started(&mut self) -> Option<FsError> {
        None
    }

    /// Ends the program and everything that it started, and waits until none of it is left. Does
    /// nothing if nothing runs. Dropping the value does the same.
    fn stop_all(&mut self);
}

/// A process of a leftover group.
pub(super) struct GroupMember {
    pub(super) pid: u32,
    /// The name of its program file, without the folder.
    pub(super) name: String,
    /// How long it has run.
    pub(super) age: Duration,
}
