use std::path::Path;

use crate::git::{GitError, Mirror};
use crate::scratch::Scratch;
use crate::types::CommitId;

/// The repository in which the builder of a run works. It has no remote and shares no file with
/// the mirror. The builder can change everything in it but its `.git`.
#[derive(Debug, Clone, Copy)]
pub struct WorkerClone<'a> {
    pub mirror: &'a Mirror,
    /// Absolute.
    pub path: &'a Path,
    /// The branch of the run, here and in the mirror.
    pub branch: &'a str,
}

impl WorkerClone<'_> {
    /// Makes the clone with its branch at `base`.
    ///
    /// # Errors
    ///
    /// If the folder exists. If Git fails, it leaves no folder behind.
    pub fn create(&self, base: &CommitId) -> Result<(), GitError> {
        let _ = base;
        todo!()
    }

    /// Deletes the clone, if there is one, and makes a new one with its branch at `target`.
    ///
    /// Git reads nothing of the old one, because a worker could write to it.
    ///
    /// # Errors
    ///
    /// If the path is a link, and as [`WorkerClone::create`].
    pub fn reset(&self, target: &CommitId) -> Result<(), GitError> {
        let _ = target;
        todo!()
    }

    /// Commits all edits of the builder and brings the commit into the mirror.
    ///
    /// Gives `None` if there are none, and also if the files are those of `base` again.
    ///
    /// # Errors
    ///
    /// If the clone is not on its branch any more, and if the message would name a second author.
    pub fn commit(&self, base: &CommitId, message: &str) -> Result<Option<CommitId>, GitError> {
        let _ = (base, message);
        todo!()
    }

    /// Keeps the edits of a builder that was stopped, as a commit in the mirror on no branch. Gives
    /// `None` if there are none.
    ///
    /// # Errors
    ///
    /// If Git would leave out a file, for example one that it cannot read. So all edits are kept or
    /// none.
    pub fn save_edits(
        &self,
        head: &CommitId,
        message: &str,
        scratch: &Scratch,
    ) -> Result<Option<CommitId>, GitError> {
        let _ = (head, message, scratch);
        todo!()
    }

    /// Resets the clone to `head` and gives it the files of `saved`, not committed.
    ///
    /// # Errors
    ///
    /// If Git fails. Then the caller has to reset the clone.
    pub fn restore_edits(
        &self,
        head: &CommitId,
        saved: &CommitId,
        scratch: &Scratch,
    ) -> Result<(), GitError> {
        let _ = (head, saved, scratch);
        todo!()
    }
}
