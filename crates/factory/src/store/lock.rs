use std::fs;

use crate::os::fs::{FsError, create_private_folder};
use crate::os::lock::{FileLock, is_taken};
use crate::store::{StoreError, file};
use crate::types::{HstackHome, Slug};

/// The lock of a repo, `locks/<repo_id>.lock`. While a value of this lives, no other hStack can
/// work on a run of the repo, 0.3.1 included.
#[derive(Debug)]
pub struct RepoLock {
    #[expect(dead_code, reason = "dropping it ends the lock")]
    file: FileLock,
}

impl RepoLock {
    /// # Errors
    ///
    /// [`StoreError::Locked`] at once if another hStack has it. It never waits.
    pub fn acquire(home: &HstackHome, repo_id: &Slug) -> Result<Self, StoreError> {
        let (locks, path) = (home.locks(), lock_file(home, repo_id));
        let failed = |source| cannot_open(home, repo_id, source);
        file::refuse_link(&locks)?;
        fs::create_dir_all(home.root())
            .map_err(|source| failed(FsError::new(home.root(), source)))?;
        if let Err(error) = create_private_folder(&locks)
            && !locks.is_dir()
        {
            return Err(failed(error));
        }
        file::refuse_link(&path)?;
        match FileLock::take(&path).map_err(failed)? {
            Some(file) => Ok(Self { file }),
            None => Err(StoreError::Locked {
                repo_id: repo_id.clone(),
                path,
            }),
        }
    }

    /// Whether another hStack works on the repo now. Makes no file.
    ///
    /// # Errors
    ///
    /// If the lock file is a link or cannot be opened.
    pub fn is_busy(home: &HstackHome, repo_id: &Slug) -> Result<bool, StoreError> {
        file::refuse_link(&home.locks())?;
        is_taken(&lock_file(home, repo_id)).map_err(|source| cannot_open(home, repo_id, source))
    }
}

fn lock_file(home: &HstackHome, repo_id: &Slug) -> std::path::PathBuf {
    home.locks().join(format!("{repo_id}.lock"))
}

fn cannot_open(home: &HstackHome, repo_id: &Slug, source: FsError) -> StoreError {
    let path = lock_file(home, repo_id);
    StoreError::File {
        task: format!("cannot open repo lock {}", path.display()),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::testing::{make_link, mode_of};
    use crate::store::testing::new_home;

    fn widgets() -> Slug {
        "widgets".parse().unwrap()
    }

    #[test]
    fn a_repo_has_one_holder_at_a_time() {
        let (_folder, home) = new_home();
        let (widgets, gadgets) = (widgets(), "gadgets".parse().unwrap());
        assert!(!RepoLock::is_busy(&home, &widgets).unwrap());
        assert!(!home.root().exists(), "a question makes no file");
        let held = RepoLock::acquire(&home, &widgets).unwrap();
        let path = home.locks().join("widgets.lock");
        assert_eq!((mode_of(&home.locks()), mode_of(&path)), (0o700, 0o600));
        assert!(RepoLock::is_busy(&home, &widgets).unwrap());
        assert!(!RepoLock::is_busy(&home, &gadgets).unwrap());
        let refused = RepoLock::acquire(&home, &widgets).unwrap_err();
        assert!(matches!(refused, StoreError::Locked { .. }));
        assert_eq!(
            refused.to_string(),
            format!("repo widgets is locked by another run: {}", path.display())
        );
        RepoLock::acquire(&home, &gadgets).unwrap();
        drop(held);
        assert!(!RepoLock::is_busy(&home, &widgets).unwrap());
        RepoLock::acquire(&home, &widgets).unwrap();
    }

    #[test]
    fn a_link_in_the_place_of_the_lock_or_its_folder_is_refused() {
        for name in ["locks", "locks/widgets.lock"] {
            let (folder, home) = new_home();
            let outside = folder.path().join("outside");
            fs::create_dir(&outside).unwrap();
            let link = home.root().join(name);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            let target = if name == "locks" { "" } else { "target" };
            make_link(&outside.join(target), &link);
            let refused = RepoLock::acquire(&home, &widgets()).unwrap_err();
            assert_eq!(
                refused.to_string(),
                format!("{} is a symlink; refusing to follow it", link.display())
            );
            RepoLock::is_busy(&home, &widgets()).unwrap_err();
            assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        }
    }

    #[test]
    fn a_file_in_the_place_of_the_folder_is_an_error() {
        let (_folder, home) = new_home();
        fs::create_dir(home.root()).unwrap();
        fs::write(home.locks(), "").unwrap();
        let refused = RepoLock::acquire(&home, &widgets()).unwrap_err();
        let start = format!("cannot open repo lock {}", home.locks().display());
        assert!(refused.to_string().starts_with(&start), "{refused}");
    }
}
