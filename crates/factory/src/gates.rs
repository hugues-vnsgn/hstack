//! What a commit must pass before a second model sees it: the Diff Gate, then Tier 1.
//!
//! The Diff Gate reads only the diff. Tier 1 runs the commands of the repo, each in a cage and in a
//! fresh checkout. Hidden test sets and format commands run in the same kind of [`CheckRoom`].
//!
//! The rules and the self-check of the cage are in [`crate::os::cage`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::git::{GitError, Mirror};
use crate::os::cage::{Cage, CageError, CheckCage, ReadyCage};
use crate::os::fs::{FsError, resolve};
use crate::os::process::{
    ChildRecord, Command, Env, PathEntryError, ProcessError, SystemTools, Until, run_caged,
    search_path,
};
use crate::scratch::Scratch;
use crate::text::redact::decode_output;
use crate::types::{
    Argv, CommandResult, CommitId, DiffGateResult, EnvTemplates, RepoConfig, RepoPath,
    SandboxAllow, SetupConfig, Tier1Result, ToolDir, VerificationConfig,
};

mod diff;
use diff::{locked_violations, run_diff_gate_rules_with};
mod failed;
mod paths;
mod tier1;

pub use diff::{Side, json_equal, run_diff_gate_rules};
pub use failed::parse_failed_test_files;
pub use paths::{is_package_json, repo_path_matches, repo_path_protected};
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

/// The tests that an accepted first step added. No later commit of the run may change them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedTests {
    step_sha: CommitId,
    files: Vec<RepoPath>,
}

impl LockedTests {
    /// The files that the first step of a run added between its base and `step_sha`.
    ///
    /// # Errors
    ///
    /// If the mirror does not have both commits.
    pub fn of_step(
        mirror: &Mirror,
        base: &CommitId,
        step_sha: &CommitId,
    ) -> Result<Self, GitError> {
        let changes = mirror.changed_files(base, step_sha)?.into_iter();
        let added = changes.filter(|change| change.status == "A");
        Ok(Self {
            step_sha: step_sha.clone(),
            files: added.map(|change| change.path).collect(),
        })
    }

    pub fn files(&self) -> &[RepoPath] {
        &self.files
    }
}

/// Compares two commits of a repository with the rules of the repo config. Runs nothing of it.
///
/// A change must change something. It may not touch a lockfile, a protected path or a protected
/// key of `package.json`, unless the pattern stands in `allowed_protected_paths` of the spec. A
/// `locked` test may never change.
///
/// # Errors
///
/// If Git cannot compare the two.
pub fn run_diff_gate(
    mirror: &Mirror,
    base: &CommitId,
    head: &CommitId,
    verification: &VerificationConfig,
    setup: &SetupConfig,
    allowed_protected_paths: &[String],
    locked: Option<&LockedTests>,
) -> Result<DiffGateResult, GateError> {
    let entries = mirror.changes(base, head)?;
    let mut result = run_diff_gate_rules_with(
        &entries,
        base.as_str(),
        head.as_str(),
        verification,
        setup,
        allowed_protected_paths,
        |side, path| {
            let commit = match side {
                Side::Base => base,
                Side::Head => head,
            };
            mirror.file(commit, path)
        },
    )?;
    if let Some(LockedTests { step_sha, files }) = locked {
        let later = mirror.changed_files(step_sha, head)?;
        result.violations.extend(locked_violations(&later, files));
    }
    Ok(result)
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
    let mut env = extra.expand(&home, &tmp);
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

fn refuse_link(path: &Path) -> Result<(), GateError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            let source = std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "is a symlink; refusing to follow it",
            );
            Err(GateError::File(FsError::new(path, source)))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(GateError::File(FsError::new(path, source))),
    }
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
    /// If this system has no cage, if `checkout` or `tmp` is a link, and if the folder, the
    /// toolchain or a tool folder holds the user's home folder.
    pub fn open(
        repo: &RepoConfig,
        folder: &Path,
        allow: &[SandboxAllow],
        scratch: &'a Scratch,
    ) -> Result<Self, GateError> {
        let checkout_path = folder.join("checkout");
        refuse_link(&checkout_path)?;
        let checkout = resolve(&checkout_path);
        let tmp_path = folder.join("tmp");
        refuse_link(&tmp_path)?;
        std::fs::create_dir_all(&tmp_path)
            .map_err(|source| GateError::File(FsError::new(&tmp_path, source)))?;
        let tmp = resolve(&tmp_path);
        let env = build_tier1_env(&repo.toolchain_path, &tmp, &repo.setup.env)?;
        let hidden_home = crate::os::user::home()?;
        let cage = CheckCage {
            checkout: checkout.clone(),
            tmp,
            hidden_home,
            read_dirs: std::iter::once(&repo.toolchain_path)
                .chain(repo.tool_dirs.iter().map(|dir| &dir.folder))
                .cloned()
                .collect(),
            home_links: repo.tool_dirs.iter().filter_map(ToolDir::link).collect(),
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
    use std::time::Instant;

    use super::*;
    use crate::os::testing::{Recorded, another_hstack, make_link, set_mode, write_program};
    use crate::types::{
        AttemptRole, BudgetsConfig, DriverName, DriversConfig, EffortLevel, Ended, HstackHome,
        RunId, SandboxAllow, TIER1_ENV_KEYS, TrustedAuthors, WorkerConfig,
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
            tool_dirs: Vec::new(),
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
                test_paths: vec![],
                protected_existing_paths: vec![],
                protected_package_json_keys: vec![],
                sandbox_allow: vec![],
                format_commands: vec![],
            },
            trusted_authors: TrustedAuthors::ForgeAccount,
            skills: None,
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

    fn open_room<'a>(
        folder: &Path,
        templates: EnvTemplates,
        timeout_s: i64,
        allow: &[SandboxAllow],
        scratch: &'a Scratch,
    ) -> Result<CheckRoom<'a>, GateError> {
        let repo = repo(Path::new("/usr/bin"), templates, timeout_s);
        CheckRoom::open(&repo, folder, allow, scratch)
    }

    fn room<'a>(folder: &Path, templates: EnvTemplates, scratch: &'a Scratch) -> CheckRoom<'a> {
        let checkout = folder.join("checkout");
        std::fs::create_dir_all(&checkout).expect("a checkout");
        match open_room(folder, templates, 30, &[], scratch) {
            Ok(opened) => opened,
            Err(error) => panic!("a room: {error}"),
        }
    }

    #[test]
    fn run_sandboxed_command_passes_profile_and_env() {
        if !crate::os::testing::has_cage() {
            return;
        }
        let folder = tempfile::tempdir().expect("a temp folder");
        let scratch = Scratch::unrecorded();
        let opened = room(folder.path(), EnvTemplates::default(), &scratch);
        let profile = ["profile.sb", "profile.bwrap"]
            .map(|name| folder.path().join(name))
            .into_iter()
            .find(|path| path.is_file())
            .expect("a rules file");
        assert!(profile.is_file());
        assert!(
            !folder
                .path()
                .join("tmp")
                .join(profile.file_name().unwrap())
                .exists()
        );
        let result = opened
            .run(&argv(&[
                "sh",
                "-c",
                "printf \"%s\" \"$CI\"; printf err >&2; exit 3",
            ]))
            .expect("a result");
        assert_eq!(
            (result.end, result.stdout.as_str(), result.stderr.as_str()),
            (Ended::Exited(3), "1", "err")
        );
        assert_eq!(result.command.program(), "sh");
        assert!(result.duration_s >= 0.0);
    }

    #[test]
    fn run_sandboxed_command_replaces_invalid_utf8() {
        if !crate::os::testing::has_cage() {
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
        if !crate::os::testing::has_cage() {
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
        let profile = ["profile.sb", "profile.bwrap"]
            .map(|name| folder.path().join(name))
            .into_iter()
            .find(|path| path.is_file())
            .expect("a rules file");
        assert!(profile.is_file());
        assert!(!profile.starts_with(crate::os::fs::resolve(&tmp)));
        assert!(
            !folder
                .path()
                .join("tmp")
                .join(profile.file_name().unwrap())
                .exists()
        );
    }

    /// `cargo` in `toolchain_path` is `rustup`, which looks for the real one below `.rustup` in its
    /// home folder. So this needs the folder, the link to it and the toolchain.
    #[test]
    fn a_tool_in_the_home_folder_works_with_tool_dirs_and_not_without() {
        if !crate::os::testing::has_cage() {
            return;
        }
        let home = crate::os::user::home().expect("a home");
        let (toolchain, rustup) = (home.join(".cargo/bin"), home.join(".rustup"));
        if !toolchain.join("rustup").is_file() || !rustup.is_dir() {
            crate::os::testing::not_run("it needs rustup in the home folder");
            return;
        }
        let scratch = Scratch::unrecorded();
        let mut repo = repo(&toolchain, EnvTemplates::default(), 120);
        for (tool_dirs, passes) in [
            (vec![], false),
            (
                vec![ToolDir {
                    folder: resolve(&rustup),
                    name_in_home: Some(".rustup".into()),
                }],
                true,
            ),
        ] {
            let folder = tempfile::tempdir().expect("a temp folder");
            let checkout = folder.path().join("checkout");
            std::fs::create_dir_all(checkout.join("src")).expect("a checkout");
            let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
            std::fs::write(checkout.join("Cargo.toml"), manifest).expect("a manifest");
            let test =
                "#[test]\nfn works() { std::net::TcpListener::bind(\"127.0.0.1:0\").unwrap(); }\n";
            std::fs::write(checkout.join("src/lib.rs"), test).expect("a source file");
            repo.tool_dirs = tool_dirs;
            let allow = [SandboxAllow::Localhost];
            let room = CheckRoom::open(&repo, folder.path(), &allow, &scratch).expect("a room");
            let done = room.run(&argv(&["cargo", "test", "--offline"]));
            let done = done.expect("a result");
            assert_eq!(done.end.is_success(), passes, "{}", done.stderr);
            assert_eq!(done.stdout.contains("test works ... ok"), passes);
        }
    }

    #[test]
    fn profile_has_the_room_rules_and_only_the_allowed_rights() {
        if !crate::os::testing::has_cage() {
            return;
        }
        if !crate::os::testing::on_macos() {
            crate::os::testing::not_run("the sandbox profile is macOS's");
            return;
        }
        let folder = tempfile::tempdir().expect("a temp folder");
        let checkout = folder.path().join("checkout");
        std::fs::create_dir_all(&checkout).expect("a checkout");
        let scratch = Scratch::unrecorded();
        let _opened = open_room(
            folder.path(),
            EnvTemplates::default(),
            30,
            &[SandboxAllow::Localhost],
            &scratch,
        )
        .expect("a room");
        let profile =
            std::fs::read_to_string(folder.path().join("profile.sb")).expect("the profile");
        let home = crate::os::fs::resolve(&crate::os::user::home().expect("a home"))
            .to_string_lossy()
            .into_owned();
        let checkout = crate::os::fs::resolve(&checkout)
            .to_string_lossy()
            .into_owned();
        let tmp = crate::os::fs::resolve(&folder.path().join("tmp"))
            .to_string_lossy()
            .into_owned();
        assert!(
            profile.contains(&format!("(deny file-read* (subpath \"{home}\"))")),
            "{profile}"
        );
        assert!(
            profile.contains(&format!(
                "(allow file-read* (subpath \"{checkout}\") (subpath \"{tmp}\"))"
            )),
            "{profile}"
        );
        assert!(
            profile.contains(&format!(
                "(allow file-write* (subpath \"{checkout}\") (subpath \"{tmp}\"))"
            )),
            "{profile}"
        );
        assert!(
            profile.contains("(allow network-bind (local ip \"localhost:*\"))"),
            "{profile}"
        );
        assert!(
            !profile.contains("(allow file-write* (subpath \"/private/tmp\"))"),
            "{profile}"
        );
        assert!(!profile.contains("(allow ipc-sysv-shm)"), "{profile}");
    }

    #[test]
    fn run_uses_checkout_and_enforces_the_limits() {
        if !crate::os::testing::has_cage() {
            return;
        }
        let folder = tempfile::tempdir().expect("a temp folder");
        let checkout = folder.path().join("checkout");
        std::fs::create_dir_all(&checkout).expect("a checkout");
        std::fs::write(checkout.join("marker"), "hello\n").expect("a marker");
        let scratch = Scratch::unrecorded();
        let opened = room(folder.path(), EnvTemplates::default(), &scratch);
        let result = opened
            .run(&argv(&["sh", "-c", "pwd; cat marker"]))
            .expect("a result");
        let expected = format!(
            "{}\nhello\n",
            crate::os::fs::resolve(&checkout).to_string_lossy()
        );
        assert_eq!(result.end, Ended::Exited(0));
        assert_eq!(result.stdout, expected);

        let limited = tempfile::tempdir().expect("a temp folder");
        std::fs::create_dir_all(limited.path().join("checkout")).expect("a checkout");
        let opened = open_room(limited.path(), EnvTemplates::default(), 1, &[], &scratch)
            .expect("a limited room");
        let started = Instant::now();
        let timed_out = opened
            .run(&argv(&["sh", "-c", "sleep 2"]))
            .expect("a result");
        assert_eq!(timed_out.end, Ended::TimedOut);
        let slack = if crate::os::testing::on_linux() {
            std::time::Duration::from_millis(3500)
        } else {
            std::time::Duration::from_millis(1900)
        };
        assert!(
            started.elapsed() < slack,
            "the limit took {:?}",
            started.elapsed()
        );
        let background = opened
            .run(&argv(&["sh", "-c", "sleep 2 & echo started"]))
            .expect("a result");
        assert_eq!(background.end, Ended::TimedOut);
    }

    #[test]
    fn run_records_the_child_while_it_runs() {
        if !crate::os::testing::has_cage() {
            return;
        }
        let folder = tempfile::tempdir().expect("a temp folder");
        std::fs::create_dir_all(folder.path().join("checkout")).expect("a checkout");
        let home = HstackHome::new(folder.path().join("home"));
        let run_id: RunId = "run0001".parse().expect("a run id");
        let scratch = Scratch::for_run(&home, &run_id);
        let opened = room(folder.path(), EnvTemplates::default(), &scratch);
        let record = scratch.command_record().expect("a record path");
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let deadline = Instant::now() + std::time::Duration::from_millis(900);
                let mut seen = false;
                while Instant::now() < deadline {
                    let text = std::fs::read_to_string(&record).ok();
                    let wanted = if crate::os::testing::on_linux() {
                        "\"cli\":\"bwrap\""
                    } else {
                        "\"cli\":\"sh\""
                    };
                    if text.is_some_and(|text| text.contains(wanted)) {
                        seen = true;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let _ = sender.send(seen);
            });
            let result = opened
                .run(&argv(&["sh", "-c", "sleep 1"]))
                .expect("a result");
            assert_eq!(result.end, Ended::Exited(0));
        });
        assert!(receiver.recv().expect("the poll result"));
    }

    #[test]
    fn open_refuses_a_linked_tmp_or_checkout() {
        if !crate::os::testing::has_cage() {
            return;
        }
        let folder = tempfile::tempdir().expect("a temp folder");
        let checkout = folder.path().join("checkout");
        std::fs::create_dir_all(&checkout).expect("a checkout");
        let scratch = Scratch::unrecorded();
        let first = open_room(folder.path(), EnvTemplates::default(), 30, &[], &scratch)
            .expect("a first room");
        drop(first);
        let outside = folder.path().join("outside");
        std::fs::create_dir_all(&outside).expect("another folder");
        let tmp = folder.path().join("tmp");
        std::fs::remove_dir_all(&tmp).expect("the old tmp");
        make_link(&outside, &tmp);
        let refused = match open_room(folder.path(), EnvTemplates::default(), 30, &[], &scratch) {
            Ok(_) => panic!("a linked tmp is refused"),
            Err(refused) => refused,
        };
        assert!(refused.to_string().contains("symlink"), "{refused}");
        assert!(!outside.join("home").exists());
        std::fs::remove_file(&tmp).expect("the link");
        std::fs::create_dir_all(&tmp).expect("a tmp folder");
        let real_checkout = folder.path().join("outside-checkout");
        std::fs::create_dir_all(&real_checkout).expect("another checkout");
        std::fs::remove_dir_all(&checkout).expect("the old checkout");
        make_link(&real_checkout, &checkout);
        let refused = match open_room(folder.path(), EnvTemplates::default(), 30, &[], &scratch) {
            Ok(_) => panic!("a linked checkout is refused"),
            Err(refused) => refused,
        };
        assert!(refused.to_string().contains("symlink"), "{refused}");
    }

    #[test]
    fn run_does_not_keep_the_parent_gh_token() {
        if !crate::os::testing::has_cage() {
            return;
        }
        let folder = tempfile::tempdir().expect("a temp folder");
        let output = folder.path().join("answer");
        let status = another_hstack(module_path!(), "parent_env_probe")
            .env("GH_TOKEN", "secret-token")
            .env("HSTACK_ENV_PROBE_FOLDER", folder.path())
            .env("HSTACK_ENV_PROBE_OUT", &output)
            .status()
            .expect("the probe starts");
        assert!(status.success());
        assert_eq!(
            std::fs::read_to_string(&output).expect("the probe answer"),
            "unset|1"
        );
    }

    #[test]
    #[ignore = "runs as a child of run_does_not_keep_the_parent_gh_token"]
    fn parent_env_probe() {
        let Ok(folder) = std::env::var("HSTACK_ENV_PROBE_FOLDER") else {
            return;
        };
        let output = std::env::var("HSTACK_ENV_PROBE_OUT").expect("the probe output");
        std::fs::create_dir_all(Path::new(&folder).join("checkout")).expect("a checkout");
        let scratch = Scratch::unrecorded();
        let opened = room(Path::new(&folder), EnvTemplates::default(), &scratch);
        let result = opened
            .run(&argv(&[
                "sh",
                "-c",
                "printf \"%s|%s\" \"${GH_TOKEN-unset}\" \"$CI\"",
            ]))
            .expect("a result");
        assert_eq!(result.end, Ended::Exited(0));
        std::fs::write(output, result.stdout).expect("the probe writes");
    }

    fn git_command(folder: &Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .current_dir(folder)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .expect("git starts");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn init_work(folder: &Path) -> PathBuf {
        std::fs::create_dir_all(folder).expect("a work folder");
        git_command(folder, &["init", "-q", "-b", "main"]);
        folder.to_owned()
    }

    fn commit_staged(work: &Path, message: &str, add_all: bool) -> CommitId {
        if add_all {
            git_command(work, &["add", "-A"]);
        }
        git_command(work, &["commit", "-q", "--no-verify", "-m", message]);
        git_command(work, &["rev-parse", "HEAD"])
            .parse()
            .expect("a commit id")
    }

    fn mirror_for(work: &Path, home: &HstackHome, repo: &RepoConfig) -> Mirror {
        let mirror_path = home.mirror(&repo.repo_id);
        std::fs::create_dir_all(mirror_path.parent().expect("mirror parent"))
            .expect("the mirror parent");
        std::fs::create_dir_all(home.root()).expect("the home folder");
        git_command(
            home.root(),
            &[
                "clone",
                "-q",
                "--bare",
                work.to_str().expect("a work path"),
                mirror_path.to_str().expect("a mirror path"),
            ],
        );
        Mirror::at(home, repo)
    }

    fn gate_configuration() -> (VerificationConfig, SetupConfig) {
        let verification = VerificationConfig {
            tier1_commands: Vec::new(),
            protected_paths: vec!["tests/**".to_owned()],
            test_paths: Vec::new(),
            protected_existing_paths: vec!["tests/**".to_owned()],
            protected_package_json_keys: Vec::new(),
            sandbox_allow: Vec::new(),
            format_commands: Vec::new(),
        };
        let setup = SetupConfig {
            deps_cache_dir: PathBuf::from("/deps"),
            lockfiles: Vec::new(),
            install_commands: Vec::new(),
            cache_dirs: Vec::new(),
            env: EnvTemplates::default(),
        };
        (verification, setup)
    }

    fn gate_value(result: &DiffGateResult) -> serde_json::Value {
        serde_json::json!({
            "passed": result.passed(),
            "changed_files": result
                .changed_files
                .iter()
                .map(|path| path.to_text().into_owned())
                .collect::<Vec<_>>(),
            "violations": result
                .violations
                .iter()
                .map(|item| serde_json::json!({
                    "path": item.path,
                    "status": item.status,
                    "rule": item.rule,
                    "detail": item.detail,
                }))
                .collect::<Vec<_>>(),
        })
    }

    #[track_caller]
    fn compare(
        work: &Path,
        base: CommitId,
        head: CommitId,
        home: &HstackHome,
        repo: &RepoConfig,
        name: &str,
    ) {
        let (verification, setup) = gate_configuration();
        let (verification, setup) = (&verification, &setup);
        let mirror = mirror_for(work, home, repo);
        let result = run_diff_gate(&mirror, &base, &head, verification, setup, &[], None)
            .expect("the gate runs");
        Recorded::of(&format!("diff_gate/{name}")).check(name, &gate_value(&result));
    }

    #[test]
    fn non_sha_revisions_are_rejected() {
        let upper = "A".repeat(40);
        for sha in ["HEAD", "--output=/tmp/x", "abc", upper.as_str()] {
            let error = sha.parse::<CommitId>().expect_err("a non-sha is refused");
            assert!(error.to_string().contains("sha"), "{sha}: {error}");
        }
    }

    #[test]
    fn planted_hooks_are_ignored() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let toolchain = folder.path().join("toolchain");
        std::fs::create_dir_all(&toolchain).expect("a toolchain");
        let repo = repo(&toolchain, EnvTemplates::default(), 30);
        let work = init_work(&folder.path().join("work"));
        std::fs::write(
            work.join("package.json"),
            "{\"name\":\"app\",\"scripts\":{\"test\":\"x\"}}\n",
        )
        .expect("a package file");
        let base = commit_staged(&work, "base", true);
        std::fs::write(
            work.join("package.json"),
            "{\"name\":\"app\",\"description\":\"x\",\"scripts\":{\"test\":\"x\"}}\n",
        )
        .expect("a package file");
        let head = commit_staged(&work, "head", true);
        let home = HstackHome::new(folder.path().join("home"));
        let mirror = mirror_for(&work, &home, &repo);
        let hooks = mirror.path().join("hooks");
        std::fs::create_dir_all(&hooks).expect("a hooks folder");
        let marker = folder.path().join("hook-ran");
        for name in [
            "post-checkout",
            "reference-transaction",
            "post-index-change",
            "pre-commit",
        ] {
            write_program(
                &hooks.join(name),
                &format!("#!/bin/sh\necho {name} >> '{}'\n", marker.display()),
            );
        }
        git_command(
            mirror.path(),
            &[
                "config",
                "core.hooksPath",
                hooks.to_str().expect("a hook path"),
            ],
        );
        let log = folder.path().join("git-args");
        write_program(
            &toolchain.join("git"),
            &format!(
                "#!/bin/sh\nfor word in \"$@\"; do printf '%s\\n' \"$word\"; done >> '{}'\n\
                 printf '%s\\n' --- >> '{}'\nexec /usr/bin/git \"$@\"\n",
                log.display(),
                log.display()
            ),
        );
        let mirror = Mirror::at(&home, &repo);
        let verification = VerificationConfig {
            tier1_commands: Vec::new(),
            protected_paths: Vec::new(),
            test_paths: Vec::new(),
            protected_existing_paths: Vec::new(),
            protected_package_json_keys: vec!["scripts".to_owned()],
            sandbox_allow: Vec::new(),
            format_commands: Vec::new(),
        };
        let setup = SetupConfig {
            deps_cache_dir: PathBuf::from("/deps"),
            lockfiles: Vec::new(),
            install_commands: Vec::new(),
            cache_dirs: Vec::new(),
            env: EnvTemplates::default(),
        };
        let result = run_diff_gate(&mirror, &base, &head, &verification, &setup, &[], None)
            .expect("the gate");
        assert!(result.passed(), "{:?}", result.violations);
        assert!(!marker.exists());
        let calls = std::fs::read_to_string(&log).expect("the call log");
        for call in calls.split("---\n").filter(|call| !call.is_empty()) {
            let words: Vec<&str> = call.lines().collect();
            let flag = words
                .iter()
                .position(|word| *word == "-c")
                .expect("a -c option");
            assert_eq!(words[flag + 1], "core.hooksPath=/dev/null", "{words:?}");
            let command = words
                .iter()
                .position(|word| matches!(*word, "diff" | "show"))
                .expect("a diff or show");
            assert!(flag < command, "{words:?}");
        }
    }

    #[test]
    fn a_changed_file_mode_is_judged_as_by_0_3_1() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let home = HstackHome::new(folder.path().join("home"));
        let repo = repo(Path::new("/usr/bin"), EnvTemplates::default(), 30);
        let work = init_work(&folder.path().join("work"));
        let tests = work.join("tests");
        std::fs::create_dir_all(&tests).expect("a tests folder");
        let file = tests.join("a.test.ts");
        std::fs::write(&file, "x\n").expect("a test file");
        let base = commit_staged(&work, "base", true);
        set_mode(&file, 0o755);
        let head = commit_staged(&work, "mode", true);
        compare(&work, base, head, &home, &repo, "file_mode");
    }

    #[test]
    fn a_file_that_becomes_a_link_is_judged_as_by_0_3_1() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let home = HstackHome::new(folder.path().join("home"));
        let repo = repo(Path::new("/usr/bin"), EnvTemplates::default(), 30);
        let work = init_work(&folder.path().join("work"));
        let tests = work.join("tests");
        std::fs::create_dir_all(&tests).expect("a tests folder");
        std::fs::create_dir_all(work.join("src")).expect("a src folder");
        std::fs::write(work.join("src/a.ts"), "x\n").expect("a source file");
        let link = tests.join("link.test.ts");
        std::fs::write(&link, "../src/a.ts").expect("a regular file");
        let base = commit_staged(&work, "base", true);
        std::fs::remove_file(&link).expect("the old file");
        make_link(Path::new("../src/a.ts"), &link);
        let head = commit_staged(&work, "link", true);
        compare(&work, base, head, &home, &repo, "file_to_link");
    }

    #[test]
    fn a_changed_submodule_is_judged_as_by_0_3_1() {
        let folder = tempfile::tempdir().expect("a temp folder");
        let home = HstackHome::new(folder.path().join("home"));
        let repo = repo(Path::new("/usr/bin"), EnvTemplates::default(), 30);
        let library = init_work(&folder.path().join("library"));
        std::fs::write(library.join("lib.txt"), "one\n").expect("a library file");
        let first: CommitId = commit_staged(&library, "one", true);
        std::fs::write(library.join("lib.txt"), "two\n").expect("a library file");
        let second: CommitId = commit_staged(&library, "two", true);
        let work = init_work(&folder.path().join("work"));
        std::fs::create_dir_all(work.join("src")).expect("a src folder");
        std::fs::write(work.join("src/a.ts"), "x\n").expect("a source file");
        git_command(&work, &["add", "-A"]);
        git_command(
            &work,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{first},lib"),
            ],
        );
        let base = commit_staged(&work, "base", false);
        git_command(
            &work,
            &[
                "update-index",
                "--cacheinfo",
                &format!("160000,{second},lib"),
            ],
        );
        let head = commit_staged(&work, "submodule", false);
        compare(&work, base, head, &home, &repo, "submodule");
    }
}
