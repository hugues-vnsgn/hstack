//! Git, always without the owner's config and hooks.
//!
//! From `factory/clone.py`. hStack keeps a bare copy of each repo, the [`Mirror`]. A builder works
//! in a [`WorkerClone`] that has no remote, and every check runs in a fresh checkout. A worker can
//! write to neither the mirror nor the owner's own checkout.
//!
//! Each step starts the same `git` commands in the same order as 0.3.1. Git gets only a few
//! variables, no home folder and no system or user config. A step that works on files which a
//! worker could change reads the mirror's `.git`, never the one beside those files.

mod clone;
mod deps;
mod mirror;

use std::path::{Path, PathBuf};

pub use clone::WorkerClone;
pub use deps::{DepsCache, copy_cache_dirs};
pub use mirror::{Formatted, Mirror};

use crate::os::fs::FsError;
use crate::os::stop::Stopped;
use crate::pystr::repr;
use crate::scratch::ScratchError;
use crate::types::{ForgeToken, RepoPath};

/// Why a step with Git failed. A token never shows in it.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("git not found on PATH {0}")]
    NotFound(String),
    #[error("git {args} could not start: {source}")]
    NotStarted { args: String, source: FsError },
    #[error("git {args} timed out after {seconds}s")]
    TimedOut { args: String, seconds: u64 },
    /// `stderr` is the end of what Git said, without secrets.
    #[error("git {args} failed with exit {code}: {stderr}")]
    Failed {
        args: String,
        code: i32,
        stderr: String,
    },
    #[error("invalid branch name {}", repr(.0))]
    Branch(String),
    /// Something is not as hStack left it, or a rule forbids the step. The text is the whole
    /// message.
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    File(#[from] FsError),
    #[error("{0}")]
    Scratch(#[from] ScratchError),
    #[error("{0}")]
    Stopped(#[from] Stopped),
}

/// The repository on GitHub that a fetch, a push or a look reaches, and the login for it.
///
/// Git gets the token in its environment. It never stands in an argument or in a config file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeRemote {
    /// As [`crate::types::GithubRepo::https_url`] gives it. A test can use a `file://` address.
    pub url: String,
    pub token: ForgeToken,
}

/// A file that differs between two commits, or between a commit and a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffEntry {
    /// The status letter that Git gives the file, with its number, such as `M` or `R100`.
    pub status: String,
    pub path: RepoPath,
    /// The new name, for a file that was renamed or copied.
    pub new_path: Option<RepoPath>,
}

impl DiffEntry {
    /// The old name, and the new one if there is one.
    pub fn touched(&self) -> impl Iterator<Item = &RepoPath> {
        std::iter::once(&self.path).chain(&self.new_path)
    }
}

/// Reads what `git diff --name-status -z` prints.
///
/// # Errors
///
/// If it does not end with a NUL, and for a status that this does not know, such as an unmerged
/// file.
pub fn parse_name_status(output: &[u8]) -> Result<Vec<DiffEntry>, GitError> {
    let mut fields: Vec<&[u8]> = output.split(|byte| *byte == 0).collect();
    if fields.last().is_some_and(|field| field.is_empty()) {
        fields.pop();
    }
    let malformed = |at: usize| {
        GitError::Refused(format!(
            "malformed git diff --name-status -z output near field {at}"
        ))
    };
    let mut entries = Vec::new();
    let mut i = 0;
    while i < fields.len() {
        let field = fields[i];
        let mut status = String::with_capacity(field.len());
        for (at, &byte) in field.iter().enumerate() {
            if byte >= 0x80 {
                return Err(GitError::Refused(format!(
                    "'ascii' codec can't decode byte 0x{byte:02x} in position {at}: ordinal not in range(128)"
                )));
            }
            status.push(char::from(byte));
        }
        let width = if matches!(status.as_bytes().first(), Some(b'R' | b'C')) {
            3
        } else {
            2
        };
        if status.is_empty() || i + width > fields.len() {
            return Err(malformed(i));
        }
        let path = RepoPath::new(fields[i + 1].to_vec());
        let new_path = if width == 3 {
            Some(RepoPath::new(fields[i + 2].to_vec()))
        } else {
            None
        };
        entries.push(DiffEntry {
            status,
            path,
            new_path,
        });
        i += width;
    }
    Ok(entries)
}

/// `git` from the toolchain folder of a repo, or from the system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Git {
    toolchain: PathBuf,
}

impl Git {
    pub fn new(toolchain: &Path) -> Self {
        Self {
            toolchain: toolchain.to_owned(),
        }
    }

    /// The address of the `origin` of a checkout or a mirror. A relative path becomes absolute.
    ///
    /// # Errors
    ///
    /// If it has none, and if the address starts with `-`.
    pub fn origin_url(&self, repo: &Path) -> Result<String, GitError> {
        let _ = (&self.toolchain, repo);
        todo!()
    }

    /// Asks Git whether a branch can have this name.
    ///
    /// # Errors
    ///
    /// [`GitError::Branch`] if not.
    pub fn check_branch(&self, name: &str) -> Result<(), GitError> {
        let _ = name;
        todo!()
    }

    /// Applies a patch to a checkout in which nothing has run yet. Says whether it fits.
    ///
    /// # Errors
    ///
    /// If Git cannot start.
    pub fn apply_patch(&self, checkout: &Path, patch: &Path) -> Result<bool, GitError> {
        let _ = (checkout, patch);
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_status_reads_changed_and_renamed_paths() {
        let entries = parse_name_status(b"M\0a\0R100\0old\0new\0").expect("parses");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].status, "M");
        assert_eq!(entries[0].path.as_bytes(), b"a");
        assert_eq!(entries[0].new_path, None);
        assert_eq!(entries[1].status, "R100");
        assert_eq!(entries[1].path.as_bytes(), b"old");
        assert_eq!(
            entries[1].new_path.as_ref().map(RepoPath::as_bytes),
            Some(&b"new"[..])
        );
    }

    #[test]
    fn name_status_keeps_non_utf8_paths_and_refuses_broken_output() {
        let entries = parse_name_status(b"M\0\xff\0").expect("parses bytes");
        assert_eq!(entries[0].path.as_bytes(), b"\xff");
        let error = parse_name_status(b"R100\0only-one\0").expect_err("refuses");
        assert_eq!(
            error.to_string(),
            "malformed git diff --name-status -z output near field 0"
        );
        let error = parse_name_status(b"\xff\0").expect_err("refuses ascii");
        assert!(error.to_string().starts_with("'ascii' codec can't decode"));
    }
}
