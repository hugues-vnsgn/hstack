//! Files and folders, where one wrong step would follow a link or leave half a file.

use std::io;
use std::path::{Path, PathBuf};

use crate::os::Current;
use crate::os::system::System;

/// A call on a file or folder that failed.
///
/// It shows as Python shows an `OSError`, so messages stay those of 0.3.1:
/// `[Errno 2] No such file or directory: '/x'`.
#[derive(Debug)]
pub struct FsError {
    pub path: PathBuf,
    pub source: io::Error,
}

impl FsError {
    pub fn new(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self {
            path: path.into(),
            source,
        }
    }

    /// Only what went wrong, such as `No such file or directory`.
    pub fn reason(&self) -> String {
        let shown = self.source.to_string();
        match self.source.raw_os_error() {
            Some(code) => shown.replace(&format!(" (os error {code})"), ""),
            None => shown,
        }
    }
}

impl std::fmt::Display for FsError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(code) = self.source.raw_os_error() {
            write!(out, "[Errno {code}] ")?;
        }
        let path = crate::pystr::repr(&self.path.to_string_lossy());
        write!(out, "{}: {path}", self.reason())
    }
}

impl std::error::Error for FsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// Where the systems keep temporary files. Text with such a path in it tells about a computer, so
/// `text::private_paths` hides the paths of every system on each of them.
pub const TEMPORARY_FOLDERS: [&str; 4] = [
    "/tmp",
    "/private/tmp",
    "/var/folders",
    "/private/var/folders",
];

/// The absolute path without links and without `..`. Parts at the end that do not exist stay as
/// they are.
pub fn resolve(path: &Path) -> PathBuf {
    let _ = path;
    todo!()
}

/// Puts `data` in the place of the file in one step, so that a reader sees the old file or the new
/// one and a crash leaves no half. The folder must exist.
///
/// # Errors
///
/// If the folder takes no new file. Then the old file is still there and nothing else is.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), FsError> {
    let _ = (path, data);
    todo!()
}

/// Gives a finished file its real name, unless something has that name. Says whether it did. The
/// old name stays.
///
/// # Errors
///
/// For every reason but the taken name.
pub fn publish(finished: &Path, name: &Path) -> Result<bool, FsError> {
    let _ = (finished, name);
    todo!()
}

/// Makes sure that the names in a folder survive a power cut.
///
/// # Errors
///
/// If the folder cannot be opened or saved.
pub fn sync_folder(folder: &Path) -> Result<(), FsError> {
    Current::sync_folder(folder).map_err(|source| FsError::new(folder, source))
}

/// Who may read a new file. Only the owner may change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readers {
    Owner,
    Everyone,
}

/// Writes a file that did not exist.
///
/// # Errors
///
/// If something has that name, even a link that leads nowhere.
pub fn create_file(path: &Path, data: &[u8], readers: Readers) -> Result<(), FsError> {
    let _ = (path, data, readers);
    todo!()
}

/// Makes a folder that only its owner can open. The parent must exist.
///
/// # Errors
///
/// If something has that name.
pub fn create_private_folder(path: &Path) -> Result<(), FsError> {
    Current::create_private_folder(path).map_err(|source| FsError::new(path, source))
}

/// Reads a file that a worker could have replaced. `path` is relative to `root`.
///
/// Gives `None` if any part of the path is a link, if it is not a plain file with a single name, if
/// it is empty and if it is longer than `limit` bytes.
pub fn read_beneath(root: &Path, path: &Path, limit: usize) -> Option<Vec<u8>> {
    let _ = (root, path, limit);
    todo!()
}

/// Copies a folder with everything in it to a name that is free, links as links. It takes little
/// time and disk space where the disk can share the data of both.
///
/// # Errors
///
/// If it cannot copy everything. Then it leaves nothing behind.
pub fn copy_folder(from: &Path, to: &Path) -> Result<(), FsError> {
    let _ = (from, to);
    todo!()
}

/// Deletes a folder with everything in it. Says whether it is gone.
///
/// It tries again for 10 seconds, because a stopped program can still write, and it takes back the
/// write protection that some tools put on their folders. A link stays, because it is not the
/// folder that hStack made.
pub fn remove_folder(folder: &Path) -> bool {
    let _ = folder;
    todo!()
}

/// Whether both names lead to the same file or folder. `false` if one of them leads nowhere.
pub fn is_same_file(one: &Path, other: &Path) -> bool {
    Current::is_same_file(one, other).unwrap_or(false)
}

/// What a folder holds at one moment, to see later whether anything in it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderState {
    entries: std::collections::BTreeMap<PathBuf, [u64; 4]>,
}

impl FolderState {
    /// # Errors
    ///
    /// If a part of the folder cannot be read.
    pub fn of(folder: &Path) -> Result<Self, FsError> {
        let _ = folder;
        todo!("walk without following links, with Current::change_marks for each entry")
    }

    /// The names right below the folder where something was added, changed or removed since `self`,
    /// sorted and each once.
    pub fn changed_in(&self, later: &Self) -> Vec<String> {
        let _ = (&self.entries, later);
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_shows_as_python_shows_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("it's gone");
        let error = FsError::new(&path, std::fs::read(&path).unwrap_err());
        assert_eq!(error.reason(), "No such file or directory");
        assert_eq!(
            error.to_string(),
            format!(
                "[Errno 2] No such file or directory: \"{}\"",
                path.display()
            )
        );
        let own = FsError::new("a", io::Error::other("no luck"));
        assert_eq!(own.to_string(), "no luck: 'a'");
    }
}
