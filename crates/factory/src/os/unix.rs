//! What macOS and Linux share: process groups, `flock`, links and the user database.

use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{
    DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink,
};
use std::path::{Component, Path, PathBuf};

use rustix::fs::{CWD, Mode, OFlags, mkfifoat, open, openat};

use crate::os::process::{Command, SystemTools};
use crate::os::stop::StopSignal;
use crate::os::system::{Child, GroupMember, System};

pub(super) struct Unix;

/// Starts `wrapper` with the command behind it, or the command itself if `wrapper` is empty.
///
/// A cage that is a program of its own, such as `sandbox-exec`, is such a wrapper.
pub(super) fn start(wrapper: &[&OsStr], command: &Command<'_>) -> io::Result<Box<dyn Child>> {
    let _ = (wrapper, command);
    todo!("a new session, so that one signal reaches everything it starts")
}

impl System for Unix {
    const NULL_DEVICE: &'static str = "/dev/null";
    const PATH_SEPARATOR: char = ':';

    fn tool_folders(tools: SystemTools) -> &'static [&'static str] {
        match tools {
            SystemTools::Base => &["/usr/bin", "/bin", "/usr/sbin", "/sbin"],
            SystemTools::WithPackages => &[
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/usr/bin",
                "/bin",
                "/usr/sbin",
                "/sbin",
            ],
        }
    }

    fn start(command: &Command<'_>) -> io::Result<Box<dyn Child>> {
        start(&[], command)
    }

    fn find_program(_name: &str, _path: &OsStr) -> io::Result<Option<PathBuf>> {
        todo!()
    }

    fn is_running(_pid: u32) -> io::Result<bool> {
        todo!()
    }

    fn group_of(_leader: u32) -> io::Result<Vec<GroupMember>> {
        todo!()
    }

    fn stop_group(_leader: u32) -> io::Result<()> {
        todo!()
    }

    fn create_private_folder(path: &Path) -> io::Result<()> {
        DirBuilder::new().mode(0o700).create(path)
    }

    fn create_file(path: &Path, for_everyone: bool) -> io::Result<File> {
        let mode = if for_everyone { 0o644 } else { 0o600 };
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(path)
    }

    fn open_beneath(root: &Path, path: &Path) -> io::Result<File> {
        let no_link = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut folder = open(root, no_link | OFlags::DIRECTORY, Mode::empty())?;
        let mut parts = path.components().peekable();
        while let Some(Component::Normal(name)) = parts.next() {
            if parts.peek().is_some() {
                folder = openat(&folder, name, no_link | OFlags::DIRECTORY, Mode::empty())?;
                continue;
            }
            // A pipe that nobody writes to would block the call without NONBLOCK.
            let file = openat(&folder, name, no_link | OFlags::NONBLOCK, Mode::empty())?;
            let file = File::from(file);
            let known = file.metadata()?;
            if known.is_file() && known.nlink() == 1 {
                return Ok(file);
            }
            break;
        }
        Err(io::ErrorKind::InvalidInput.into())
    }

    fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
        Self::create_private_folder(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let (old, new) = (entry.path(), to.join(entry.file_name()));
            let kind = entry.file_type()?;
            if kind.is_dir() {
                Self::copy_folder(&old, &new)?;
            } else if kind.is_symlink() {
                symlink(fs::read_link(&old)?, &new)?;
            } else if kind.is_fifo() {
                // Opening it, as a copy does, would wait for someone who writes to it.
                mkfifoat(CWD, &new, Mode::RUSR | Mode::WUSR)?;
                fs::set_permissions(&new, entry.metadata()?.permissions())?;
            } else {
                // On macOS this makes a clone, which shares its data with the old file.
                fs::copy(&old, &new)?;
            }
        }
        fs::set_permissions(to, fs::metadata(from)?.permissions())
    }

    fn link_new(from: &Path, to: &Path) -> io::Result<()> {
        fs::hard_link(from, to)
    }

    fn sync_folder(path: &Path) -> io::Result<()> {
        File::open(path)?.sync_all()
    }

    fn make_writable(folder: &Path) -> io::Result<()> {
        fs::set_permissions(folder, Permissions::from_mode(0o700))?;
        for entry in fs::read_dir(folder)?.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                // One folder that stays closed must not keep the others closed.
                let _ = Self::make_writable(&entry.path());
            }
        }
        Ok(())
    }

    fn change_marks(path: &Path) -> io::Result<[u64; 4]> {
        let known = fs::symlink_metadata(path)?;
        let nanoseconds =
            |seconds: i64, rest: i64| (seconds * 1_000_000_000 + rest).cast_unsigned();
        Ok([
            known.mode().into(),
            known.size(),
            nanoseconds(known.mtime(), known.mtime_nsec()),
            nanoseconds(known.ctime(), known.ctime_nsec()),
        ])
    }

    fn is_same_file(one: &Path, other: &Path) -> io::Result<bool> {
        let (one, other) = (fs::metadata(one)?, fs::metadata(other)?);
        Ok((one.dev(), one.ino()) == (other.dev(), other.ino()))
    }

    fn open_lock(_path: &Path, _create: bool) -> io::Result<File> {
        todo!()
    }

    fn home_of(_user: Option<&str>) -> io::Result<PathBuf> {
        todo!()
    }

    fn user_name() -> io::Result<String> {
        todo!()
    }

    fn listen_for_stop() -> io::Result<()> {
        todo!()
    }

    fn stop_signal() -> Option<StopSignal> {
        todo!()
    }
}
