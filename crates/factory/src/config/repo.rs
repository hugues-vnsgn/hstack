//! Repository configuration reading.

use std::path::{Path, PathBuf};

use super::{
    ConfigError, absolute_path, as_choice, as_command, as_list, as_relative_path, as_slug,
    as_string, as_token, check_table, invalid, parse_toml, required, safe_profile_path, unreadable,
};
use crate::os::fs::{is_same_file, resolve};
use crate::pystr::{is_printable, is_space, repr};
use crate::types::{
    AttemptRole, BudgetsConfig, DriverName, DriversConfig, EffortLevel, EnvTemplates, HstackHome,
    Language, RepoConfig, SandboxAllow, SetupConfig, Slug, TIER1_ENV_KEYS, ToolDir, TrustedAuthors,
    TypesError, VerificationConfig, WorkerConfig,
};

pub const TOP_KEYS: &[&str] = &[
    "repo_id",
    "repo_path",
    "default_base_branch",
    "forge_account",
    "toolchain_path",
    "drivers",
    "budgets",
    "setup",
    "verification",
];
pub const OPTIONAL_TOP_KEYS: &[&str] = &["tool_dirs", "intake", "skills"];
pub const INTAKE_KEYS: &[&str] = &["trusted_authors"];
pub const DRIVERS_KEYS: &[&str] = &[
    "builder_driver",
    "builder_model",
    "builder_effort",
    "verifier_driver",
    "verifier_model",
    "verifier_effort",
];
pub const DRIVERS_OPTIONAL_KEYS: &[&str] = &["allow_same_vendor_verifier", "read_only_dirs"];
const PRIVATE_IN_HOME: &[&str] = &[
    ".hstack*",
    ".claude*",
    ".ssh",
    ".gnupg",
    ".aws",
    ".config",
    "Library",
    ".gemini",
    ".docker",
    ".kube",
    ".password-store",
    ".local/share/keyrings",
    ".cargo/credentials.toml",
    ".cargo/credentials",
];
pub const BUDGETS_KEYS: &[&str] = &[
    "max_fix_rounds",
    "max_builder_turns",
    "max_builder_budget_usd",
    "max_worker_timeout_s",
];
pub const SETUP_KEYS: &[&str] = &["deps_cache_dir", "lockfiles", "install_commands"];
pub const SETUP_OPTIONAL_KEYS: &[&str] = &["cache_dirs", "env"];
pub const VERIFICATION_KEYS: &[&str] = &[
    "tier1_commands",
    "protected_paths",
    "protected_existing_paths",
    "protected_package_json_keys",
    "sandbox_allow",
];
pub const VERIFICATION_OPTIONAL_KEYS: &[&str] = &["format_commands", "test_paths"];
/// Patterns of test files that a work item may add in its test step.
pub const DEFAULT_TEST_PATHS: &[&str] = &[
    "**/tests/**",
    "**/test/**",
    "**/__tests__/**",
    "**/spec/**",
    "**/*.test.*",
    "**/*_test.*",
    "**/*.spec.*",
    "**/test_*.*",
    "**/*Test.*",
    "**/*Tests.*",
];
const VALID_DRIVERS: &[&str] = &["claude", "agy"];
const VALID_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh"];
const ENV_UNSAFE: &[char] = &['{', '}', '/', '$', '`', '~', '\\'];

/// Reads and parses a repository configuration file.
///
/// # Errors
///
/// Returns [`ConfigError`] when the file cannot be read, is invalid TOML, or
/// fails validation.
pub fn load_repo_config(path: &Path, home: &HstackHome) -> Result<RepoConfig, ConfigError> {
    let bytes = std::fs::read(path).map_err(|err| unreadable(path, "repo config", err))?;
    let text =
        std::str::from_utf8(&bytes).map_err(|err| invalid(path, format!("invalid TOML: {err}")))?;
    let data = parse_toml(text).map_err(|err| invalid(path, format!("invalid TOML: {err}")))?;
    validate_repo_config(&data, home.root()).map_err(|problem| invalid(path, problem))
}

/// Resolves and parses the repository configuration named by `repo_id`.
///
/// # Errors
///
/// Returns [`ConfigError`] when its configuration is invalid or missing.
pub fn resolve_repo_config(repo_id: &Slug, home: &HstackHome) -> Result<RepoConfig, ConfigError> {
    let path = home.repo_config(repo_id);
    let config = load_repo_config(&path, home)?;
    if config.repo_id != *repo_id {
        return Err(ConfigError::Invalid {
            path,
            problem: format!(
                "repo_id {} does not match file name",
                repr(config.repo_id.as_str())
            ),
        });
    }
    Ok(config)
}

fn validate_repo_config(data: &toml::Table, hstack_home: &Path) -> Result<RepoConfig, String> {
    check_table(data, TOP_KEYS, OPTIONAL_TOP_KEYS, "repo config")?;
    let forge_account = as_token(required(data, "forge_account"), "forge_account")?;
    let repo_path = absolute_path(required(data, "repo_path"), "repo_path")?;
    let repo_id = as_slug(required(data, "repo_id"), "repo_id")?;
    let default_base_branch =
        as_token(required(data, "default_base_branch"), "default_base_branch")?;
    let toolchain_path = absolute_path(required(data, "toolchain_path"), "toolchain_path")?;
    let home = crate::os::user::home().map_err(|err| err.to_string())?;
    let mut places = vec![hstack_home.to_owned()];
    places.extend(private_places(&home));
    refuse_private(&resolve(&toolchain_path), "toolchain_path", &places)?;
    let tool_dirs = parse_tool_dirs(data, &repo_path, hstack_home)?;
    let drivers = parse_drivers(data, &repo_path, hstack_home)?;
    let budgets = parse_budgets(data)?;
    let setup = parse_setup(data)?;
    let verification = parse_verification(data)?;
    let trusted_authors = parse_trusted_authors(data)?;
    let skills = parse_skills(data)?;
    Ok(RepoConfig {
        repo_id,
        repo_path,
        default_base_branch,
        forge_account,
        toolchain_path,
        tool_dirs,
        drivers,
        budgets,
        setup,
        verification,
        trusted_authors,
        skills,
    })
}

fn sub_table<'a>(
    data: &'a toml::Table,
    key: &str,
    keys: &[&str],
    optional: &[&str],
) -> Result<&'a toml::Table, String> {
    let table = match data.get(key) {
        Some(toml::Value::Table(table)) => table,
        _ => return Err(format!("[{key}] must be a table")),
    };
    check_table(table, keys, optional, &format!("[{key}]"))?;
    Ok(table)
}

fn as_bool(value: &toml::Value, where_: &str) -> Result<bool, String> {
    match value {
        toml::Value::Boolean(flag) => Ok(*flag),
        _ => Err(format!("{where_} must be true or false")),
    }
}

fn parse_drivers(
    data: &toml::Table,
    repo_path: &Path,
    hstack_home: &Path,
) -> Result<DriversConfig, String> {
    let table = sub_table(data, "drivers", DRIVERS_KEYS, DRIVERS_OPTIONAL_KEYS)?;
    let builder_driver: DriverName = as_choice(
        required(table, "builder_driver"),
        VALID_DRIVERS,
        "builder_driver",
    )?;
    let builder_model = as_string(required(table, "builder_model"), "builder_model")?;
    let builder_effort: EffortLevel = as_choice(
        required(table, "builder_effort"),
        VALID_EFFORTS,
        "builder_effort",
    )?;
    let verifier_driver: DriverName = as_choice(
        required(table, "verifier_driver"),
        VALID_DRIVERS,
        "verifier_driver",
    )?;
    let verifier_model = as_string(required(table, "verifier_model"), "verifier_model")?;
    let verifier_effort: EffortLevel = as_choice(
        required(table, "verifier_effort"),
        VALID_EFFORTS,
        "verifier_effort",
    )?;
    let allow_same_vendor_verifier = match table.get("allow_same_vendor_verifier") {
        Some(value) => as_bool(value, "allow_same_vendor_verifier")?,
        None => false,
    };
    let mut read_only_dirs: Vec<PathBuf> = Vec::new();
    if let Some(value) = table.get("read_only_dirs") {
        let paths = as_list(value, "read_only_dirs", |item, at| {
            checked_dir(item, at, repo_path, hstack_home)
        })?;
        for path in paths {
            if !read_only_dirs.contains(&path) {
                read_only_dirs.push(path);
            }
        }
    }
    let wrap = |err: TypesError| format!("[drivers]: {err}");
    let builder = WorkerConfig::new(
        AttemptRole::Builder,
        builder_driver,
        &builder_model,
        builder_effort,
    )
    .map_err(wrap)?;
    let verifier = WorkerConfig::new(
        AttemptRole::Verifier,
        verifier_driver,
        &verifier_model,
        verifier_effort,
    )
    .map_err(wrap)?;
    DriversConfig::new(
        builder,
        verifier,
        allow_same_vendor_verifier,
        read_only_dirs,
    )
    .map_err(wrap)
}

fn parse_tool_dirs(
    data: &toml::Table,
    repo_path: &Path,
    hstack_home: &Path,
) -> Result<Vec<ToolDir>, String> {
    let Some(value) = data.get("tool_dirs") else {
        return Ok(Vec::new());
    };
    let home = crate::os::user::home().map_err(|err| err.to_string())?;
    let named = as_list(value, "tool_dirs", |item, at| {
        Ok(ToolDir {
            folder: checked_dir(item, at, repo_path, hstack_home)?,
            name_in_home: name_in_home(&absolute_path(item, at)?, &home),
        })
    })?;
    let mut tool_dirs: Vec<ToolDir> = Vec::with_capacity(named.len());
    for (index, dir) in named.into_iter().enumerate() {
        let path = &dir.folder;
        for earlier in tool_dirs.iter().map(|dir| &dir.folder) {
            let shown = repr(&path.to_string_lossy());
            if is_same_file(earlier, path) || earlier == path {
                return Err(format!(
                    "tool_dirs[{index}] must not repeat another folder of the list, got {shown}"
                ));
            }
            if holds(earlier, path) || holds(path, earlier) {
                return Err(format!(
                    "tool_dirs[{index}] must not lie inside or hold another folder of the list, got {shown}"
                ));
            }
        }
        tool_dirs.push(dir);
    }
    Ok(tool_dirs)
}

/// The part of a path below the home folder, whether the path has the folder's own name or its real
/// one.
pub(super) fn name_in_home(path: &Path, home: &Path) -> Option<PathBuf> {
    let below = path.strip_prefix(home);
    let below = below.or_else(|_| path.strip_prefix(resolve(home))).ok()?;
    Some(below.to_owned())
}

fn checked_dir(
    value: &toml::Value,
    where_: &str,
    repo_path: &Path,
    hstack_home: &Path,
) -> Result<PathBuf, String> {
    let home = crate::os::user::home().map_err(|err| err.to_string())?;
    checked_folder_with_home(value, where_, repo_path, hstack_home, &home)
}

pub(super) fn checked_folder_with_home(
    value: &toml::Value,
    where_: &str,
    repo_path: &Path,
    hstack_home: &Path,
    home: &Path,
) -> Result<PathBuf, String> {
    let path = resolve(&absolute_path(value, where_)?);
    if !path.is_dir() {
        return Err(format!(
            "{where_} must be an existing folder, not a glob, got {}",
            repr(&path.to_string_lossy())
        ));
    }
    if let Err(message) = safe_profile_path(&path) {
        return Err(format!("{where_}: {message}"));
    }
    if holds(&path, &resolve(home)) {
        return Err(format!(
            "{where_} must not be or hold the home folder, got {}",
            repr(&path.to_string_lossy())
        ));
    }
    let mut places = vec![hstack_home.to_owned(), repo_path.to_owned()];
    places.extend(private_places(home));
    refuse_private(&path, where_, &places)?;
    Ok(path)
}

/// Commands and workers can read all of a folder that the config names. `path` is resolved.
fn refuse_private(path: &Path, where_: &str, places: &[PathBuf]) -> Result<(), String> {
    let near = |place: &&PathBuf| holds(path, &resolve(place)) || holds(place, path);
    match places.iter().find(near) {
        Some(place) => Err(format!(
            "{where_} must not hold or lie in {}, got {}",
            place.display(),
            repr(&path.to_string_lossy())
        )),
        None => Ok(()),
    }
}

fn holds(outer: &Path, inner: &Path) -> bool {
    // By name for what does not exist yet, without case, because some disks have none.
    let name = |path| PathBuf::from(resolve(path).to_string_lossy().to_lowercase());
    if name(inner).starts_with(name(outer)) {
        return true;
    }
    // A private place may not exist yet, but an existing parent of `inner` can still be it.
    let mut current = Some(inner);
    while let Some(path) = current {
        if path.exists() && is_same_file(path, outer) {
            return true;
        }
        current = path.parent();
    }
    false
}

fn private_places(home: &Path) -> Vec<PathBuf> {
    let mut places = Vec::new();
    for pattern in PRIVATE_IN_HOME {
        if let Some(prefix) = pattern.strip_suffix('*') {
            if let Ok(entries) = std::fs::read_dir(home) {
                let mut names: Vec<String> = entries
                    .flatten()
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .filter(|name| name.starts_with(prefix))
                    .collect();
                names.sort();
                for name in names {
                    places.push(home.join(name));
                }
            }
            places.push(home.join(prefix));
        } else {
            places.push(home.join(pattern));
        }
    }
    places
}

fn parse_budgets(data: &toml::Table) -> Result<BudgetsConfig, String> {
    let table = sub_table(data, "budgets", BUDGETS_KEYS, &[])?;
    let max_fix_rounds = as_int(required(table, "max_fix_rounds"), "max_fix_rounds")?;
    let max_builder_turns = as_int(required(table, "max_builder_turns"), "max_builder_turns")?;
    let max_builder_budget_usd = as_number(
        required(table, "max_builder_budget_usd"),
        "max_builder_budget_usd",
    )?;
    let max_worker_timeout_s = as_int(
        required(table, "max_worker_timeout_s"),
        "max_worker_timeout_s",
    )?;
    BudgetsConfig::new(
        max_fix_rounds,
        max_builder_turns,
        max_builder_budget_usd,
        max_worker_timeout_s,
    )
    .map_err(|err| format!("[budgets]: {err}"))
}

fn as_int(value: &toml::Value, where_: &str) -> Result<i64, String> {
    match value {
        toml::Value::Integer(number) => Ok(*number),
        _ => Err(format!("{where_} must be an integer")),
    }
}

fn as_number(value: &toml::Value, where_: &str) -> Result<f64, String> {
    let number = match value {
        toml::Value::Integer(number) => *number as f64,
        toml::Value::Float(number) => *number,
        _ => return Err(format!("{where_} must be a number")),
    };
    if !number.is_finite() {
        return Err(format!("{where_} must be finite"));
    }
    Ok(number)
}

fn parse_setup(data: &toml::Table) -> Result<SetupConfig, String> {
    let table = sub_table(data, "setup", SETUP_KEYS, SETUP_OPTIONAL_KEYS)?;
    let install_commands = as_list(
        required(table, "install_commands"),
        "install_commands",
        as_command,
    )?;
    let cache_dirs = match table.get("cache_dirs") {
        Some(value) => as_list(value, "cache_dirs", cache_dir)?,
        None => Vec::new(),
    };
    if cache_dirs
        .iter()
        .enumerate()
        .any(|(index, name)| cache_dirs[..index].contains(name))
    {
        return Err("cache_dirs must not repeat a directory".to_string());
    }
    if !cache_dirs.is_empty() && install_commands.is_empty() {
        return Err("cache_dirs requires install_commands to fill them".to_string());
    }
    let deps_cache_dir = absolute_path(required(table, "deps_cache_dir"), "deps_cache_dir")?;
    let lockfiles = as_list(required(table, "lockfiles"), "lockfiles", as_relative_path)?;
    let env = match table.get("env") {
        Some(value) => parse_env(value)?,
        None => Vec::new(),
    };
    Ok(SetupConfig {
        deps_cache_dir,
        lockfiles,
        install_commands,
        cache_dirs,
        env: EnvTemplates(env),
    })
}

fn cache_dir(value: &toml::Value, where_: &str) -> Result<String, String> {
    let text = as_relative_path(value, where_)?;
    if text.contains('/') || text == "." {
        return Err(format!(
            "{where_} must be one directory name under HOME, got {}",
            repr(&text)
        ));
    }
    Ok(text)
}

fn parse_env(value: &toml::Value) -> Result<Vec<(String, String)>, String> {
    let toml::Value::Table(table) = value else {
        return Err("[setup] env must be a table".to_string());
    };
    for name in table.keys() {
        if !is_env_name(name) || TIER1_ENV_KEYS.contains(&name.as_str()) {
            return Err(format!(
                "[setup] env: {} is not a settable variable name",
                repr(name)
            ));
        }
    }
    let mut env = Vec::new();
    for (name, item) in table.iter() {
        let text = env_value(item, &format!("[setup] env.{name}"))?;
        env.push((name.clone(), text));
    }
    Ok(env)
}

fn is_env_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let first = bytes[0];
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
}

fn env_value(value: &toml::Value, where_: &str) -> Result<String, String> {
    let text = as_string(value, where_)?;
    let (paths, rest) = env_path_parts(&text);
    if paths
        .iter()
        .any(|matched| matched.split('/').any(|part| part == ".."))
        || rest.contains("..")
        || rest
            .chars()
            .any(|ch| ENV_UNSAFE.contains(&ch) || !is_printable(ch))
    {
        return Err(format!(
            "{where_} may name paths only as {{home}} or {{tmp}} plus relative segments, got {}",
            repr(&text)
        ));
    }
    Ok(text)
}

fn env_path_parts(text: &str) -> (Vec<String>, String) {
    let mut matches = Vec::new();
    let mut rest = String::new();
    let mut position = 0;
    let mut copy_start = 0;
    while position < text.len() {
        let lookbehind_ok = match text[..position].chars().next_back() {
            None => true,
            Some(ch) => is_space(ch) || matches!(ch, ':' | ',' | ';' | '='),
        };
        let mut matched_end = None;
        if lookbehind_ok {
            let tail = &text[position..];
            let after = tail
                .strip_prefix("{home}")
                .or_else(|| tail.strip_prefix("{tmp}"));
            if let Some(after) = after {
                let mut index = text.len() - after.len();
                loop {
                    if text[index..].starts_with('/') {
                        let mut next = index + 1;
                        let mut consumed = false;
                        while let Some(ch) = text[next..].chars().next() {
                            if is_env_segment_char(ch) {
                                next += ch.len_utf8();
                                consumed = true;
                            } else {
                                break;
                            }
                        }
                        if consumed {
                            index = next;
                            continue;
                        }
                    }
                    break;
                }
                let lookahead_ok = match text[index..].chars().next() {
                    None => true,
                    Some(ch) => !is_env_path_char(ch) && ch != '/',
                };
                if lookahead_ok {
                    matched_end = Some(index);
                }
            }
        }
        if let Some(end) = matched_end {
            matches.push(text[position..end].to_string());
            rest.push_str(&text[copy_start..position]);
            copy_start = end;
            position = end;
        } else if let Some(ch) = text[position..].chars().next() {
            position += ch.len_utf8();
        } else {
            break;
        }
    }
    rest.push_str(&text[copy_start..]);
    (matches, rest)
}

fn is_env_segment_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '+' | '-')
}

fn is_env_path_char(ch: char) -> bool {
    is_env_segment_char(ch) || ch == '/'
}

fn parse_verification(data: &toml::Table) -> Result<VerificationConfig, String> {
    let table = sub_table(
        data,
        "verification",
        VERIFICATION_KEYS,
        VERIFICATION_OPTIONAL_KEYS,
    )?;
    let tier1_commands = as_list(
        required(table, "tier1_commands"),
        "tier1_commands",
        as_command,
    )?;
    if tier1_commands.is_empty() {
        return Err("tier1_commands must list at least one command".to_string());
    }
    let protected_paths = as_list(
        required(table, "protected_paths"),
        "protected_paths",
        as_relative_path,
    )?;
    let test_paths = match table.get("test_paths") {
        Some(value) => {
            let paths = as_list(value, "test_paths", as_relative_path)?;
            if paths.is_empty() {
                return Err("test_paths must list at least one pattern".to_string());
            }
            paths
        }
        None => DEFAULT_TEST_PATHS
            .iter()
            .map(|pattern| (*pattern).to_owned())
            .collect(),
    };
    let protected_existing_paths = as_list(
        required(table, "protected_existing_paths"),
        "protected_existing_paths",
        as_relative_path,
    )?;
    let protected_package_json_keys = as_list(
        required(table, "protected_package_json_keys"),
        "protected_package_json_keys",
        as_string,
    )?;
    let sandbox_allow = as_list(
        required(table, "sandbox_allow"),
        "sandbox_allow",
        as_sandbox_allow,
    )?;
    let format_commands = match table.get("format_commands") {
        Some(value) => as_list(value, "format_commands", as_command)?,
        None => Vec::new(),
    };
    Ok(VerificationConfig {
        tier1_commands,
        protected_paths,
        test_paths,
        protected_existing_paths,
        protected_package_json_keys,
        sandbox_allow,
        format_commands,
    })
}

fn as_sandbox_allow(value: &toml::Value, where_: &str) -> Result<SandboxAllow, String> {
    let allowed: Vec<&str> = SandboxAllow::ALL.iter().map(|item| item.as_str()).collect();
    as_choice(value, &allowed, where_)
}

fn parse_skills(data: &toml::Table) -> Result<Option<Vec<Language>>, String> {
    let Some(value) = data.get("skills") else {
        return Ok(None);
    };
    let allowed: Vec<&str> = Language::ALL
        .iter()
        .map(|language| language.as_str())
        .collect();
    let skills = as_list(value, "skills", |item, where_| {
        as_choice(item, &allowed, where_)
    })?;
    for (index, skill) in skills.iter().enumerate() {
        if skills[..index].contains(skill) {
            return Err("skills must not repeat a language".to_string());
        }
    }
    Ok(Some(skills))
}

fn parse_trusted_authors(data: &toml::Table) -> Result<TrustedAuthors, String> {
    if !data.contains_key("intake") {
        return Ok(TrustedAuthors::ForgeAccount);
    }
    let table = sub_table(data, "intake", INTAKE_KEYS, &[])?;
    let logins = as_list(
        required(table, "trusted_authors"),
        "trusted_authors",
        super::as_github_login,
    )?;
    Ok(TrustedAuthors::Listed(logins))
}
