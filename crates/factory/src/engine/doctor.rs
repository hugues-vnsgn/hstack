use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::{ConfigError, resolve_repo_config};
use crate::drivers::{AgyQuota, agy_model_id, check_agy_quota, worker_env};
use crate::engine::EngineError;
use crate::forge::ForgeError;
use crate::os::process::{Command, Env, ProcessError, find_program, run};
use crate::pystr::{lines, repr, strip};
use crate::scratch::Scratch;
use crate::store::Ledger;
use crate::text::redact::redact_secrets;
use crate::types::{
    DoctorCheck, DoctorReport, DriverName, Ended, HstackHome, RepoConfig, Slug, WorkerConfig,
};

const DEFAULT_VERIFIER_MODEL: &str = "gemini-4-neon-high";
const VERSION_TIMEOUT: Duration = Duration::from_secs(15);

/// Checks what a run needs: the repo configs, both tools, the quotas of `agy`, the forge accounts,
/// the cage and the ledger. Without `repo_id` it looks at every config.
///
/// Something that is wrong is a failed check. Without any config it checks both tools and one
/// default model.
///
/// # Errors
///
/// If hStack must end, and if there is no temporary folder to start a tool in.
pub fn run_doctor(home: &HstackHome, repo_id: Option<&Slug>) -> Result<DoctorReport, EngineError> {
    let (mut checks, configs) = check_repos(home, repo_id)?;
    let mut toolchain_dirs: Vec<PathBuf> = Vec::new();
    for config in &configs {
        if !toolchain_dirs.contains(&config.toolchain_path) {
            toolchain_dirs.push(config.toolchain_path.clone());
        }
    }
    let mut raw_agy_models: Vec<String> = Vec::new();
    let (need_claude, need_agy) = if configs.is_empty() {
        raw_agy_models.push(DEFAULT_VERIFIER_MODEL.to_owned());
        (true, true)
    } else {
        let (mut claude, mut agy) = (false, false);
        for config in &configs {
            for (role, worker) in [
                ("builder", config.drivers.builder()),
                ("verifier", config.drivers.verifier()),
            ] {
                match worker.driver() {
                    DriverName::Claude => claude = true,
                    DriverName::Agy => {
                        agy = true;
                        add_agy_model(&mut checks, &mut raw_agy_models, config, role, worker);
                    }
                }
            }
        }
        (claude, agy)
    };
    let mut agy_models: Vec<String> = Vec::new();
    for model in raw_agy_models {
        if !agy_models.contains(&model) {
            agy_models.push(model);
        }
    }
    {
        let scratch = Scratch::unrecorded();
        let folder = scratch.temp_folder("hstack-doctor-")?;
        let scratch_dir = folder.path();
        let first: Vec<&Path> = toolchain_dirs.iter().map(PathBuf::as_path).collect();
        let user_home = crate::os::user::home()?;
        let env = worker_env(scratch_dir, &first, &user_home)?;
        if need_claude {
            let (check, _) = check_cli_version("claude", "claude", &env, scratch_dir)?;
            checks.push(check);
        }
        let mut agy_resolved: Option<PathBuf> = None;
        if need_agy {
            let (check, resolved) = check_cli_version("agy", "agy", &env, scratch_dir)?;
            checks.push(check);
            agy_resolved = resolved;
        }
        for model_id in &agy_models {
            let check = match &agy_resolved {
                None => DoctorCheck {
                    name: format!("agy_quota:{model_id}"),
                    passed: false,
                    detail: "agy not found on PATH".to_owned(),
                },
                Some(agy) => {
                    let quota = check_agy_quota(model_id, agy, &env, scratch_dir)?;
                    let (passed, detail) = match quota {
                        AgyQuota::Left => (true, "ok".to_owned()),
                        AgyQuota::Exhausted(text) | AgyQuota::Unreadable(text) => {
                            let detail = if text.is_empty() {
                                "ok".to_owned()
                            } else {
                                text
                            };
                            (false, detail)
                        }
                    };
                    DoctorCheck {
                        name: format!("agy_quota:{model_id}"),
                        passed,
                        detail,
                    }
                }
            };
            checks.push(check);
        }
    }
    let mut seen_accounts: Vec<(String, PathBuf)> = Vec::new();
    for config in &configs {
        if !seen_accounts
            .iter()
            .any(|(account, _)| account == &config.forge_account)
        {
            seen_accounts.push((config.forge_account.clone(), config.toolchain_path.clone()));
        }
    }
    for (account, toolchain) in seen_accounts {
        match crate::forge::read_token(&account, &toolchain) {
            Ok(_) => checks.push(DoctorCheck {
                name: format!("forge:{account}"),
                passed: true,
                detail: "token readable".to_owned(),
            }),
            Err(ForgeError::Stopped(stopped)) => return Err(stopped.into()),
            Err(error) => checks.push(DoctorCheck {
                name: format!("forge:{account}"),
                passed: false,
                detail: redact_secrets(&error.to_string()),
            }),
        }
    }
    checks.push(crate::os::cage::check());
    checks.push(check_ledger(home));
    for check in &mut checks {
        check.detail = redact_secrets(&check.detail);
    }
    Ok(DoctorReport { checks })
}

fn add_agy_model(
    checks: &mut Vec<DoctorCheck>,
    models: &mut Vec<String>,
    config: &RepoConfig,
    role: &str,
    worker: &WorkerConfig,
) {
    match agy_model_id(worker.model(), worker.effort()) {
        Ok(model_id) => models.push(model_id),
        Err(error) => checks.push(DoctorCheck {
            name: format!("agy_model:{}:{role}", config.repo_id),
            passed: false,
            detail: redact_secrets(&error.to_string()),
        }),
    }
}

fn check_repos(
    home: &HstackHome,
    repo_id: Option<&Slug>,
) -> Result<(Vec<DoctorCheck>, Vec<RepoConfig>), EngineError> {
    let mut checks = Vec::new();
    let mut configs = Vec::new();
    if let Some(repo_id) = repo_id {
        match resolve_repo_config(repo_id, home) {
            Err(error) => checks.push(config_failed(repo_id.as_str(), &error)),
            Ok(config) => judge_config(&mut checks, &mut configs, config),
        }
        return Ok((checks, configs));
    }
    let repos_dir = home.repo_configs();
    let mut paths: Vec<PathBuf> = if repos_dir.is_dir() {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(&repos_dir)
            .map_err(|source| crate::os::fs::FsError::new(&repos_dir, source))?
        {
            let path = entry
                .map_err(|source| crate::os::fs::FsError::new(&repos_dir, source))?
                .path();
            if path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".toml"))
            {
                found.push(path);
            }
        }
        found.sort();
        found
    } else {
        Vec::new()
    };
    if paths.is_empty() {
        checks.push(DoctorCheck {
            name: "repos".to_owned(),
            passed: false,
            detail: format!("no *.toml repo configs under {}", repos_dir.display()),
        });
        return Ok((checks, configs));
    }
    for path in paths.drain(..) {
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        match load_named_repo(&stem, home) {
            Err(error) => checks.push(config_failed(&stem, &error)),
            Ok(config) => judge_config(&mut checks, &mut configs, config),
        }
    }
    Ok((checks, configs))
}

fn load_named_repo(stem: &str, home: &HstackHome) -> Result<RepoConfig, ConfigError> {
    let slug: Slug = stem
        .parse()
        .map_err(|_| ConfigError::RepoId(stem.to_owned()))?;
    resolve_repo_config(&slug, home)
}

fn config_failed(name: &str, error: &ConfigError) -> DoctorCheck {
    DoctorCheck {
        name: format!("repo:{name}"),
        passed: false,
        detail: redact_secrets(&error.to_string()),
    }
}

fn judge_config(checks: &mut Vec<DoctorCheck>, configs: &mut Vec<RepoConfig>, config: RepoConfig) {
    if config.toolchain_path.to_string_lossy().contains(':') {
        checks.push(DoctorCheck {
            name: format!("repo:{}", config.repo_id),
            passed: false,
            detail: format!(
                "toolchain_path {} must not contain ':'",
                config.toolchain_path.display()
            ),
        });
    } else {
        checks.push(DoctorCheck {
            name: format!("repo:{}", config.repo_id),
            passed: true,
            detail: config.repo_path.to_string_lossy().into_owned(),
        });
        configs.push(config);
    }
}

fn check_cli_version(
    name: &str,
    binary: &str,
    env: &Env,
    cwd: &Path,
) -> Result<(DoctorCheck, Option<PathBuf>), EngineError> {
    let Some(resolved) = find_program(binary, env) else {
        return Ok((
            DoctorCheck {
                name: name.to_owned(),
                passed: false,
                detail: format!("{binary} not found on PATH"),
            },
            None,
        ));
    };
    let command = Command::new(&resolved, env, VERSION_TIMEOUT)
        .args(["--version"])
        .cwd(cwd);
    let exit = match run(&command) {
        Ok(exit) => exit,
        Err(ProcessError::Stopped(stopped)) => return Err(stopped.into()),
        Err(error) => {
            return Ok((
                DoctorCheck {
                    name: name.to_owned(),
                    passed: false,
                    detail: redact_secrets(&error.to_string()),
                },
                Some(resolved),
            ));
        }
    };
    let code = match exit.end {
        Ended::TimedOut => {
            let args = [repr(&resolved.to_string_lossy()), repr("--version")].join(", ");
            let detail = format!(
                "Command '[{args}]' timed out after {} seconds",
                VERSION_TIMEOUT.as_secs()
            );
            return Ok((
                DoctorCheck {
                    name: name.to_owned(),
                    passed: false,
                    detail: redact_secrets(&detail),
                },
                Some(resolved),
            ));
        }
        Ended::Exited(code) => code,
    };
    let raw = if exit.stdout.is_empty() {
        &exit.stderr
    } else {
        &exit.stdout
    };
    let decoded = String::from_utf8_lossy(raw);
    let output = redact_secrets(strip(&decoded));
    let first = if output.is_empty() {
        format!("exit {code}")
    } else {
        lines(&output).first().copied().unwrap_or("").to_owned()
    };
    let shown: String = first.chars().take(200).collect();
    let detail = if code == 0 {
        shown
    } else {
        format!("exited {code}: {shown}")
    };
    Ok((
        DoctorCheck {
            name: name.to_owned(),
            passed: code == 0,
            detail,
        },
        Some(resolved),
    ))
}

fn check_ledger(home: &HstackHome) -> DoctorCheck {
    match Ledger::new(home.clone()).check_health() {
        Ok((mode, foreign_keys)) => DoctorCheck {
            name: "sqlite_ledger".to_owned(),
            passed: mode == "wal" && foreign_keys,
            detail: format!(
                "journal_mode={mode}, foreign_keys={}",
                i32::from(foreign_keys)
            ),
        },
        Err(error) => DoctorCheck {
            name: "sqlite_ledger".to_owned(),
            passed: false,
            detail: redact_secrets(&error.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::os::fs::resolve;
    use crate::os::testing::{make_link, write_program};

    const TOKEN: &str = "opaque_doctor_token_0123";

    struct Site {
        _folder: TempDir,
        root: PathBuf,
        home: HstackHome,
        owner: PathBuf,
        toolchain: PathBuf,
        drivers: [(&'static str, &'static str, &'static str); 2],
        read_only: Vec<PathBuf>,
    }

    impl Site {
        fn new() -> Self {
            let folder = tempdir().unwrap();
            let root = resolve(folder.path());
            let owner = root.join("owner");
            let toolchain = root.join("toolchain");
            let hstack = root.join("hstack-home");
            fs::create_dir_all(&owner).unwrap();
            fs::create_dir_all(&toolchain).unwrap();
            fs::create_dir_all(hstack.join("repos")).unwrap();
            let site = Self {
                _folder: folder,
                root,
                home: HstackHome::new(hstack),
                owner,
                toolchain,
                drivers: [
                    ("claude", "claude-opus-5-6", "high"),
                    ("agy", "gemini-4-neon", "high"),
                ],
                read_only: Vec::new(),
            };
            site.write_config();
            site.set_claude(0);
            site.set_agy(0, 1.0, 1.0);
            site.set_gh(false);
            site
        }

        fn write_config(&self) {
            let path = self.home.repo_config(&"widgets".parse().unwrap());
            let path_text = |path: &Path| {
                format!(
                    "\"{}\"",
                    path.to_string_lossy()
                        .replace('\\', "\\\\")
                        .replace('"', "\\\"")
                )
            };
            let read_only = self
                .read_only
                .iter()
                .map(|path| path_text(path))
                .collect::<Vec<_>>()
                .join(", ");
            let [(bd, bm, be), (vd, vm, ve)] = self.drivers;
            let deps = self.home.root().join("deps-cache");
            let text = format!(
                "repo_id = \"widgets\"\n\
                 repo_path = {}\n\
                 default_base_branch = \"main\"\n\
                 forge_account = \"octo\"\n\
                 toolchain_path = {}\n\
                 \n[drivers]\n\
                 builder_driver = \"{bd}\"\n\
                 builder_model = \"{bm}\"\n\
                 builder_effort = \"{be}\"\n\
                 verifier_driver = \"{vd}\"\n\
                 verifier_model = \"{vm}\"\n\
                 verifier_effort = \"{ve}\"\n\
                 {maybe_read_only}\
                 \n[budgets]\n\
                 max_fix_rounds = 2\n\
                 max_builder_turns = 30\n\
                 max_builder_budget_usd = 5.0\n\
                 max_worker_timeout_s = 120\n\
                 \n[setup]\n\
                 deps_cache_dir = {}\n\
                 lockfiles = []\n\
                 install_commands = []\n\
                 \n[verification]\n\
                 tier1_commands = [[\"true\"]]\n\
                 protected_paths = []\n\
                 protected_existing_paths = []\n\
                 protected_package_json_keys = []\n\
                 sandbox_allow = []\n",
                path_text(&self.owner),
                path_text(&self.toolchain),
                path_text(&deps),
                maybe_read_only = if read_only.is_empty() {
                    String::new()
                } else {
                    format!("read_only_dirs = [{read_only}]\n")
                },
            );
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn set_drivers(&mut self, legal: [(&'static str, &'static str, &'static str); 2]) {
            self.drivers = legal;
            self.write_config();
        }

        fn set_claude(&self, code: i32) {
            let line = if code == 0 {
                "claude 2.1.348"
            } else {
                "claude 2.1.348 token=hunter2secret"
            };
            write_program(
                &self.toolchain.join("claude"),
                &format!("#!/bin/sh\nprintf '%s\\n' '{line}'\nexit {code}\n"),
            );
        }

        fn set_agy(&self, code: i32, gemini_left: f64, claude_left: f64) {
            let json = format!(
                "{{\"command\":{{\"data\":{{\"groups\":[\
                 {{\"name\":\"Gemini Models\",\"buckets\":[{{\"id\":\"weekly\",\"remaining_fraction\":{gemini_left},\"reset_time\":\"2026-12-20T00:00:00Z\"}}]}},\
                 {{\"name\":\"Claude and GPT models\",\"buckets\":[{{\"id\":\"weekly\",\"remaining_fraction\":{claude_left},\"reset_time\":\"2026-12-20T00:00:00Z\"}}]}}]}}}}}}"
            );
            write_program(
                &self.toolchain.join("agy"),
                &format!(
                    "#!/bin/sh\n\
                     if [ \"$1\" = \"--version\" ]; then printf 'agy 1.6.0\\n'; exit {code}; fi\n\
                     if [ \"$1\" = \"usage\" ]; then printf '%s\\n' '{json}'; exit 0; fi\n\
                     exit 2\n"
                ),
            );
        }

        fn set_gh(&self, fail: bool) {
            let body = if fail {
                "printf 'no token=hunter2secret for octo\\n' >&2; exit 1".to_owned()
            } else {
                format!("printf '%s\\n' '{TOKEN}'; exit 0")
            };
            write_program(
                &self.toolchain.join("gh"),
                &format!(
                    "#!/bin/sh\n\
                     if [ \"$1\" = \"auth\" ] && [ \"$2\" = \"token\" ]; then {body}; fi\n\
                     exit 9\n"
                ),
            );
        }
    }

    fn widgets() -> Slug {
        "widgets".parse().unwrap()
    }

    fn by_name<'a>(report: &'a DoctorReport, name: &str) -> &'a DoctorCheck {
        report
            .checks
            .iter()
            .find(|check| check.name == name)
            .unwrap_or_else(|| panic!("no check {name}: {:?}", report.checks))
    }

    #[test]
    fn run_doctor_passes_when_healthy_and_reports_every_failure_mode() {
        let mut site = Site::new();
        let report = run_doctor(&site.home, Some(&widgets())).unwrap();
        assert_eq!(report.passed(), crate::os::cage::check().passed);
        for name in [
            "repo:widgets",
            "claude",
            "agy",
            "agy_quota:gemini-4-neon-high",
            "forge:octo",
            "sqlite_ledger",
        ] {
            assert!(by_name(&report, name).passed, "{name}: {:?}", report.checks);
        }
        assert_eq!(
            by_name(&report, "sqlite_ledger").detail,
            "journal_mode=wal, foreign_keys=1"
        );
        assert_eq!(
            by_name(&report, "agy_quota:gemini-4-neon-high").detail,
            "ok"
        );

        site.set_agy(0, 0.0, 1.0);
        let report = run_doctor(&site.home, None).unwrap();
        assert!(!report.passed());
        assert!(
            !by_name(&report, "agy_quota:gemini-4-neon-high").passed,
            "{:?}",
            report.checks
        );

        site.set_claude(1);
        site.set_agy(0, 1.0, 1.0);
        site.set_gh(true);
        let report = run_doctor(&site.home, Some(&widgets())).unwrap();
        assert!(!report.passed());
        let claude = by_name(&report, "claude");
        assert!(!claude.passed);
        assert!(claude.detail.contains("[REDACTED]"), "{}", claude.detail);
        assert!(
            !claude.detail.contains("hunter2secret"),
            "{}",
            claude.detail
        );
        let forge = by_name(&report, "forge:octo");
        assert!(!forge.passed);
        assert!(forge.detail.contains("[REDACTED]"), "{}", forge.detail);
        assert!(!forge.detail.contains("hunter2secret"), "{}", forge.detail);

        let empty = site.root.join("empty-doctor-home");
        let report = run_doctor(&HstackHome::new(resolve(&empty)), None).unwrap();
        assert!(!report.passed());
        for name in ["repos", "claude", "agy", "agy_quota:gemini-4-neon-high"] {
            by_name(&report, name);
        }
        assert!(!empty.exists());

        site.set_drivers([
            ("agy", "claude-opus-5-5", "high"),
            ("agy", "gemini-4-neon", "high"),
        ]);
        fs::remove_file(site.toolchain.join("claude")).unwrap();
        site.set_agy(0, 1.0, 1.0);
        site.set_gh(false);
        let report = run_doctor(&site.home, Some(&widgets())).unwrap();
        let names: Vec<&str> = report
            .checks
            .iter()
            .map(|check| check.name.as_str())
            .collect();
        assert!(!names.contains(&"claude"), "{names:?}");
        assert!(by_name(&report, "agy").passed);
        assert!(by_name(&report, "agy_quota:claude-opus-5-5-high").passed);
        assert!(by_name(&report, "agy_quota:gemini-4-neon-high").passed);
        assert!(
            names
                .iter()
                .position(|name| *name == "agy_quota:claude-opus-5-5-high")
                < names
                    .iter()
                    .position(|name| *name == "agy_quota:gemini-4-neon-high")
        );

        site.set_agy(0, 1.0, 0.0);
        let report = run_doctor(&site.home, Some(&widgets())).unwrap();
        assert!(!by_name(&report, "agy_quota:claude-opus-5-5-high").passed);
    }

    #[test]
    fn run_doctor_reports_a_missing_read_only_folder() {
        let mut site = Site::new();
        let crates = [site.root.join("crate-a"), site.root.join("crate-b")];
        for folder in &crates {
            fs::create_dir(folder).unwrap();
        }
        site.read_only = crates.to_vec();
        site.write_config();
        let report = run_doctor(&site.home, Some(&widgets())).unwrap();
        assert!(by_name(&report, "repo:widgets").passed);
        fs::remove_dir(&crates[1]).unwrap();
        for repo_id in [Some(widgets()), None] {
            let report = run_doctor(&site.home, repo_id.as_ref()).unwrap();
            let check = by_name(&report, "repo:widgets");
            assert!(!check.passed, "{check:?}");
            assert!(
                check
                    .detail
                    .contains("read_only_dirs[1] must be an existing folder"),
                "{}",
                check.detail
            );
            assert!(
                check
                    .detail
                    .contains(&crates[1].to_string_lossy().to_string()),
                "{}",
                check.detail
            );
        }
    }

    #[test]
    fn run_doctor_fails_when_sandbox_does_not_enforce_deny_or_ledger_is_symlink() {
        let site = Site::new();
        let report = run_doctor(&site.home, Some(&widgets())).unwrap();
        let cage = crate::os::cage::check();
        assert_eq!(by_name(&report, "sandbox_exec"), &cage);
        if !crate::os::cage::IS_SUPPORTED {
            assert!(!cage.passed);
        }
        let target = site.root.join("real.db");
        fs::write(&target, b"").unwrap();
        make_link(&target, &site.home.root().join("ledger.db"));
        let report = run_doctor(&site.home, Some(&widgets())).unwrap();
        let ledger = by_name(&report, "sqlite_ledger");
        assert!(!ledger.passed);
        assert!(ledger.detail.contains("symlink"), "{}", ledger.detail);
    }

    #[test]
    fn run_doctor_hides_a_secret_in_a_repo_path() {
        let mut site = Site::new();
        site.owner = site.root.join("token=hunter2secret");
        fs::create_dir_all(&site.owner).unwrap();
        site.write_config();
        let report = run_doctor(&site.home, Some(&widgets())).unwrap();
        let check = by_name(&report, "repo:widgets");
        assert!(check.passed, "{check:?}");
        assert!(!check.detail.contains("hunter2secret"), "{}", check.detail);
        assert!(check.detail.contains("[REDACTED]"), "{}", check.detail);
    }

    #[test]
    fn run_doctor_reports_invalid_agy_model_without_crashing() {
        let mut site = Site::new();
        site.set_drivers([
            ("agy", "claude-high", "high"),
            ("agy", "gemini-4-neon", "high"),
        ]);
        let report = run_doctor(&site.home, Some(&widgets())).unwrap();
        assert!(!report.passed());
        let invalid = by_name(&report, "agy_model:widgets:builder");
        assert!(!invalid.passed);
        assert!(
            invalid.detail.contains("model family"),
            "{}",
            invalid.detail
        );
        assert!(by_name(&report, "agy_quota:gemini-4-neon-high").passed);
    }
}
