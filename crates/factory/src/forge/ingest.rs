//! Turning a GitHub issue into a work item spec.
//!
//! From `factory/ingest.py`. The text of an issue comes from outside, so its author must be in
//! `trusted_authors`, and the new spec must read back as exactly the text that went in.

use std::path::PathBuf;

use crate::config::ConfigError;
use crate::forge::ForgeError;
use crate::git::GitError;
use crate::os::fs::FsError;
use crate::types::{HstackHome, Slug};

/// Why there is no spec.
#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    /// The issue breaks a rule, or another spec is in the way. The text is the whole message.
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Config(#[from] ConfigError),
    #[error("{0}")]
    Git(#[from] GitError),
    #[error("{0}")]
    Forge(#[from] ForgeError),
    #[error("{0}")]
    File(#[from] FsError),
}

/// Writes the spec of an issue to `specs/<repo_id>/gh-<number>-<words of the title>.md` in the
/// hStack home, and gives its path.
///
/// A spec with the same text stays as it is. With `refresh`, one with another text is replaced.
///
/// # Errors
///
/// If the issue is closed, a pull request, of a stranger, too long or shows a private path, and if
/// the issue has a spec under another title.
pub fn ingest_github_issue(
    home: &HstackHome,
    repo_id: &Slug,
    issue: u64,
    refresh: bool,
) -> Result<PathBuf, IngestError> {
    let _ = (home, repo_id, issue, refresh);
    todo!()
}
