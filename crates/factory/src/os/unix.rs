//! What macOS and Linux share: process groups, `flock`, links and the user database.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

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

    fn real_path(_path: &Path) -> io::Result<PathBuf> {
        todo!()
    }

    fn create_private_folder(_path: &Path) -> io::Result<()> {
        todo!()
    }

    fn create_file(_path: &Path, _for_everyone: bool) -> io::Result<File> {
        todo!()
    }

    fn open_beneath(_root: &Path, _path: &Path) -> io::Result<File> {
        todo!()
    }

    fn copy_folder(_from: &Path, _to: &Path) -> io::Result<()> {
        todo!("clones on macOS")
    }

    fn link_new(_from: &Path, _to: &Path) -> io::Result<()> {
        todo!()
    }

    fn sync_folder(_path: &Path) -> io::Result<()> {
        todo!()
    }

    fn make_writable(_folder: &Path) -> io::Result<()> {
        todo!()
    }

    fn change_marks(_path: &Path) -> io::Result<[u64; 4]> {
        todo!()
    }

    fn is_same_file(_one: &Path, _other: &Path) -> io::Result<bool> {
        todo!()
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
