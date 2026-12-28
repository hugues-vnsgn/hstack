use std::path::{Path, PathBuf};

use crate::git::{DiffEntry, ForgeRemote, Git, GitError};
use crate::scratch::Scratch;
use crate::types::{CommitId, HstackHome, RepoConfig, RepoPath};

/// hStack's own bare copy of a repository, `mirrors/<repo_id>.git` in the hStack home.
///
/// Every commit of a run passes through it, and only hStack writes to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mirror {
    pub(super) path: PathBuf,
    pub(super) git: Git,
}

/// What the format commands changed, once it is in the mirror.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formatted {
    /// The commit with the new files, on no branch. `None` if none of the change's files changed.
    pub commit: Option<CommitId>,
    /// The files in that commit.
    pub files: Vec<RepoPath>,
    /// What else changed, so it is not in the commit.
    pub left_out: Vec<RepoPath>,
}

impl Mirror {
    /// The mirror of a repo that a run has used before. Checks nothing.
    pub fn at(home: &HstackHome, repo: &RepoConfig) -> Self {
        Self {
            path: home.mirror(&repo.repo_id),
            git: Git::new(&repo.toolchain_path),
        }
    }

    /// Makes the mirror if it is missing, and gives it the `origin` that the owner's checkout has
    /// now. A new one starts with the objects of that checkout, so the first fetch is small.
    ///
    /// # Errors
    ///
    /// If something else has that name.
    pub fn ensure(home: &HstackHome, repo: &RepoConfig) -> Result<Self, GitError> {
        let _ = (home, repo);
        todo!()
    }

    /// Makes the mirror ready as [`Mirror::ensure`] does, and fetches the newest commit of a branch
    /// from GitHub.
    ///
    /// # Errors
    ///
    /// If the name is no branch name, and if GitHub gives no such branch.
    pub fn fetch_base(
        home: &HstackHome,
        repo: &RepoConfig,
        branch: &str,
        remote: &ForgeRemote,
    ) -> Result<(Self, CommitId), GitError> {
        let _ = (home, repo, branch, remote);
        todo!()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn git(&self) -> &Git {
        &self.git
    }

    /// The address of its `origin`.
    ///
    /// # Errors
    ///
    /// As [`Git::origin_url`].
    pub fn origin_url(&self) -> Result<String, GitError> {
        self.git.origin_url(&self.path)
    }

    /// The commit of a branch in the mirror.
    ///
    /// # Errors
    ///
    /// If the mirror has no such branch.
    pub fn branch(&self, name: &str) -> Result<CommitId, GitError> {
        let _ = name;
        todo!()
    }

    /// Sets a branch of the mirror to a commit, or deletes it. A missing one is as good as deleted.
    ///
    /// # Errors
    ///
    /// If the mirror does not have the commit.
    pub fn set_branch(&self, name: &str, commit: Option<&CommitId>) -> Result<(), GitError> {
        let _ = (name, commit);
        todo!()
    }

    /// Asks GitHub for the commit of a branch. `None` if it has no such branch.
    ///
    /// # Errors
    ///
    /// If GitHub does not answer. Then nobody knows whether a push arrived.
    pub fn remote_branch(
        &self,
        name: &str,
        remote: &ForgeRemote,
    ) -> Result<Option<CommitId>, GitError> {
        let _ = (name, remote);
        todo!()
    }

    /// Pushes one commit to a branch on GitHub, never with force.
    ///
    /// # Errors
    ///
    /// If the push failed, or if nobody knows how it ended.
    pub fn push(
        &self,
        commit: &CommitId,
        branch: &str,
        remote: &ForgeRemote,
    ) -> Result<(), GitError> {
        let _ = (commit, branch, remote);
        todo!()
    }

    /// The whole diff between two commits as text, with U+FFFD for each byte that is no UTF-8.
    ///
    /// # Errors
    ///
    /// If the mirror does not have both.
    pub fn diff(&self, base: &CommitId, head: &CommitId) -> Result<String, GitError> {
        let _ = (base, head);
        todo!()
    }

    /// The files that differ between two commits. A renamed file is a deleted and a new one.
    ///
    /// # Errors
    ///
    /// If the mirror does not have both.
    pub fn changed_files(
        &self,
        old: &CommitId,
        new: &CommitId,
    ) -> Result<Vec<DiffEntry>, GitError> {
        let _ = (old, new);
        todo!()
    }

    /// The messages of all commits after `base` up to `head`, the newest first.
    ///
    /// # Errors
    ///
    /// If the mirror does not have both.
    pub fn commit_messages(&self, base: &CommitId, head: &CommitId) -> Result<String, GitError> {
        let _ = (base, head);
        todo!()
    }

    /// Whether the mirror has the commit. Git may have deleted one that is on no branch.
    ///
    /// # Errors
    ///
    /// If Git cannot start.
    pub fn has_commit(&self, commit: &CommitId) -> Result<bool, GitError> {
        let _ = commit;
        todo!()
    }

    /// Makes a commit from what the format commands did in a checkout of `head`.
    ///
    /// Only an edited file that stands in `allowed` goes into the commit. What was deleted or is
    /// new is left out, and so is a file that the change does not touch.
    ///
    /// # Errors
    ///
    /// If Git fails, and if the message would name a second author.
    pub fn commit_formatted(
        &self,
        checkout: &Path,
        head: &CommitId,
        allowed: &[RepoPath],
        message: &str,
        scratch: &Scratch,
    ) -> Result<Formatted, GitError> {
        let _ = (checkout, head, allowed, message, scratch);
        todo!()
    }

    /// Makes a checkout of one commit without its history in a folder that does not exist yet.
    ///
    /// With `deps` it gets a copy of each `node_modules` that the cache holds for the lockfiles.
    ///
    /// # Errors
    ///
    /// If the folder exists, and if the commit has something of its own where a copy must go. Then
    /// it leaves no folder behind.
    pub fn checkout(
        &self,
        commit: &CommitId,
        folder: &Path,
        deps: Option<(&super::DepsCache, &[String])>,
    ) -> Result<(), GitError> {
        let _ = (commit, folder, deps);
        todo!()
    }
}
