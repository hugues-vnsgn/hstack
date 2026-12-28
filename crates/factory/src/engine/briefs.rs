//! What hStack tells a worker. The words are part of the behavior, so they are those of 0.3.1.

use std::path::PathBuf;

use crate::git::DiffEntry;
use crate::types::{AllowedBaseFailure, CommitId, ReviewKind, WorkItemSpec};

/// The brief of a builder.
#[derive(Debug, Clone, Copy)]
pub struct BuilderBrief<'a> {
    pub spec: &'a WorkItemSpec,
    /// Why the last commit failed, in a fix round.
    pub feedback: Option<&'a str>,
    pub base_failures: &'a [AllowedBaseFailure],
    /// The tools that the last attempt was refused.
    pub refused_tools: &'a [String],
    pub read_only_dirs: &'a [PathBuf],
    /// The edits of an earlier attempt that was cut off. They are in the clone.
    pub unfinished: &'a [DiffEntry],
}

impl BuilderBrief<'_> {
    pub fn text(&self) -> String {
        let _ = self;
        todo!()
    }
}

/// The brief of a verifier.
#[derive(Debug, Clone, Copy)]
pub struct VerifierBrief<'a> {
    pub spec: &'a WorkItemSpec,
    /// The whole diff from the base to `head`.
    pub diff: &'a str,
    pub tier1_summary: &'a str,
    pub head: &'a CommitId,
    pub base_failures: &'a [AllowedBaseFailure],
    pub review: ReviewKind,
    /// Whether it starts in the files of the commit. If not, it has only this text.
    pub reads_checkout: bool,
    pub read_only_dirs: &'a [PathBuf],
}

impl VerifierBrief<'_> {
    pub fn text(&self) -> String {
        let _ = self;
        todo!()
    }
}
