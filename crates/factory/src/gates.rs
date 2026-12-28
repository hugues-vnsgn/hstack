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

/// The values of `[setup] env`, with `{home}` and `{tmp}` filled in.
pub(crate) fn expand_env(templates: &EnvTemplates, home: &Path, tmp: &Path) -> Env {
    templates.expand(home, tmp)
}

/// The variables of a Tier 1, format or hidden test command: those of `[setup] env` and the
/// variables that hStack always sets afterward.
pub(crate) fn build_tier1_env(
    toolchain_path: &Path,
    tmp_dir: &Path,
    extra: &EnvTemplates,
) -> Result<Env, GateError> {
    let path = search_path(&[toolchain_path], SystemTools::Base)?;
    let tmp = resolve(tmp_dir);
    let home = tmp.join("home");
    std::fs::create_dir_all(&home)
        .map_err(|source| GateError::File(FsError::new(&home, source)))?;
    let mut env = expand_env(extra, &home, &tmp);
    env.insert("PATH".to_owned(), path);
    env.insert("HOME".to_owned(), home.into_os_string());
    env.insert("TMPDIR".to_owned(), tmp.into_os_string());
    for (name, value) in [
        ("LANG", "en_US.UTF-8"),
        ("LC_ALL", "en_US.UTF-8"),
        ("TERM", "dumb"),
        ("CI", "1"),
        ("NO_COLOR", "1"),
    ] {
        env.insert(name.to_owned(), value.into());
    }
    Ok(env)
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;
    use crate::os::testing::make_link;
    use crate::types::{
        AttemptRole, BudgetsConfig, DriverName, DriversConfig, EffortLevel, Ended, TIER1_ENV_KEYS,
        TrustedAuthors, WorkerConfig,
    };

    fn keywords() -> BTreeSet<String> {
        TIER1_ENV_KEYS
            .iter()
            .map(|name| (*name).to_owned())
            .collect()
    }

    fn argv(words: &[&str]) -> Argv {
        Argv::try_from(
            words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>(),
        )
        .expect("an argv")
    }

    fn repo(toolchain: &Path, env: EnvTemplates, timeout_s: i64) -> RepoConfig {
        let worker = |role, driver, model| {
            WorkerConfig::new(role, driver, model, EffortLevel::High).expect("a worker")
        };
        let drivers = DriversConfig::new(
            worker(AttemptRole::Builder, DriverName::Claude, "claude-opus-5-5"),
            worker(AttemptRole::Verifier, DriverName::Agy, "gemini-4-neon"),
            false,
            vec![],
        )
        .expect("drivers");
        RepoConfig {
            repo_id: "widgets".parse().expect("a slug"),
            repo_path: "/repo".into(),
            default_base_branch: "main".to_owned(),
            forge_account: "octo".to_owned(),
            toolchain_path: toolchain.to_owned(),
            drivers,
            budgets: BudgetsConfig::new(2, 30, 5.0, timeout_s).expect("budgets"),
            setup: SetupConfig {
                deps_cache_dir: "/cache".into(),
                lockfiles: vec![],
                install_commands: vec![],
                cache_dirs: vec![],
                env,
            },
            verification: VerificationConfig {
                tier1_commands: vec![],
                protected_paths: vec![],
                protected_existing_paths: vec![],
                protected_package_json_keys: vec![],
                sandbox_allow: vec![],
                format_commands: vec![],
            },
            trusted_authors: TrustedAuthors::ForgeAccount,
        }
    }

    fn text(env: &Env, key: &str) -> String {
        env.get(key)
            .unwrap_or_else(|| panic!("{key} is set"))
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn tier1_env_exact_keys_and_no_leaks() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let env = build_tier1_env(
            Path::new("/opt/homebrew/bin"),
            folder.path(),
            &EnvTemplates::default(),
        )
        .expect("the environment");
        assert_eq!(env.keys().cloned().collect::<BTreeSet<_>>(), keywords());
        assert_eq!(
            text(&env, "PATH"),
            "/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        );
        let resolved = crate::os::fs::resolve(folder.path())
            .to_string_lossy()
            .into_owned();
        assert_eq!(text(&env, "HOME"), format!("{resolved}/home"));
        assert!(folder.path().join("home").is_dir());
        assert_eq!(text(&env, "TMPDIR"), resolved);
        assert_eq!(
            (
                text(&env, "LANG"),
                text(&env, "LC_ALL"),
                text(&env, "TERM"),
                text(&env, "CI"),
                text(&env, "NO_COLOR")
            ),
            (
                "en_US.UTF-8".to_owned(),
                "en_US.UTF-8".to_owned(),
                "dumb".to_owned(),
                "1".to_owned(),
                "1".to_owned(),
            )
        );
    }

    #[test]
    fn tier1_env_resolves_tmp_dir() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let real = folder.path().join("real");
        std::fs::create_dir_all(&real).expect("a folder");
        let link = folder.path().join("link");
        make_link(&real, &link);
        let env = build_tier1_env(Path::new("/usr/bin"), &link, &EnvTemplates::default())
            .expect("the environment");
        let resolved = crate::os::fs::resolve(&real).to_string_lossy().into_owned();
        assert_eq!(text(&env, "TMPDIR"), resolved);
        assert_eq!(text(&env, "HOME"), format!("{resolved}/home"));
    }

    #[test]
    fn tier1_env_rejects_path_separator_in_toolchain() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let refused = build_tier1_env(Path::new("/a:/b"), folder.path(), &EnvTemplates::default())
            .expect_err("a colon is refused");
        assert!(matches!(refused, GateError::Toolchain(_)), "{refused}");
        assert!(refused.to_string().contains("':'"), "{refused}");
    }

    #[test]
    fn tier1_env_expands_templates_and_keeps_factory_keys() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let templates = EnvTemplates(vec![
            ("GRADLE_USER_HOME".to_owned(), "{home}/.gradle".to_owned()),
            (
                "JAVA_TOOL_OPTIONS".to_owned(),
                "-Duser.home={home} -Djava.io.tmpdir={tmp}".to_owned(),
            ),
            ("HOME".to_owned(), "/elsewhere".to_owned()),
        ]);
        let env = build_tier1_env(Path::new("/usr/bin"), folder.path(), &templates)
            .expect("the environment");
        let mut expected = keywords();
        expected.insert("GRADLE_USER_HOME".to_owned());
        expected.insert("JAVA_TOOL_OPTIONS".to_owned());
        assert_eq!(env.keys().cloned().collect::<BTreeSet<_>>(), expected);
        let tmp = crate::os::fs::resolve(folder.path())
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            text(&env, "GRADLE_USER_HOME"),
            format!("{tmp}/home/.gradle")
        );
        assert_eq!(
            text(&env, "JAVA_TOOL_OPTIONS"),
            format!("-Duser.home={tmp}/home -Djava.io.tmpdir={tmp}")
        );
        assert_eq!(text(&env, "HOME"), format!("{tmp}/home"));
    }

    fn room<'a>(folder: &Path, templates: EnvTemplates, scratch: &'a Scratch) -> CheckRoom<'a> {
        let checkout = folder.join("checkout");
        std::fs::create_dir_all(&checkout).expect("a checkout");
        let repo = repo(Path::new("/usr/bin"), templates, 30);
        match CheckRoom::open(&repo, folder, &[], scratch) {
            Ok(opened) => opened,
            Err(error) => panic!("a room: {error}"),
        }
    }

    #[test]
    fn run_sandboxed_command_passes_profile_and_env() {
        if !crate::os::cage::IS_SUPPORTED {
            return;
        }
        let folder = tempfile::tempdir().expect("a temp folder");
        let scratch = Scratch::unrecorded();
        let opened = room(folder.path(), EnvTemplates::default(), &scratch);
        let profile = folder.path().join("profile.sb");
        assert!(profile.is_file());
        assert!(!folder.path().join("tmp").join("profile.sb").exists());
        let result = opened
            .run(&argv(&[
                "sh",
                "-c",
                "printf \"%s|%s\" \"$CI\" \"${GH_TOKEN-unset}\"; printf err >&2; exit 3",
            ]))
            .expect("a result");
        assert_eq!(
            (result.end, result.stdout.as_str(), result.stderr.as_str()),
            (Ended::Exited(3), "1|unset", "err")
        );
        assert_eq!(result.command.program(), "sh");
        assert!(result.duration_s >= 0.0);
    }

    #[test]
    fn run_sandboxed_command_replaces_invalid_utf8() {
        if !crate::os::cage::IS_SUPPORTED {
            return;
        }
        let folder = tempfile::tempdir().expect("a temp folder");
        let scratch = Scratch::unrecorded();
        let opened = room(folder.path(), EnvTemplates::default(), &scratch);
        let result = opened
            .run(&argv(&["sh", "-c", "printf '\\377ok'"]))
            .expect("a result");
        assert_eq!(result.stdout, "\u{fffd}ok");
    }

    #[test]
    fn run_tier1_uses_the_given_tmp_dir_and_env_templates() {
        if !crate::os::cage::IS_SUPPORTED {
            return;
        }
        let folder = tempfile::tempdir().expect("a temp folder");
        let tmp = folder.path().join("tmp");
        let gradle = tmp.join("home").join(".gradle");
        std::fs::create_dir_all(&gradle).expect("a folder");
        std::fs::write(gradle.join("marker"), "cached\n").expect("a marker");
        let templates = EnvTemplates(vec![(
            "GRADLE_USER_HOME".to_owned(),
            "{home}/.gradle".to_owned(),
        )]);
        let scratch = Scratch::unrecorded();
        let opened = room(folder.path(), templates, &scratch);
        let check = argv(&[
            "sh",
            "-c",
            "cat \"$GRADLE_USER_HOME/marker\"; echo new > \"$GRADLE_USER_HOME/out\"; printf x > \"$TMPDIR/seen\"",
        ]);
        let result = opened
            .run_tier1(std::slice::from_ref(&check), &[])
            .expect("a Tier 1 result");
        assert!(result.passed(), "{}", result.summary);
        assert_eq!(result.command_results[0].stdout, "cached\n");
        assert_eq!(
            std::fs::read_to_string(gradle.join("out")).expect("the output"),
            "new\n"
        );
        assert!(crate::os::fs::resolve(&tmp).join("seen").is_file());
        let profile = folder.path().join("profile.sb");
        assert!(profile.is_file());
        assert!(!profile.starts_with(crate::os::fs::resolve(&tmp)));
        assert!(!folder.path().join("tmp").join("profile.sb").exists());
    }
}
