use crate::os::lock::FileLock;
use crate::store::StoreError;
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
        let _ = (home, repo_id);
        todo!()
    }

    /// Whether another hStack works on the repo now. Makes no file.
    ///
    /// # Errors
    ///
    /// If the lock file is a link or cannot be opened.
    pub fn is_busy(home: &HstackHome, repo_id: &Slug) -> Result<bool, StoreError> {
        let _ = (home, repo_id);
        todo!()
    }
}
