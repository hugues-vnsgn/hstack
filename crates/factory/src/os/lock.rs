//! Locks that two programs on one computer see, and that end with the program that holds them.
//!
//! 0.3.1 takes the same locks on the same files, so both programs respect each other.

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;

use crate::os::Current;
use crate::os::fs::FsError;
use crate::os::system::System;

/// A lock that this program holds until it drops the value. The file stays.
#[derive(Debug)]
pub struct FileLock {
    file: File,
}

impl FileLock {
    /// Takes the lock, or gives `None` if another program holds it. Makes the file if it is
    /// missing, and lets only its owner open it. The folder must exist.
    ///
    /// # Errors
    ///
    /// If the path is a link, or the file cannot be opened.
    pub fn take(path: &Path) -> Result<Option<Self>, FsError> {
        let file = open(path, true)?;
        Self::if_free(file.try_lock(), file, path)
    }

    /// Waits until the lock is free, and takes it. Makes the file as [`FileLock::take`] does.
    ///
    /// # Errors
    ///
    /// If the path is a link, or the file cannot be opened.
    pub fn wait(path: &Path) -> Result<Self, FsError> {
        let file = open(path, true)?;
        file.lock().map_err(|source| FsError::new(path, source))?;
        Ok(Self { file })
    }

    fn if_free(
        answer: Result<(), TryLockError>,
        file: File,
        path: &Path,
    ) -> Result<Option<Self>, FsError> {
        match answer {
            Ok(()) => Ok(Some(Self { file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(source)) => Err(FsError::new(path, source)),
        }
    }
}

impl Drop for FileLock {
    /// To close the file is not enough, because a program that starts at this moment has it open too
    /// until it runs.
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// Whether another program holds the lock. Makes no file, and a missing one is a free lock.
///
/// # Errors
///
/// If the path is a link, or the file cannot be opened.
pub fn is_taken(path: &Path) -> Result<bool, FsError> {
    match open(path, false) {
        Ok(file) => {
            let lock = FileLock::if_free(file.try_lock_shared(), file, path)?;
            Ok(lock.is_none())
        }
        Err(error) if error.source.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn open(path: &Path, create: bool) -> Result<File, FsError> {
    Current::open_lock(path, create).map_err(|source| FsError::new(path, source))
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;

    use tempfile::tempdir;

    use super::*;
    use crate::os::process::{Command, Env};
    use crate::os::testing::{another_hstack, make_link, mode_of, set_mode, soon};

    /// An hStack home with the folder for locks, and the lock of the repo `widgets` in it.
    fn home() -> (tempfile::TempDir, std::path::PathBuf) {
        let home = tempdir().unwrap();
        std::fs::create_dir(home.path().join("locks")).unwrap();
        let path = home.path().join("locks/widgets.lock");
        (home, path)
    }

    /// Holds a lock until someone kills it, or until its input ends.
    #[test]
    #[ignore = "another test starts it as a process of its own"]
    fn holds_a_lock() {
        if let Some(path) = std::env::var_os("HSTACK_TEST_LOCK") {
            // The lock is free as this process starts.
            let _held = FileLock::take(Path::new(&path))
                .unwrap()
                .expect("a free lock");
            if std::env::var_os("HSTACK_TEST_UNTIL_STDIN_ENDS").is_some() {
                let mut line = String::new();
                let _ = std::io::stdin().read_line(&mut line);
            } else {
                thread::sleep(Duration::from_secs(60));
            }
        }
    }

    #[test]
    fn a_lock_has_one_holder_at_a_time() {
        let (_home, path) = home();
        assert!(!is_taken(&path).unwrap());
        assert!(!path.exists(), "a question makes no file");
        let held = FileLock::take(&path).unwrap().unwrap();
        assert_eq!(mode_of(&path), 0o600);
        assert!(is_taken(&path).unwrap());
        assert!(FileLock::take(&path).unwrap().is_none());
        drop(held);
        assert!(path.exists());
        assert!(!is_taken(&path).unwrap());
        set_mode(&path, 0o644);
        assert!(FileLock::take(&path).unwrap().is_some());
        assert_eq!(mode_of(&path), 0o600);
    }

    #[test]
    fn a_lock_behind_a_link_or_without_a_folder_is_refused() {
        let (home, path) = home();
        let target = home.path().join("target");
        make_link(&target, &path);
        for _ in 0..2 {
            assert!(FileLock::take(&path).is_err());
            assert!(FileLock::wait(&path).is_err());
            assert!(is_taken(&path).is_err());
            // The first time it leads nowhere, the second time to a file.
            std::fs::write(&target, "").unwrap();
        }
        let missing = home.path().join("gone/lock");
        let error = FileLock::take(&missing).unwrap_err();
        assert_eq!(error.source.kind(), io::ErrorKind::NotFound);
        assert!(!is_taken(&missing).unwrap());
    }

    #[test]
    fn a_started_program_does_not_keep_the_lock() {
        let (_home, path) = home();
        let held = FileLock::take(&path).unwrap().unwrap();
        let env = Env::from([("PATH".to_owned(), "/bin".into())]);
        let command = Command::new("sleep", &env, Duration::from_secs(60)).args(["60"]);
        let sleeper = Current::start(&command).unwrap();
        drop(held);
        assert!(FileLock::take(&path).unwrap().is_some());
        drop(sleeper);
    }

    #[test]
    fn who_waits_gets_the_lock_when_its_holder_lets_go() {
        let (_home, path) = home();
        let held = FileLock::take(&path).unwrap().unwrap();
        let is_free = AtomicBool::new(false);
        thread::scope(|scope| {
            let waits = scope.spawn(|| {
                let lock = FileLock::wait(&path).unwrap();
                assert!(is_free.load(Ordering::SeqCst), "it did not wait");
                lock
            });
            thread::sleep(Duration::from_millis(200));
            is_free.store(true, Ordering::SeqCst);
            drop(held);
            let lock = waits.join().unwrap();
            assert!(is_taken(&path).unwrap());
            assert!(FileLock::take(&path).unwrap().is_none());
            drop(lock);
        });
        assert!(!is_taken(&path).unwrap());
    }

    #[test]
    fn another_process_holds_the_lock_that_take_refuses_and_wait_waits_for() {
        let (_home, path) = home();
        let mut holder = another_hstack(module_path!(), "holds_a_lock");
        let mut holder = holder
            .env("HSTACK_TEST_LOCK", &path)
            .env("HSTACK_TEST_UNTIL_STDIN_ENDS", "1")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        assert!(soon(|| is_taken(&path).unwrap()));
        assert!(
            FileLock::take(&path).unwrap().is_none(),
            "another process holds it"
        );
        let is_free = AtomicBool::new(false);
        let lock = thread::scope(|scope| {
            let waits = scope.spawn(|| {
                let lock = FileLock::wait(&path).unwrap();
                assert!(is_free.load(Ordering::SeqCst), "it did not wait");
                lock
            });
            thread::sleep(Duration::from_millis(200));
            is_free.store(true, Ordering::SeqCst);
            drop(holder.stdin.take());
            waits.join().unwrap()
        });
        assert!(is_taken(&path).unwrap());
        assert!(FileLock::take(&path).unwrap().is_none());
        drop(lock);
        assert!(holder.wait().unwrap().success());
        assert!(FileLock::take(&path).unwrap().is_some());
    }

    #[test]
    fn a_killed_holder_frees_its_lock() {
        let (_home, path) = home();
        let mut holder = another_hstack(module_path!(), "holds_a_lock");
        let mut holder = holder.env("HSTACK_TEST_LOCK", &path).spawn().unwrap();
        assert!(soon(|| is_taken(&path).unwrap()));
        holder.kill().unwrap();
        holder.wait().unwrap();
        assert!(FileLock::take(&path).unwrap().is_some());
    }
}
