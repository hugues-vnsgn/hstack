use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::{ConfigError, resolve_repo_config};
use crate::drivers::{AgyQuota, agy_model_id, check_agy_quota, worker_env};
use crate::engine::EngineError;
use crate::forge::ForgeError;
use crate::os::cage::HIDDEN_SESSION;
use crate::os::process::{Command, Env, ProcessError, find_program, run};
use crate::os::stop::{self, Stopped};
use crate::pystr::{lines, repr, strip};
use crate::scratch::Scratch;
use crate::store::Ledger;
use crate::text::redact::redact_secrets;
use crate::types::{DoctorCheck, DoctorReport, DriverName, Ended, HstackHome, RepoConfig, Slug};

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
    let (mut checks, configs) = check_repos(home, repo_id);
    let workers = Workers::of(&configs, &mut checks);
    check_workers(&workers, &configs, &mut checks)?;
    check_accounts(&configs, &mut checks)?;
    checks.push(unless_stopped(crate::os::cage::check)?);
    checks.push(check_ledger(home));
    for check in &mut checks {
        check.detail = redact_secrets(&check.detail);
    }
    Ok(DoctorReport { checks })
}

/// Does a check that takes a stop for a fault of what it looks at.
fn unless_stopped(check: impl FnOnce() -> DoctorCheck) -> Result<DoctorCheck, Stopped> {
    let done = check();
    match stop::signal() {
        Some(signal) => Err(Stopped(signal)),
        None => Ok(done),
    }
}

/// The tools that the configs name, and the models that `agy` has to have quota for.
struct Workers {
    claude: bool,
    agy: bool,
    agy_models: Vec<String>,
}

impl Workers {
    /// A model that `agy` cannot have is a failed check.
    fn of(configs: &[RepoConfig], checks: &mut Vec<DoctorCheck>) -> Self {
        if configs.is_empty() {
            return Self {
                claude: true,
                agy: true,
                agy_models: vec![DEFAULT_VERIFIER_MODEL.to_owned()],
            };
        }
        let mut found = Self {
            claude: false,
            agy: false,
            agy_models: Vec::new(),
        };
        for config in configs {
            for (role, worker) in [
                ("builder", config.drivers.builder()),
                ("verifier", config.drivers.verifier()),
            ] {
                if worker.driver() == DriverName::Claude {
                    found.claude = true;
                    continue;
                }
                found.agy = true;
                match agy_model_id(worker.model(), worker.effort()) {
                    Ok(model) if found.agy_models.contains(&model) => {}
                    Ok(model) => found.agy_models.push(model),
                    Err(error) => checks.push(DoctorCheck::fail(
                        format!("agy_model:{}:{role}", config.repo_id),
                        error.to_string(),
                    )),
                }
            }
        }
        found
    }
}

fn check_repos(home: &HstackHome, repo_id: Option<&Slug>) -> (Vec<DoctorCheck>, Vec<RepoConfig>) {
    let names = match repo_id {
        Some(repo_id) => vec![repo_id.to_string()],
        None => config_names(home),
    };
    let mut checks = Vec::new();
    let mut configs = Vec::new();
    if names.is_empty() {
        let folder = home.repo_configs();
        checks.push(DoctorCheck::fail(
            "repos",
            format!("no *.toml repo configs under {}", folder.display()),
        ));
    }
    for name in names {
        let check = format!("repo:{name}");
        match load_named_repo(&name, home) {
            Err(error) => checks.push(DoctorCheck::fail(check, error.to_string())),
            Ok(config) if config.toolchain_path.to_string_lossy().contains(':') => {
                let folder = config.toolchain_path.display();
                let detail = format!("toolchain_path {folder} must not contain ':'");
                checks.push(DoctorCheck::fail(check, detail));
            }
            Ok(config) => {
                checks.push(DoctorCheck::pass(check, config.repo_path.to_string_lossy()));
                configs.push(config);
            }
        }
    }
    (checks, configs)
}

/// The names of the config files without their ending. A folder that cannot be read has none.
fn config_names(home: &HstackHome) -> Vec<String> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(home.repo_configs())
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.to_string_lossy().ends_with(".toml"))
        .collect();
    paths.sort();
    let stem = |path: &PathBuf| Some(path.file_stem()?.to_string_lossy().into_owned());
    paths
        .iter()
        .map(|path| stem(path).unwrap_or_default())
        .collect()
}

fn load_named_repo(name: &str, home: &HstackHome) -> Result<RepoConfig, ConfigError> {
    let repo_id: Slug = name
        .parse()
        .map_err(|_| ConfigError::RepoId(name.to_owned()))?;
    resolve_repo_config(&repo_id, home)
}

/// Starts each tool with `--version`, and asks `agy` what is left for each model.
fn check_workers(
    workers: &Workers,
    configs: &[RepoConfig],
    checks: &mut Vec<DoctorCheck>,
) -> Result<(), EngineError> {
    let mut toolchains: Vec<&Path> = Vec::new();
    for config in configs {
        if !toolchains.contains(&config.toolchain_path.as_path()) {
            toolchains.push(&config.toolchain_path);
        }
    }
    let scratch = Scratch::unrecorded();
    let folder = scratch.temp_folder("hstack-doctor-")?;
    let mut env = worker_env(folder.path(), &toolchains, &crate::os::user::home()?)?;
    if let Some(session) = HIDDEN_SESSION {
        env.insert(session.to_owned(), folder.path().into());
    }
    if workers.claude {
        let program = find_program("claude", &env);
        checks.push(check_version(
            "claude",
            program.as_deref(),
            &env,
            folder.path(),
        )?);
    }
    if !workers.agy {
        return Ok(());
    }
    let agy = find_program("agy", &env);
    checks.push(check_version("agy", agy.as_deref(), &env, folder.path())?);
    for model in &workers.agy_models {
        let name = format!("agy_quota:{model}");
        let Some(agy) = &agy else {
            checks.push(DoctorCheck::fail(name, "agy not found on PATH"));
            continue;
        };
        checks.push(match check_agy_quota(model, agy, &env, folder.path())? {
            AgyQuota::Left => DoctorCheck::pass(name, "ok"),
            AgyQuota::Exhausted(why) | AgyQuota::Unreadable(why) => {
                let why = if why.is_empty() { "ok" } else { &why };
                DoctorCheck::fail(name, why)
            }
        });
    }
    Ok(())
}

fn check_version(
    name: &str,
    program: Option<&Path>,
    env: &Env,
    cwd: &Path,
) -> Result<DoctorCheck, EngineError> {
    let Some(program) = program else {
        return Ok(DoctorCheck::fail(name, format!("{name} not found on PATH")));
    };
    let command = Command::new(program, env, VERSION_TIMEOUT)
        .args(["--version"])
        .cwd(cwd);
    let exit = match run(&command) {
        Ok(exit) => exit,
        Err(ProcessError::Stopped(stopped)) => return Err(stopped.into()),
        Err(error) => return Ok(DoctorCheck::fail(name, error.to_string())),
    };
    let Ended::Exited(code) = exit.end else {
        let command = [repr(&program.to_string_lossy()), repr("--version")].join(", ");
        let seconds = VERSION_TIMEOUT.as_secs();
        let detail = format!("Command '[{command}]' timed out after {seconds} seconds");
        return Ok(DoctorCheck::fail(name, detail));
    };
    let said = if exit.stdout.is_empty() {
        &exit.stderr
    } else {
        &exit.stdout
    };
    // Before the cut, because half a secret is one that nobody would recognize.
    let said = redact_secrets(strip(&String::from_utf8_lossy(said)));
    let first = if said.is_empty() {
        format!("exit {code}")
    } else {
        lines(&said).first().copied().unwrap_or("").to_owned()
    };
    let shown: String = first.chars().take(200).collect();
    Ok(if code == 0 {
        DoctorCheck::pass(name, shown)
    } else {
        DoctorCheck::fail(name, format!("exited {code}: {shown}"))
    })
}

/// Asks for the token of each account once, with the tools of the first repo that has it.
fn check_accounts(
    configs: &[RepoConfig],
    checks: &mut Vec<DoctorCheck>,
) -> Result<(), EngineError> {
    let mut asked: Vec<&str> = Vec::new();
    for config in configs {
        let account = config.forge_account.as_str();
        if asked.contains(&account) {
            continue;
        }
        asked.push(account);
        let name = format!("forge:{account}");
        checks.push(
            match crate::forge::read_token(account, &config.toolchain_path) {
                Ok(_) => DoctorCheck::pass(name, "token readable"),
                Err(ForgeError::Stopped(stopped)) => return Err(stopped.into()),
                Err(error) => DoctorCheck::fail(name, error.to_string()),
            },
        );
    }
    Ok(())
}

fn check_ledger(home: &HstackHome) -> DoctorCheck {
    let name = "sqlite_ledger";
    match Ledger::new(home.clone()).check_health() {
        Ok((mode, foreign_keys)) => DoctorCheck {
            name: name.to_owned(),
            passed: mode == "wal" && foreign_keys,
            detail: format!(
                "journal_mode={mode}, foreign_keys={}",
                i32::from(foreign_keys)
            ),
        },
        Err(error) => DoctorCheck::fail(name, error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::os::fs::resolve;
    use crate::os::testing::{another_hstack, make_link, soon, write_program};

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
    fn run_doctor_shows_the_cage_check_and_refuses_a_ledger_that_is_a_link() {
        let site = Site::new();
        let report = run_doctor(&site.home, Some(&widgets())).unwrap();
        let cage = crate::os::cage::check();
        assert_eq!(by_name(&report, &cage.name), &cage);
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

    #[test]
    #[ignore = "another test starts it as a process of its own"]
    fn is_stopped_in_a_check() {
        stop::listen().unwrap();
        let check = || {
            let own = std::process::id().to_string();
            let sent = std::process::Command::new("kill").arg(own).status();
            assert!(sent.unwrap().success() && soon(|| stop::signal().is_some()));
            DoctorCheck::fail("sandbox", "stopped by a signal")
        };
        let stopped = unless_stopped(check);
        assert_eq!(stopped, Err(Stopped(stop::StopSignal::Terminate)));
    }

    #[test]
    fn a_stop_in_the_cage_check_is_no_fault_of_the_cage() {
        let mut hstack = another_hstack(module_path!(), "is_stopped_in_a_check");
        assert!(hstack.status().unwrap().success());
        let fine = DoctorCheck::pass("sandbox", "ok");
        assert_eq!(unless_stopped(|| fine.clone()), Ok(fine));
    }

    #[test]
    fn run_doctor_asks_for_the_token_of_each_account_once() {
        let site = Site::new();
        let config = fs::read_to_string(site.home.repo_config(&widgets())).unwrap();
        for (repo_id, account) in [("a-shared", "octo"), ("x-other", "hubot")] {
            let config = config
                .replace("\"widgets\"", &format!("\"{repo_id}\""))
                .replace("\"octo\"", &format!("\"{account}\""));
            fs::write(site.home.repo_config(&repo_id.parse().unwrap()), config).unwrap();
        }
        write_program(
            &site.toolchain.join("gh"),
            "#!/bin/sh\ncase \"$*\" in *hubot*) echo 'no such login' >&2; exit 1;; esac\necho a-token\n",
        );
        let report = run_doctor(&site.home, None).unwrap();
        let accounts = report.checks.iter().filter_map(|check| {
            let account = check.name.strip_prefix("forge:")?;
            Some((account, check.passed))
        });
        assert_eq!(
            accounts.collect::<Vec<_>>(),
            [("octo", true), ("hubot", false)]
        );
    }
}
