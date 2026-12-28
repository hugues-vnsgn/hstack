use std::path::Path;

use crate::forge::ForgeError;
use crate::git::{ForgeRemote, Mirror};
use crate::scratch::Scratch;
use crate::text::private_paths::PathHider;
use crate::types::{
    CommitId, ForgeToken, GitHubIssue, GithubRepo, PrDraft, PrInfo, PullRequest, RepoConfig,
    RunRecord,
};

/// Finds the repository on GitHub that an `origin` names, with `https` or with `git@`.
///
/// # Errors
///
/// If it is on another host, or no repository can have this name.
pub fn parse_github_repo(origin_url: &str) -> Result<GithubRepo, ForgeError> {
    let _ = origin_url;
    todo!()
}

/// Asks `gh` for the token of an account. `hstack doctor` only wants to know that there is one.
///
/// # Errors
///
/// If the account is no login, if `gh` does not know it, and if the answer is no token.
pub fn read_token(account: &str, toolchain: &Path) -> Result<ForgeToken, ForgeError> {
    let _ = (account, toolchain);
    todo!()
}

/// # Errors
///
/// If the run is not VERIFIED, or `commit` is not its last one.
pub fn check_publishable(run: &RunRecord, commit: &CommitId) -> Result<(), ForgeError> {
    let _ = (run, commit);
    todo!()
}

/// Checks everything about a pull request that needs no login, and gives the repository for it.
///
/// # Errors
///
/// As [`check_publishable`], if the mirror's branch is another commit by now, and if the draft or a
/// commit message shows a private path.
pub fn verify_publish_preconditions(
    run: &RunRecord,
    repo: &RepoConfig,
    mirror: &Mirror,
    commit: &CommitId,
    draft: &PrDraft,
    hider: &PathHider,
) -> Result<GithubRepo, ForgeError> {
    let _ = (run, repo, mirror, commit, draft, hider);
    todo!()
}

/// Checks everything about a merge that needs no login, and gives the repository for it.
///
/// # Errors
///
/// If the run is not PR_OPENED, has no pull request, or `commit` is not its last one.
pub fn verify_merge_preconditions(
    run: &RunRecord,
    repo: &RepoConfig,
    mirror: &Mirror,
    commit: &CommitId,
) -> Result<GithubRepo, ForgeError> {
    let _ = (run, repo, mirror, commit);
    todo!()
}

/// One repository on GitHub, with the login of its forge account.
///
/// Each call starts `gh` in an empty folder of its own, so no config of a repo has a say.
#[derive(Debug)]
pub struct Forge<'a> {
    repo: GithubRepo,
    remote: ForgeRemote,
    config: &'a RepoConfig,
    scratch: &'a Scratch,
}

impl<'a> Forge<'a> {
    /// Reads the token of the repo's forge account.
    ///
    /// # Errors
    ///
    /// As [`read_token`].
    pub fn login(
        config: &'a RepoConfig,
        repo: GithubRepo,
        scratch: &'a Scratch,
    ) -> Result<Self, ForgeError> {
        let token = read_token(&config.forge_account, &config.toolchain_path)?;
        let remote = ForgeRemote {
            url: repo.https_url(),
            token,
        };
        Ok(Self {
            repo,
            remote,
            config,
            scratch,
        })
    }

    pub fn repo(&self) -> &GithubRepo {
        &self.repo
    }

    /// Where Git fetches from and pushes to, with the same login.
    pub fn remote(&self) -> &ForgeRemote {
        &self.remote
    }

    /// Pushes the commit of a VERIFIED run to its branch.
    ///
    /// # Errors
    ///
    /// As [`check_publishable`], and if the run is of another repo. A push that failed is [`ForgeError::Unknown`].
    pub fn push_verified_branch(
        &self,
        run: &RunRecord,
        mirror: &Mirror,
        commit: &CommitId,
    ) -> Result<(), ForgeError> {
        let _ = (run, mirror, commit);
        todo!()
    }

    /// Opens the pull request of a VERIFIED run whose branch is on GitHub.
    ///
    /// # Errors
    ///
    /// As [`check_publishable`], and if the draft shows a private path. A `gh` that failed is
    /// [`ForgeError::Unknown`].
    pub fn open_verified_pr(
        &self,
        run: &RunRecord,
        commit: &CommitId,
        draft: &PrDraft,
        hider: &PathHider,
    ) -> Result<PullRequest, ForgeError> {
        let _ = (run, commit, draft, hider, self.config, self.scratch);
        todo!()
    }

    /// The pull request of a branch, open or not. `None` if there is none.
    ///
    /// # Errors
    ///
    /// If `gh` fails, and if there is more than one.
    pub fn find_pr_for_branch(&self, branch: &str) -> Result<Option<PrInfo>, ForgeError> {
        let _ = branch;
        todo!()
    }

    /// # Errors
    ///
    /// If `gh` fails or answers with something else.
    pub fn inspect_pr(&self, number: u64) -> Result<PrInfo, ForgeError> {
        let _ = number;
        todo!()
    }

    /// Whether the checks of a pull request let it be merged. None at all is fine.
    ///
    /// # Errors
    ///
    /// If one failed, was canceled or still runs. The message names each of them.
    pub fn check_pr_checks(&self, number: u64) -> Result<(), ForgeError> {
        let _ = number;
        todo!()
    }

    /// Squash-merges a pull request, only if its last commit is still `head_sha`.
    ///
    /// Gives `pr` back, which is merged now.
    ///
    /// # Errors
    ///
    /// A `gh` that failed is [`ForgeError::Unknown`].
    pub fn execute_pr_merge(&self, pr: PullRequest) -> Result<PullRequest, ForgeError> {
        let _ = pr;
        todo!()
    }

    /// Reads an issue. Checks its form, but not who wrote it.
    ///
    /// # Errors
    ///
    /// If `gh` fails or answers with something else.
    pub fn fetch_issue(&self, number: u64) -> Result<GitHubIssue, ForgeError> {
        let _ = number;
        todo!()
    }
}
