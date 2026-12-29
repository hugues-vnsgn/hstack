//! Files and folders, where one wrong step would follow a link or leave half a file.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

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

/// What is left to do for [`resolve`].
enum Step {
    Walk(PathBuf),
    /// The walk has come to the end of the link at this path.
    EndOf(PathBuf),
}

/// The absolute path without links and without `..`. Parts at the end that do not exist stay as
/// they are, and so does a link that leads back to itself.
///
/// It follows any number of links, because a path that is still a link would pass a rule that
/// refuses what the link leads to. It keeps upper and lower case as they are given, also where the
/// disk does not tell them apart.
pub fn resolve(path: &Path) -> PathBuf {
    let given = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    let given = std::path::absolute(given).unwrap_or_else(|_| given.to_owned());
    let mut real = PathBuf::new();
    // Where each link leads. `None` until the walk has come to its end, so whoever meets it again
    // before that goes round in a circle.
    let mut links: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();
    let mut left = vec![Step::Walk(given)];
    while let Some(step) = left.pop() {
        let next = match step {
            Step::Walk(next) => next,
            Step::EndOf(link) => {
                links.insert(link, Some(real.clone()));
                continue;
            }
        };
        let mut parts = next.components();
        let Some(part) = parts.next() else { continue };
        left.push(Step::Walk(parts.as_path().to_owned()));
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                real.pop();
            }
            Component::Prefix(_) | Component::RootDir => real.push(part),
            Component::Normal(name) => {
                real.push(name);
                match links.get(&real) {
                    Some(Some(end)) => real.clone_from(end),
                    Some(None) => {}
                    None => {
                        if let Ok(target) = fs::read_link(&real) {
                            links.insert(real.clone(), None);
                            left.push(Step::EndOf(real.clone()));
                            left.push(Step::Walk(target));
                            real.pop();
                        }
                    }
                }
            }
        }
    }
    real
}

/// Puts `data` in the place of the file in one step, so that a reader sees the old file or the new
/// one and a crash leaves no half. The folder must exist.
///
/// # Errors
///
/// If the folder takes no new file. Then the old file is still there and nothing else is.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), FsError> {
    replace(path, data, File::sync_all)
}

/// As [`write_atomic`], but a power cut can empty the file. This is quicker by some milliseconds.
pub(super) fn write_atomic_unsaved(path: &Path, data: &[u8]) -> Result<(), FsError> {
    replace(path, data, |_| Ok(()))
}

fn replace(
    path: &Path,
    data: &[u8],
    save: impl FnOnce(&File) -> io::Result<()>,
) -> Result<(), FsError> {
    let failed = |source| FsError::new(path, source);
    let Some(name) = path.file_name() else {
        return Err(failed(io::ErrorKind::InvalidInput.into()));
    };
    let mut temporary = OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}.tmp", random_name()));
    let temporary = path.with_file_name(temporary);
    let mut file = Current::create_file(&temporary, false).map_err(failed)?;
    let written = file
        .write_all(data)
        .and_then(|()| save(&file))
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written.map_err(failed)
}

/// The folder for temporary files: what the user's variables name, or else one of the system.
///
/// It is the first one that takes a file, as in Python. So a variable that is empty, or that names
/// a folder that is gone, does not stop a run in the middle.
pub fn temporary_folder() -> Option<PathBuf> {
    let named = ["TMPDIR", "TEMP", "TMP"]
        .into_iter()
        .filter_map(std::env::var_os)
        .filter(|name| !name.is_empty())
        .map(PathBuf::from);
    first_that_takes_a_file(named.chain(Current::SHARED_TEMPORARY.iter().map(PathBuf::from)))
}

fn first_that_takes_a_file(folders: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    folders
        .filter_map(|folder| std::path::absolute(folder).ok())
        .find(|folder| {
            let probe = folder.join(random_name());
            let Err(error) = create_file(&probe, b"probe", Readers::Owner) else {
                return fs::remove_file(&probe).is_ok();
            };
            // On a full disk the file is there and empty.
            if error.source.kind() == io::ErrorKind::StorageFull {
                let _ = fs::remove_file(&probe);
            }
            false
        })
}

/// 8 hex digits, for a name that nobody else uses.
pub(crate) fn random_name() -> String {
    let mut name = uuid::Uuid::new_v4().simple().to_string();
    name.truncate(8);
    name
}

/// Gives a finished file its real name, unless something has that name. Says whether it did. The
/// old name stays.
///
/// # Errors
///
/// For every reason but the taken name.
pub fn publish(finished: &Path, name: &Path) -> Result<bool, FsError> {
    match Current::link_new(finished, name) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(FsError::new(name, error)),
    }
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
    Current::create_file(path, readers == Readers::Everyone)
        .and_then(|mut file| file.write_all(data))
        .map_err(|source| FsError::new(path, source))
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
    let file = Current::open_beneath(root, path).ok()?;
    let mut data = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut data).ok()?;
    (1..=limit).contains(&data.len()).then_some(data)
}

/// Copies a folder with everything in it to a name that is free, links as links. It takes little
/// time and disk space where the disk can share the data of both. Makes the folders above `to`.
///
/// # Errors
///
/// If `from` is a link or no folder, if something has the name `to`, and if it cannot copy
/// everything. Then it leaves nothing behind.
pub fn copy_folder(from: &Path, to: &Path) -> Result<(), FsError> {
    let refused = |path, kind: io::ErrorKind| Err(FsError::new(path, kind.into()));
    if !fs::symlink_metadata(from).is_ok_and(|known| known.is_dir()) {
        return refused(from, io::ErrorKind::NotADirectory);
    }
    if fs::symlink_metadata(to).is_ok() {
        return refused(to, io::ErrorKind::AlreadyExists);
    }
    if let Some(above) = to.parent() {
        fs::create_dir_all(above).map_err(|source| FsError::new(above, source))?;
    }
    Current::copy_folder(from, to).map_err(|source| {
        remove_folder(to);
        FsError::new(from, source)
    })
}

/// How long [`remove_folder`] tries.
const REMOVE_LIMIT: Duration = Duration::from_secs(10);

/// Deletes a folder with everything in it. Says whether it is gone.
///
/// It tries again for 10 seconds, because a stopped program can still write, and it takes back the
/// write protection that some tools put on their folders. A link stays and counts as gone, because
/// it is not the folder that hStack made.
pub fn remove_folder(folder: &Path) -> bool {
    remove_within(folder, REMOVE_LIMIT)
}

fn remove_within(folder: &Path, limit: Duration) -> bool {
    let is_there = || fs::symlink_metadata(folder).is_ok_and(|known| !known.is_symlink());
    let started = Instant::now();
    while is_there() {
        let _ = fs::remove_dir_all(folder);
        if !is_there() {
            break;
        }
        if started.elapsed() >= limit {
            return false;
        }
        let _ = Current::make_writable(folder);
        thread::sleep(Duration::from_millis(50));
    }
    true
}

/// Whether both names lead to the same file or folder. `false` if one of them leads nowhere.
pub fn is_same_file(one: &Path, other: &Path) -> bool {
    Current::is_same_file(one, other).unwrap_or(false)
}

/// What a folder holds at one moment, to see later whether anything in it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderState {
    entries: BTreeMap<PathBuf, [u64; 4]>,
}

impl FolderState {
    /// # Errors
    ///
    /// If a part of the folder cannot be read.
    pub fn of(folder: &Path) -> Result<Self, FsError> {
        let mut entries = BTreeMap::new();
        let mut left = vec![folder.to_owned()];
        while let Some(at) = left.pop() {
            let failed = |source| FsError::new(&at, source);
            for entry in fs::read_dir(&at).map_err(failed)? {
                let entry = entry.map_err(failed)?;
                let path = entry.path();
                let marks =
                    Current::change_marks(&path).map_err(|source| FsError::new(&path, source))?;
                if entry.file_type().map_err(failed)?.is_dir() {
                    left.push(path.clone());
                }
                let below = path.strip_prefix(folder).unwrap_or(&path).to_owned();
                entries.insert(below, marks);
            }
        }
        // Linux takes the time of a change from a clock that stands still for up to 10 ms. A change
        // that comes now could get the time of the last one, and would then look like no change.
        thread::sleep(Duration::from_millis(20));
        Ok(Self { entries })
    }

    /// The names right below the folder where something was added, changed or removed since `self`,
    /// sorted and each once.
    pub fn changed_in(&self, later: &Self) -> Vec<String> {
        let names: BTreeSet<String> = self
            .entries
            .keys()
            .chain(later.entries.keys())
            .filter(|path| self.entries.get(*path) != later.entries.get(*path))
            .filter_map(|path| path.iter().next())
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        names.into_iter().collect()
    }
}

#[cfg(test)]
#[cfg(unix)]
mod unix_tests;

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
