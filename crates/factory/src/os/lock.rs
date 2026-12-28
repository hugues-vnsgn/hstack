//! Locks that two programs on one computer see, and that end with the program that holds them.
//!
//! 0.3.1 takes the same locks on the same files, so both programs respect each other.

use std::path::Path;

use crate::os::fs::FsError;

/// A lock that this program holds until it drops the value. The file stays.
#[derive(Debug)]
pub struct FileLock {
    #[expect(dead_code, reason = "closing the file ends the lock")]
    file: std::fs::File,
}

impl FileLock {
    /// Takes the lock, or gives `None` if another program holds it. Makes the file if it is
    /// missing, and lets only its owner open it. The folder must exist.
    ///
    /// # Errors
    ///
    /// If the path is a link, or the file cannot be opened.
    pub fn take(path: &Path) -> Result<Option<Self>, FsError> {
        let _ = path;
        todo!("open with Current::open_lock, then File::try_lock")
    }

    /// Waits until the lock is free, and takes it. Makes the file as [`FileLock::take`] does.
    ///
    /// # Errors
    ///
    /// If the path is a link, or the file cannot be opened.
    pub fn wait(path: &Path) -> Result<Self, FsError> {
        let _ = path;
        todo!("open with Current::open_lock, then File::lock")
    }
}

/// Whether another program holds the lock. Makes no file, and a missing one is a free lock.
///
/// # Errors
///
/// If the path is a link, or the file cannot be opened.
pub fn is_taken(path: &Path) -> Result<bool, FsError> {
    let _ = path;
    todo!("open with Current::open_lock, then File::try_lock_shared")
}
