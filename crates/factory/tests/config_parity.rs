use std::path::{Path, PathBuf};

use hstack_factory::config::{
    ConfigError, hstack_home, load_holdout_set, load_repo_config, load_spec_and_repo,
    parse_work_item_spec, resolve_repo_config,
};
use hstack_factory::pystr::repr;
use hstack_factory::types::{
    Argv, CommitId, DriverName, HoldoutSet, HstackHome, IssueUrl, RepoConfig, RunId, Slug,
    TrustedAuthors, TypesError, WorkItemSpec,
};
use hstack_factory::{forge, git};
use serde_json::{Value, json};

mod support;

fn path_of(text: &str) -> PathBuf {
    PathBuf::from(text)
}

fn home_of(text: &str) -> HstackHome {
    HstackHome::new(PathBuf::from(text))
}

fn words_value(argv: &Argv) -> Value {
    Value::Array(
        argv.words()
            .iter()
            .map(|word| Value::String(word.clone()))
            .collect(),
    )
}

fn commands_value(commands: &[Argv]) -> Value {
    Value::Array(commands.iter().map(words_value).collect())
}

fn encode_spec(spec: &WorkItemSpec) -> Value {
    json!({
        "work_item_id": spec.work_item_id.as_str(),
        "repo_id": spec.repo_id.as_str(),
        "title": spec.title.as_str(),
        "base_branch": spec.base_branch.as_str(),
        "allowed_protected_paths": spec.allowed_protected_paths.iter().map(String::as_str).collect::<Vec<_>>(),
        "body": spec.body.as_str(),
        "spec_path": spec.spec_path.to_string_lossy(),
        "spec_sha256": spec.spec_sha256.as_str(),
        "source": spec.source.as_ref().map(IssueUrl::as_str),
        "allowed_failing_base_commands": commands_value(&spec.allowed_failing_base_commands),
        "holdouts": spec.holdouts.iter().map(Slug::as_str).collect::<Vec<_>>(),
    })
}

fn encode_repo(repo: &RepoConfig) -> Value {
    let drivers = json!({
        "builder_driver": repo.drivers.builder().driver().as_str(),
        "builder_model": repo.drivers.builder().model().as_str(),
        "builder_effort": repo.drivers.builder().effort().as_str(),
        "verifier_driver": repo.drivers.verifier().driver().as_str(),
        "verifier_model": repo.drivers.verifier().model().as_str(),
        "verifier_effort": repo.drivers.verifier().effort().as_str(),
        "allow_same_vendor_verifier": repo.drivers.allows_same_vendor_verifier(),
        "read_only_dirs": repo.drivers.read_only_dirs_for(DriverName::Claude).iter().map(|path| path.to_string_lossy().into_owned()).collect::<Vec<_>>(),
    });
    let budgets = json!({
        "max_fix_rounds": repo.budgets.max_fix_rounds(),
        "max_builder_turns": repo.budgets.max_builder_turns().get(),
        "max_builder_budget_usd": repo.budgets.max_builder_budget_usd(),
        "max_worker_timeout_s": repo.budgets.max_worker_timeout().as_secs(),
    });
    let env: Vec<Value> = repo
        .setup
        .env
        .0
        .iter()
        .map(|(name, value)| json!([name, value]))
        .collect();
    let setup = json!({
        "deps_cache_dir": repo.setup.deps_cache_dir.to_string_lossy(),
        "lockfiles": repo.setup.lockfiles.iter().map(String::as_str).collect::<Vec<_>>(),
        "install_commands": commands_value(&repo.setup.install_commands),
        "cache_dirs": repo.setup.cache_dirs.iter().map(String::as_str).collect::<Vec<_>>(),
        "env": env,
    });
    let verification = json!({
        "tier1_commands": commands_value(&repo.verification.tier1_commands),
        "protected_paths": repo.verification.protected_paths.iter().map(String::as_str).collect::<Vec<_>>(),
        "protected_existing_paths": repo.verification.protected_existing_paths.iter().map(String::as_str).collect::<Vec<_>>(),
        "protected_package_json_keys": repo.verification.protected_package_json_keys.iter().map(String::as_str).collect::<Vec<_>>(),
        "sandbox_allow": repo.verification.sandbox_allow.iter().map(|item| item.as_str()).collect::<Vec<_>>(),
        "format_commands": commands_value(&repo.verification.format_commands),
    });
    let trusted_authors: Vec<&str> = match &repo.trusted_authors {
        TrustedAuthors::ForgeAccount => vec![repo.forge_account.as_str()],
        TrustedAuthors::Listed(logins) => logins.iter().map(|login| login.as_str()).collect(),
    };
    json!({
        "repo_id": repo.repo_id.as_str(),
        "repo_path": repo.repo_path.to_string_lossy(),
        "default_base_branch": repo.default_base_branch.as_str(),
        "forge_account": repo.forge_account.as_str(),
        "toolchain_path": repo.toolchain_path.to_string_lossy(),
        "drivers": drivers,
        "budgets": budgets,
        "setup": setup,
        "verification": verification,
        "trusted_authors": trusted_authors,
    })
}

fn encode_holdout(set: &HoldoutSet) -> Value {
    let files: Vec<Value> = set
        .files
        .iter()
        .map(|(path, data)| json!([path, support::bytes_value(data)]))
        .collect();
    let references: Vec<Value> = set
        .references
        .iter()
        .map(|(name, data)| json!([name, support::bytes_value(data)]))
        .collect();
    json!({
        "name": set.name.as_str(),
        "sha256": set.sha256.as_str(),
        "files": files,
        "commands": commands_value(&set.commands),
        "references": references,
    })
}

fn dispatch(call: &str, args: &Value) -> Result<Value, String> {
    match call {
        "default_hstack_home" => {
            let path = hstack_home(None).map_err(|err| err.to_string())?;
            Ok(Value::String(path.to_string_lossy().into_owned()))
        }
        "parse_spec" => {
            let raw = support::bytes_of(support::arg(args, "raw"));
            let path = path_of(support::arg_str(args, "path"));
            let default = support::optional_str(args, "default_base_branch");
            let spec = parse_work_item_spec(&raw, &path, default).map_err(|err| err.to_string())?;
            Ok(encode_spec(&spec))
        }
        "load_spec_and_repo" => {
            let path = path_of(support::arg_str(args, "path"));
            let home = home_of(support::arg_str(args, "hstack_home"));
            let (spec, repo) = load_spec_and_repo(&path, &home).map_err(|err| err.to_string())?;
            Ok(json!({ "spec": encode_spec(&spec), "repo_id": repo.repo_id.as_str() }))
        }
        "load_repo_config" => {
            let path = path_of(support::arg_str(args, "path"));
            let home = match support::optional_str(args, "hstack_home") {
                Some(text) => home_of(text),
                None => {
                    let path = hstack_home(None).map_err(|err| err.to_string())?;
                    HstackHome::new(path)
                }
            };
            let config = load_repo_config(&path, &home).map_err(|err| err.to_string())?;
            Ok(encode_repo(&config))
        }
        "resolve_repo_config" => {
            let repo_id = support::arg_str(args, "repo_id");
            let parsed = repo_id
                .parse::<Slug>()
                .map_err(|_| ConfigError::RepoId(repo_id.to_owned()).to_string())?;
            let home = match support::optional_str(args, "hstack_home") {
                Some(text) => home_of(text),
                None => {
                    let path = hstack_home(None).map_err(|err| err.to_string())?;
                    HstackHome::new(path)
                }
            };
            let config = resolve_repo_config(&parsed, &home).map_err(|err| err.to_string())?;
            Ok(encode_repo(&config))
        }
        "load_holdout_set" => {
            let home = home_of(support::arg_str(args, "hstack_home"));
            let repo_text = support::arg_str(args, "repo_id");
            let name_text = support::arg_str(args, "name");
            let repo_id = repo_text
                .parse::<Slug>()
                .map_err(|_| ConfigError::RepoId(repo_text.to_owned()).to_string())?;
            let name = name_text
                .parse::<Slug>()
                .map_err(|_| ConfigError::RepoId(name_text.to_owned()).to_string())?;
            let set = load_holdout_set(&home, &repo_id, &name).map_err(|err| err.to_string())?;
            Ok(encode_holdout(&set))
        }
        "run_id" => {
            let text = support::arg_str(args, "text");
            let run = text
                .parse::<RunId>()
                .map_err(|err: TypesError| err.to_string())?;
            Ok(Value::String(run.as_str().to_owned()))
        }
        "commit_id" => {
            let text = support::arg_str(args, "text");
            let commit = text
                .parse::<CommitId>()
                .map_err(|err: TypesError| err.to_string())?;
            Ok(Value::String(commit.as_str().to_owned()))
        }
        "issue_url" => {
            let text = support::arg_str(args, "text");
            let url = text
                .parse::<IssueUrl>()
                .map_err(|err: TypesError| err.to_string())?;
            Ok(Value::String(url.reference()))
        }
        "branch" => {
            let text = support::arg_str(args, "text");
            let git = git::Git::new(Path::new(""));
            git.check_branch(text).map_err(|err| err.to_string())?;
            Ok(Value::String(text.to_owned()))
        }
        "github_remote" => {
            let text = support::arg_str(args, "text");
            let repo = forge::parse_github_repo(text).map_err(|err| err.to_string())?;
            Ok(Value::String(repo.to_string()))
        }
        "github_repo" => {
            let text = support::arg_str(args, "text");
            if text.is_empty() || text.starts_with('-') || text.matches('/').count() != 1 {
                return Err(format!("invalid GitHub repo {}", repr(text)));
            }
            let repo = forge::parse_github_repo(&format!("https://github.com/{text}"))
                .map_err(|err| err.to_string())?;
            Ok(Value::String(repo.to_string()))
        }
        other => panic!("unknown call {other}"),
    }
}

fn parity_area(area: &str, allowed_ids: &[&str]) {
    parity_area_with(area, allowed_ids, &[]);
}

fn parity_area_with(area: &str, allowed_ids: &[&str], overrides: &[(&str, Value)]) {
    let (report, _lock) =
        support::run_area_with(area, allowed_ids, overrides, &dispatch, &|_, _| None);
    eprintln!("{}", report.summary(area));
    report.assert_clean(area);
}

#[test]
fn spec() {
    parity_area("spec", &[]);
}

#[test]
fn identifiers() {
    parity_area("identifiers", &[]);
}

#[test]
fn repo_config() {
    let toolchain = format!("/{}", ["opt", "tools", "bin"].join("/"));
    let homebrew = format!("/{}", ["opt", "homebrew", "bin"].join("/"));
    let accepted_text = r#"{"repo_id":"widgets","repo_path":"/srv/widgets","default_base_branch":"main","forge_account":"octo","toolchain_path":"TOOLCHAIN","drivers":{"builder_driver":"claude","builder_model":"claude-opus-5-5","builder_effort":"high","verifier_driver":"agy","verifier_model":"gemini-4-neon","verifier_effort":"high","allow_same_vendor_verifier":false,"read_only_dirs":[]},"budgets":{"max_fix_rounds":2,"max_builder_turns":30,"max_builder_budget_usd":5.0,"max_worker_timeout_s":600},"setup":{"deps_cache_dir":"/srv/deps","lockfiles":["package-lock.json"],"install_commands":[["npm","ci"]],"cache_dirs":[],"env":[]},"verification":{"tier1_commands":[["npm","test"]],"protected_paths":[".github/**"],"protected_existing_paths":["tests/**"],"protected_package_json_keys":["scripts"],"sandbox_allow":["localhost"],"format_commands":[]},"trusted_authors":["octo"]}"#;
    let accepted: Value = serde_json::from_str(&accepted_text.replace("TOOLCHAIN", &toolchain))
        .expect("the accepted config is JSON");
    // The thirty-first difference: `skills` is a known key now, so this old case is accepted
    // as the same config without that line.
    let accepts_skills = json!({
        "ok": {
            "repo_id": "demo-repo",
            "repo_path": "/Users/robin/Codes/demo-repo",
            "default_base_branch": "main",
            "forge_account": "octo-owner",
            "toolchain_path": homebrew,
            "drivers": {
                "builder_driver": "claude",
                "builder_model": "claude-opus-5-5",
                "builder_effort": "high",
                "verifier_driver": "agy",
                "verifier_model": "gemini-4-neon",
                "verifier_effort": "high",
                "allow_same_vendor_verifier": false,
                "read_only_dirs": []
            },
            "budgets": {
                "max_fix_rounds": 2,
                "max_builder_turns": 30,
                "max_builder_budget_usd": 5.0,
                "max_worker_timeout_s": 600
            },
            "setup": {
                "deps_cache_dir": "/Users/robin/.hstack/deps-cache/demo-repo",
                "lockfiles": [
                    "package-lock.json",
                    ".scratch/migration/candidate-stack/package-lock.json",
                    "stack/package-lock.json"
                ],
                "install_commands": [
                    ["npm", "ci", "--prefer-offline"],
                    ["npm", "ci", "--prefer-offline", "--prefix", ".scratch/migration/candidate-stack"],
                    ["npm", "ci", "--prefer-offline", "--prefix", "stack"]
                ],
                "cache_dirs": [],
                "env": []
            },
            "verification": {
                "tier1_commands": [["npm", "run", "typecheck"], ["npm", "test"]],
                "protected_paths": [
                    "package-lock.json",
                    ".scratch/migration/candidate-stack/package-lock.json",
                    "stack/package-lock.json",
                    ".gitattributes",
                    "tsconfig.json",
                    "tsconfig.build.json",
                    ".github/**",
                    "scripts/**"
                ],
                "protected_existing_paths": ["tests/**"],
                "protected_package_json_keys": ["scripts"],
                "sandbox_allow": [
                    "localhost",
                    "tmpdir_unix_sockets",
                    "private_tmp_write",
                    "bin_ps_no_sandbox"
                ],
                "format_commands": []
            },
            "trusted_authors": ["octo-owner"]
        }
    });
    let overrides = vec![
        ("edge-accepted-3", json!({ "ok": accepted })),
        ("rejects-unknown-keys-3", accepts_skills),
        // The thirty-seventh difference.
        (
            "edge-folders-5",
            json!({ "error": "$ROOT/widgets.toml: toolchain_path must not hold or lie in /Users/robin/.hstack, got '/'" }),
        ),
        (
            "edge-folders-11",
            json!({ "error": "$ROOT/widgets.toml: toolchain_path must not hold or lie in /Users/robin/.hstack, got '/Users/robin'" }),
        ),
        (
            "edge-budget-max-worker-timeout-s-6",
            json!({ "error": "$ROOT/widgets.toml: invalid TOML: u64 value was too large (at line 19, column 24)" }),
        ),
        (
            "edge-budget-max-builder-budget-usd-7",
            json!({ "error": "$ROOT/widgets.toml: invalid TOML: floating-point number overflowed (at line 18, column 26)" }),
        ),
    ];
    parity_area_with("repo_config", &[], &overrides);
}

#[test]
fn holdout_set() {
    parity_area("holdout_set", &[]);
}
