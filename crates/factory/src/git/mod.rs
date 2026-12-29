//! Git, always without the owner's config and hooks.
//!
//! hStack keeps a bare copy of each repo, the [`Mirror`]. A builder works in a [`WorkerClone`] that
//! has no remote, and every check runs in a fresh checkout. A worker can write to neither the
//! mirror nor the owner's own checkout.
//!
//! Each step starts the same `git` commands in the same order as 0.3.1. Git gets only a few
//! variables, no home folder and no system or user config. A step that works on files which a
//! worker could change reads the mirror's `.git`, never the one beside those files. Only the commit
//! of a builder reads that one, because the cage keeps the builder from it. Before Git reads the
//! files of a clone, hStack looks through it for a second `.git`.

mod call;
mod clone;
mod deps;
mod mirror;
mod planted;
#[cfg(test)]
mod step_tests;
#[cfg(test)]
pub(crate) mod testing;

use std::fs;
use std::path::{Path, PathBuf};

use call::{args, hide};
pub use clone::WorkerClone;
pub use deps::{DepsCache, copy_cache_dirs};
pub use mirror::{Formatted, Mirror};
pub use planted::Planted;

use crate::os::fs::{FsError, resolve};
use crate::os::process::PathEntryError;
use crate::os::stop::Stopped;
use crate::pystr::{is_space, repr, strip};
use crate::scratch::ScratchError;
use crate::types::{CommitId, ForgeToken, RepoPath, TypesError};

/// Why a step with Git failed. A token never shows in it.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("toolchain_path {0}")]
    Toolchain(#[from] PathEntryError),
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
    /// A push ended without an answer about the commit, so it may be on GitHub or not.
    #[error("{0}")]
    PushUnknown(#[source] Box<Self>),
    #[error("invalid branch name {}", repr(.0))]
    Branch(String),
    /// Something is not as hStack left it, or a rule forbids the step. The text is the whole
    /// message.
    #[error("{0}")]
    Refused(String),
    /// A worker left something in its clone that Git may not meet. Nothing was committed or saved.
    #[error("{0}")]
    Planted(Planted),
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

/// Reads what `git diff --name-status -z` prints. A trailing NUL is optional, and an unknown
/// status letter is left to the gate rules.
///
/// # Errors
///
/// If a status is not ASCII or is empty, and if a record has fewer paths than its status needs.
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
        let asked = self
            .in_checkout(repo)
            .run(args!["config", "--get", "remote.origin.url"])?;
        let url = asked.value();
        if asked.code != 0 || url.is_empty() {
            return refused(format!("{} has no remote.origin.url", repo.display()));
        }
        if url.starts_with('-') {
            let (repo, url) = (repo.display(), repr(&url));
            return refused(format!(
                "{repo} remote.origin.url {url} must not start with '-'"
            ));
        }
        // An address has a `:` in it, and so has a path on Windows, which names its drive.
        if url.starts_with('/') || url.contains(':') {
            return Ok(url);
        }
        let path = resolve(&repo.join(url));
        Ok(path.to_string_lossy().into_owned())
    }

    /// Asks Git whether a branch can have this name.
    ///
    /// # Errors
    ///
    /// [`GitError::Branch`] if not.
    pub fn check_branch(&self, name: &str) -> Result<(), GitError> {
        let is_plain = !name.starts_with('-') && !strip(name).is_empty();
        let ask = || {
            self.call()
                .run(args!["check-ref-format", format!("refs/heads/{name}")])
        };
        if is_plain && ask()?.code == 0 {
            Ok(())
        } else {
            Err(GitError::Branch(name.to_owned()))
        }
    }

    /// Applies a patch to a checkout in which nothing has run yet. Says whether it fits.
    ///
    /// # Errors
    ///
    /// If Git cannot start.
    pub fn apply_patch(&self, checkout: &Path, patch: &Path) -> Result<bool, GitError> {
        // With --index, Git also tracks the files that the patch adds, as it does in a commit.
        let applied = self
            .in_checkout(checkout)
            .run(args!["apply", "--index", "--", patch])?;
        Ok(applied.code == 0)
    }

    /// The commit that a checkout is at.
    fn head_of(&self, checkout: &Path) -> Result<CommitId, GitError> {
        let head =
            self.in_checkout(checkout)
                .checked(args!["rev-parse", "--verify", "HEAD^{commit}"])?;
        commit_id(&head.value(), None)
    }
}

/// The text can hold what Git or a command said, or a name that a worker chose.
fn refused<T>(text: impl AsRef<str>) -> Result<T, GitError> {
    Err(GitError::Refused(hide(text.as_ref(), None)))
}

/// Reads a commit id that Git printed. An error shows the text without `token`.
fn commit_id(text: &str, token: Option<&ForgeToken>) -> Result<CommitId, GitError> {
    text.parse()
        .map_err(|error: TypesError| GitError::Refused(hide(&error.to_string(), token)))
}

/// Refuses a message that is empty or names a second author.
fn check_message(message: &str) -> Result<(), GitError> {
    if strip(message).is_empty() {
        return refused("commit message must not be empty");
    }
    if message.contains('\0') {
        return refused("commit message must not contain a NUL byte");
    }
    if names_second_author(message) {
        return refused("commit message must not carry a Co-Authored-By trailer");
    }
    Ok(())
}

/// Whether a line starts with `Co-Authored-By:`, with any space before it and before the colon.
fn names_second_author(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message
        .match_indices("co-authored-by")
        .any(|(at, trailer)| {
            let before = &message[..at];
            let line = before.trim_end_matches(is_space);
            let after = message[at + trailer.len()..].trim_start_matches(is_space);
            let starts_line = line.is_empty() || before[line.len()..].contains('\n');
            starts_line && after.starts_with(':')
        })
}

fn check_absolute(path: &Path, name: &str) -> Result<(), GitError> {
    if path.is_absolute() {
        Ok(())
    } else {
        let path = path.display();
        refused(format!("{name} {path} must be an absolute path"))
    }
}

fn check_free(path: &Path, what: &str) -> Result<(), GitError> {
    if fs::symlink_metadata(path).is_ok() {
        let path = path.display();
        return refused(format!(
            "{what} {path} already exists; refusing to reuse it"
        ));
    }
    Ok(())
}

/// Makes sure that the folder is a repository of its own. A link or a file with the name `.git`
/// leads Git to another one, with a config that hStack does not know.
fn check_own_repository(folder: &Path) -> Result<(), GitError> {
    if is_folder(&folder.join(".git")) {
        return Ok(());
    }
    let folder = folder.display();
    refused(format!(
        "{folder}/.git must be a real directory, never a linked worktree file"
    ))
}

/// Whether this is a folder and no link to one.
fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|known| known.is_dir())
}

fn create_folder(path: &Path) -> Result<(), GitError> {
    fs::create_dir_all(path).map_err(|source| FsError::new(path, source).into())
}

fn create_parent(path: &Path) -> Result<(), GitError> {
    path.parent().map_or(Ok(()), create_folder)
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
