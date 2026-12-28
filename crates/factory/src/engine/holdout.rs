use crate::engine::EngineError;
use crate::git::{DepsCache, Mirror};
use crate::scratch::Scratch;
use crate::types::{
    CommitId, HoldoutCheck, HoldoutOutcome, HoldoutSet, HstackHome, RepoConfig, Slug,
};

/// Runs a hidden test set on the base of a repo, alone and with each reference patch. Leaves no run
/// in the ledger.
///
/// `base_branch` is that of the repo config if it is `None`.
///
/// # Errors
///
/// If the set or the config is not usable, if another run holds the repo, and if the base cannot be
/// fetched.
pub fn check_holdout(
    home: &HstackHome,
    repo_id: &Slug,
    name: &Slug,
    base_branch: Option<&str>,
) -> Result<HoldoutCheck, EngineError> {
    let _ = (home, repo_id, name, base_branch);
    todo!("in Scratch::for_holdout_check, whose folder below runs/ goes away if it is empty")
}

/// Where a hidden test set runs: a repo, the commit, and its dependencies.
#[expect(
    dead_code,
    reason = "check_holdout and the steps of a run build it with their bodies"
)]
#[derive(Debug, Clone, Copy)]
pub(super) struct HoldoutRoom<'a> {
    pub(super) home: &'a HstackHome,
    pub(super) repo: &'a RepoConfig,
    pub(super) mirror: &'a Mirror,
    pub(super) deps: Option<&'a DepsCache>,
    pub(super) commit: &'a CommitId,
    pub(super) scratch: &'a Scratch,
}

#[expect(
    dead_code,
    reason = "check_holdout and the steps of a run call it with their bodies"
)]
impl HoldoutRoom<'_> {
    /// Runs a set on the commit, with `patch` applied to it first if there is one.
    ///
    /// A patch that does not fit counts as [`HoldoutOutcome::Fail`].
    ///
    /// # Errors
    ///
    /// If the checkout or its cage cannot be made.
    pub(super) fn run(
        &self,
        set: &HoldoutSet,
        patch: Option<&[u8]>,
    ) -> Result<HoldoutOutcome, EngineError> {
        let _ = (set, patch);
        todo!()
    }

    /// Runs a set on the commit alone and then with each of its reference patches.
    ///
    /// # Errors
    ///
    /// As [`HoldoutRoom::run`].
    pub(super) fn check_references(&self, set: &HoldoutSet) -> Result<HoldoutCheck, EngineError> {
        let _ = set;
        todo!()
    }
}
