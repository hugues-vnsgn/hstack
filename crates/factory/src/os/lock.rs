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
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;

    use serde_json::json;
    use tempfile::tempdir;

    use super::*;
    use crate::os::process::{Command, Env};
    use crate::os::testing::{ask_python, make_link, mode_of, python, set_mode};

    /// An hStack home with the folder for locks, and the lock of the repo `widgets` in it.
    fn home() -> (tempfile::TempDir, std::path::PathBuf) {
        let home = tempdir().unwrap();
        std::fs::create_dir(home.path().join("locks")).unwrap();
        let path = home.path().join("locks/widgets.lock");
        (home, path)
    }

    /// A Python program that holds a lock until its input ends.
    fn python_that_holds(take: &str, arg: &Path) -> Child {
        let script = format!(
            "import fcntl, sys; from pathlib import Path; from factory.store import RepoLock\n\
             {take}\nprint('held', flush=True)\nsys.stdin.read()"
        );
        let mut child = python(&script)
            .arg(arg)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        out.read_line(&mut line).unwrap();
        assert_eq!(line, "held\n");
        child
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
    fn python_respects_a_lock_of_this_program() {
        let (home, path) = home();
        let script = "import fcntl, json, sys; from pathlib import Path
from factory.store import RepoLock, RepoLockedError
home = Path(json.loads(sys.argv[1]))
lock = RepoLock(home, 'widgets')
busy = lock.is_busy()
try:
    lock.acquire()
    taken = True
except RepoLockedError:
    taken = False
with lock.path.open('a') as file:
    try:
        lock.release()
        fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        promotes = True
    except BlockingIOError:
        promotes = False
print(json.dumps([busy, taken, promotes]))";
        let ask = || ask_python(script, &json!(home.path()));
        let held = FileLock::take(&path).unwrap().unwrap();
        assert_eq!(ask(), json!([true, false, false]));
        drop(held);
        assert_eq!(ask(), json!([false, true, true]));
        let waited = FileLock::wait(&path).unwrap();
        assert_eq!(ask(), json!([true, false, false]));
        drop(waited);
    }

    #[test]
    fn this_program_respects_a_lock_of_python() {
        let (home, path) = home();
        for (take, arg) in [
            (
                "lock = RepoLock(Path(sys.argv[1]), 'widgets').acquire()",
                home.path(),
            ),
            // How the dependency cache takes its lock.
            (
                "lock = open(sys.argv[1], 'a'); fcntl.flock(lock, fcntl.LOCK_EX)",
                &path,
            ),
        ] {
            let mut holder = python_that_holds(take, arg);
            assert!(is_taken(&path).unwrap());
            assert!(FileLock::take(&path).unwrap().is_none());
            let is_free = AtomicBool::new(false);
            thread::scope(|scope| {
                let waits = scope.spawn(|| {
                    let lock = FileLock::wait(&path).unwrap();
                    assert!(is_free.load(Ordering::SeqCst), "it did not wait");
                    lock
                });
                thread::sleep(Duration::from_millis(200));
                is_free.store(true, Ordering::SeqCst);
                drop(holder.stdin.take());
                let lock = waits.join().unwrap();
                assert!(is_taken(&path).unwrap());
                drop(lock);
            });
            assert!(holder.wait().unwrap().success());
        }
    }

    #[test]
    fn a_killed_holder_frees_its_lock() {
        let (home, path) = home();
        let take = "lock = RepoLock(Path(sys.argv[1]), 'widgets').acquire()";
        let mut holder = python_that_holds(take, home.path());
        assert!(is_taken(&path).unwrap());
        holder.kill().unwrap();
        holder.wait().unwrap();
        assert!(FileLock::take(&path).unwrap().is_some());
    }
}
