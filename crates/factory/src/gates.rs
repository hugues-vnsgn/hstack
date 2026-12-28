//! What a commit must pass before a second model sees it: the Diff Gate, then Tier 1.
//!
//! From `factory/gates.py`. The Diff Gate reads only the diff. Tier 1 runs the commands of the
//! repo, each in a cage and in a fresh checkout. Hidden test sets and format commands run in the
//! same kind of [`CheckRoom`].
//!
//! The profile and the self-check of the macOS cage, which 0.3.1 has here too, are in
//! [`crate::os::cage`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::git::GitError;
use crate::os::cage::{Cage, CageError, CheckCage, ReadyCage};
use crate::os::fs::{FsError, resolve};
use crate::os::process::{
    ChildRecord, Command, Env, PathEntryError, ProcessError, SystemTools, Until, run_caged,
    search_path,
};
use crate::scratch::Scratch;
use crate::text::redact::decode_output;
use crate::types::{
    Argv, CommandResult, CommitId, DiffGateResult, EnvTemplates, RepoConfig, SandboxAllow,
    SetupConfig, Tier1Result, VerificationConfig,
};

mod diff;
mod failed;
mod paths;
mod tier1;

pub use diff::{Side, json_equal, run_diff_gate_rules};
pub use failed::parse_failed_test_files;
pub use paths::{
    is_package_json, is_package_json_str, path_matches, path_protected, repo_path_matches,
    repo_path_protected,
};
pub use tier1::{allows_flake_rerun, run_tier1_commands};

/// Why a gate could not decide. A change that breaks a rule and a command that fails are no errors.
#[derive(Debug, thiserror::Error)]
pub enum GateError {
    #[error("{0}")]
    Git(#[from] GitError),
    #[error("{0}")]
    Cage(#[from] CageError),
    #[error("toolchain_path {0}")]
    Toolchain(#[from] PathEntryError),
    /// A command could not start, or hStack must end.
    #[error("{0}")]
    Process(#[from] ProcessError),
    /// A file of the room could not be written.
    #[error("{0}")]
    File(#[from] FsError),
    #[error("cannot find the home folder: {0}")]
    NoUserHome(#[from] std::io::Error),
}

/// Compares two commits of a repository with the rules of the repo config. Runs nothing of it.
///
/// A change must change something. It may not touch a lockfile, a protected path or a protected
/// key of `package.json`, unless the pattern stands in `allowed_protected_paths` of the spec.
///
/// # Errors
///
/// If Git cannot compare the two.
pub fn run_diff_gate(
    repo: &Path,
    base: &CommitId,
    head: &CommitId,
    verification: &VerificationConfig,
    setup: &SetupConfig,
    allowed_protected_paths: &[String],
) -> Result<DiffGateResult, GateError> {
    let _ = (
        repo,
        base,
        head,
        verification,
        setup,
        allowed_protected_paths,
    );
    todo!("git from hStack's own PATH and with its own variables, as in 0.3.1")
}

/// A checkout with a cage around it, ready to run commands of the repo.
///
/// A command sees `<folder>/checkout` and may write there and in `<folder>/tmp`, which is its
/// `TMPDIR`. Its `HOME` is `<folder>/tmp/home`. It gets the variables of
/// [`crate::types::TIER1_ENV_KEYS`] and those of `[setup] env`, and none of the owner's.
pub struct CheckRoom<'a> {
    checkout: PathBuf,
    env: Env,
    timeout: Duration,
    cage: ReadyCage,
    /// Names the running command on the disk, so that the next hStack can stop it.
    scratch: &'a Scratch,
}

impl<'a> CheckRoom<'a> {
    /// `folder` holds the checkout as `checkout`. This adds `tmp`, if it is missing, and the rules
    /// of the cage beside both, where no command can change them.
    ///
    /// `allow` is `sandbox_allow` of the repo, or nothing for format commands. The time limit is
    /// that of the repo, and it counts for each command.
    ///
    /// # Errors
    ///
    /// If this system has no cage, and if the folder holds the user's home folder.
    pub fn open(
        repo: &RepoConfig,
        folder: &Path,
        allow: &[SandboxAllow],
        scratch: &'a Scratch,
    ) -> Result<Self, GateError> {
        let checkout = resolve(&folder.join("checkout"));
        let tmp_path = folder.join("tmp");
        std::fs::create_dir_all(&tmp_path)
            .map_err(|source| GateError::File(FsError::new(&tmp_path, source)))?;
        let tmp = resolve(&tmp_path);
        let env = build_tier1_env(&repo.toolchain_path, &tmp, &repo.setup.env)?;
        let hidden_home = crate::os::user::home()?;
        let cage = CheckCage {
            checkout: checkout.clone(),
            tmp,
            hidden_home,
            allow: allow.to_vec(),
        };
        let cage = Cage::Check(cage).ready(&folder.join("profile"))?;
        Ok(Self {
            checkout,
            env,
            timeout: repo.budgets.max_worker_timeout(),
            cage,
            scratch,
        })
    }

    /// Runs one command to its end. It also ends when its time is up, or once hStack must stop.
    ///
    /// A command counts as running while something that it started can still write output.
    ///
    /// # Errors
    ///
    /// If it could not start. Whatever its exit code, that it ran is a result.
    pub fn run(&self, command: &Argv) -> Result<CommandResult, GateError> {
        let record_path = self.scratch.command_record();
        let mut running = Command::new(command.program(), &self.env, self.timeout)
            .args(command.args().iter().cloned())
            .cwd(&self.checkout)
            .until(Until::OutputEnds);
        if let Some(path) = &record_path {
            let name = Path::new(command.program())
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_else(|| command.program());
            running = running.record(ChildRecord { path, name });
        }
        let exit = run_caged(&running, &self.cage, None)?;
        Ok(CommandResult {
            command: command.clone(),
            end: exit.end,
            stdout: decode_output(&exit.stdout),
            stderr: decode_output(&exit.stderr),
            duration_s: exit.duration.as_secs_f64(),
        })
    }

    /// Runs commands one after the other and sums them up.
    ///
    /// A known test command that failed runs once more if its output names the test files that
    /// failed, because the failure can be a flake. A command in `allowed_failures` may fail. That
    /// is noted and is no failure of the result. A command that runs out of time ends the list.
    ///
    /// # Errors
    ///
    /// As [`CheckRoom::run`].
    pub fn run_tier1(
        &self,
        commands: &[Argv],
        allowed_failures: &[Argv],
    ) -> Result<Tier1Result, GateError> {
        run_tier1_commands(commands, allowed_failures, &self.checkout, |command| {
            self.run(command)
        })
    }
}
