use std::path::Path;

use crate::drivers::{BuilderDriver, VerifierDriver};
use crate::engine::{EngineError, Workers};
use crate::forge::Forge;
use crate::git::{DepsCache, Mirror};
use crate::scratch::Scratch;
use crate::store::Ledger;
use crate::text::private_paths::PathHider;
use crate::types::{
    AllowedBaseFailure, HoldoutPin, HstackHome, RepoConfig, RunRecord, WorkItemSpec,
};

/// Starts a run for a spec and works on it until it is VERIFIED or blocked.
///
/// # Errors
///
/// If the spec or the repo config is not usable, if another run holds the repo, and if the base
/// cannot be fetched. Then there is no run. A later error leaves the run where it is, so
/// `hstack resume` can go on.
pub fn run_work_item(
    home: &HstackHome,
    spec: &Path,
    workers: Workers<'_>,
) -> Result<RunRecord, EngineError> {
    let _ = (home, spec, workers);
    todo!()
}

/// A run that this process works on. The caller holds the lock of the repo.
#[expect(
    dead_code,
    reason = "run_work_item and resume_run build it once they have bodies"
)]
pub(super) struct Work<'a> {
    pub(super) ledger: &'a Ledger,
    pub(super) spec: &'a WorkItemSpec,
    pub(super) repo: &'a RepoConfig,
    pub(super) mirror: &'a Mirror,
    pub(super) scratch: &'a Scratch,
    pub(super) hider: &'a PathHider,
    pub(super) builder: &'a dyn BuilderDriver,
    pub(super) verifier: &'a dyn VerifierDriver,
    /// As the ledger holds it.
    pub(super) record: RunRecord,
    pub(super) holdouts: Vec<HoldoutPin>,
    pub(super) deps: Option<DepsCache>,
    /// Why the last commit failed, for the next builder.
    pub(super) feedback: Option<String>,
    /// How Tier 1 ran on the head, for the verifier.
    pub(super) tier1_summary: String,
    pub(super) base_failures: Vec<AllowedBaseFailure>,
    /// Whether an earlier process began the run. Then its clone exists.
    pub(super) resuming: bool,
    /// Whether the login was renewed for the last attempt. A second refusal then counts.
    pub(super) login_renewed: bool,
}

impl Work<'_> {
    /// Takes one step after the other until the run is in a state in which none follows.
    ///
    /// # Errors
    ///
    /// Leaves the run in the state of the step that failed.
    #[expect(
        dead_code,
        reason = "run_work_item and resume_run call it once they have bodies"
    )]
    pub(super) fn run_to_end(self) -> Result<RunRecord, EngineError> {
        todo!()
    }
}

/// Logs in to the repository that the `origin` of the owner's checkout names. The base is fetched
/// from there.
///
/// # Errors
///
/// If the checkout has no `origin` on GitHub, or the forge account has no token.
#[expect(
    dead_code,
    reason = "run_work_item and check_holdout call it once they have bodies"
)]
pub(super) fn base_forge<'a>(
    repo: &'a RepoConfig,
    scratch: &'a Scratch,
) -> Result<Forge<'a>, EngineError> {
    let _ = (repo, scratch);
    todo!()
}
