//! Repository configuration reading.

use std::path::{Path, PathBuf};

use num_bigint::BigInt;

use super::ConfigError;
use super::toml::{Table, Value, parse_toml};
use super::values::{
    ConfigInt, as_absolute_path, as_bool, as_choice, as_command, as_github_login, as_int, as_list,
    as_number, as_relative_path, as_slug, as_string, as_token, check_table, expand_user, holds,
    home_dir, is_python_printable, is_python_space, is_slug, lexical_join, py_repr, required,
    resolve_path, safe_profile_path, strip_python,
};

const TOP_KEYS: &[&str] = &[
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
const OPTIONAL_TOP_KEYS: &[&str] = &["intake"];
const INTAKE_KEYS: &[&str] = &["trusted_authors"];
const DRIVERS_KEYS: &[&str] = &[
    "builder_driver",
    "builder_model",
    "builder_effort",
    "verifier_driver",
    "verifier_model",
    "verifier_effort",
];
const DRIVERS_OPTIONAL_KEYS: &[&str] = &["allow_same_vendor_verifier", "read_only_dirs"];
const PRIVATE_IN_HOME: &[&str] = &[
    ".hstack*", ".claude*", ".ssh", ".gnupg", ".aws", ".config", "Library",
];
const BUDGETS_KEYS: &[&str] = &[
    "max_fix_rounds",
    "max_builder_turns",
    "max_builder_budget_usd",
    "max_worker_timeout_s",
];
const SETUP_KEYS: &[&str] = &["deps_cache_dir", "lockfiles", "install_commands"];
const SETUP_OPTIONAL_KEYS: &[&str] = &["cache_dirs", "env"];
const VERIFICATION_KEYS: &[&str] = &[
    "tier1_commands",
    "protected_paths",
    "protected_existing_paths",
    "protected_package_json_keys",
    "sandbox_allow",
];
const VERIFICATION_OPTIONAL_KEYS: &[&str] = &["format_commands"];
const TIER1_ENV_KEYS: &[&str] = &[
    "PATH", "HOME", "TMPDIR", "LANG", "LC_ALL", "TERM", "CI", "NO_COLOR",
];
const VALID_DRIVERS: &[&str] = &["claude", "agy"];
const VALID_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh"];
const VALID_SANDBOX_ALLOW: &[&str] = &[
    "localhost",
    "tmpdir_unix_sockets",
    "private_tmp_write",
    "bin_ps_no_sandbox",
    "sqlite_jdbc_native_lib",
    "sysv_ipc",
];
const ENV_UNSAFE: &[char] = &['{', '}', '/', '$', '`', '~', '\\'];

/// Driver and model settings for a repository.
#[derive(Debug, Clone, PartialEq)]
pub struct DriversConfig {
    pub builder_driver: String,
    pub builder_model: String,
    pub builder_effort: String,
    pub verifier_driver: String,
    pub verifier_model: String,
    pub verifier_effort: String,
    pub allow_same_vendor_verifier: bool,
    pub read_only_dirs: Vec<PathBuf>,
}

impl DriversConfig {
    pub fn builder_vendor(&self) -> &'static str {
        vendor_name(&self.builder_model)
    }

    pub fn verifier_vendor(&self) -> &'static str {
        vendor_name(&self.verifier_model)
    }

    pub fn review(&self) -> &'static str {
        if self.builder_vendor() == self.verifier_vendor() {
            "same-vendor"
        } else {
            "cross-vendor"
        }
    }

    pub fn read_only_dirs_for(&self, driver: &str) -> &[PathBuf] {
        if driver == "claude" {
            &self.read_only_dirs
        } else {
            &[]
        }
    }
}

/// Budget settings for a repository.
#[derive(Debug, Clone, PartialEq)]
pub struct BudgetsConfig {
    pub max_fix_rounds: ConfigInt,
    pub max_builder_turns: ConfigInt,
    pub max_builder_budget_usd: f64,
    pub max_worker_timeout_s: ConfigInt,
}

/// Setup settings for a repository.
#[derive(Debug, Clone, PartialEq)]
pub struct SetupConfig {
    pub deps_cache_dir: PathBuf,
    pub lockfiles: Vec<String>,
    pub install_commands: Vec<Vec<String>>,
    pub cache_dirs: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Verification settings for a repository.
#[derive(Debug, Clone, PartialEq)]
pub struct VerificationConfig {
    pub tier1_commands: Vec<Vec<String>>,
    pub protected_paths: Vec<String>,
    pub protected_existing_paths: Vec<String>,
    pub protected_package_json_keys: Vec<String>,
    pub sandbox_allow: Vec<String>,
    pub format_commands: Vec<Vec<String>>,
}

/// The parsed repository configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct RepoConfig {
    pub repo_id: String,
    pub repo_path: PathBuf,
    pub default_base_branch: String,
    pub forge_account: String,
    pub toolchain_path: PathBuf,
    pub drivers: DriversConfig,
    pub budgets: BudgetsConfig,
    pub setup: SetupConfig,
    pub verification: VerificationConfig,
    pub trusted_authors: Vec<String>,
}

/// Returns the configured hStack home folder.
///
/// # Errors
///
/// Returns [`ConfigError`] when a user-relative home path cannot be expanded.
pub fn default_hstack_home() -> Result<PathBuf, ConfigError> {
    let configured = std::env::var_os("HSTACK_HOME")
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    let trimmed = strip_python(&configured);
    if trimmed.is_empty() {
        Ok(home_dir().join(".hstack"))
    } else {
        expand_user(trimmed)
    }
}

/// Reads and parses a repository configuration file.
///
/// # Errors
///
/// Returns [`ConfigError`] when the file cannot be read, is invalid TOML, or
/// fails validation.
pub fn load_repo_config(
    path: &Path,
    hstack_home: Option<&Path>,
) -> Result<RepoConfig, ConfigError> {
    let bytes = std::fs::read(path).map_err(|err| {
        ConfigError::new(format!(
            "{}: cannot read repo config: {err}",
            path.display()
        ))
    })?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|err| ConfigError::new(format!("{}: invalid TOML: {err}", path.display())))?;
    let raw = parse_toml(text)
        .map_err(|err| ConfigError::new(format!("{}: invalid TOML: {err}", path.display())))?;
    validate_repo_config(&raw, hstack_home)
        .map_err(|err| ConfigError::new(format!("{}: {err}", path.display())))
}

fn validate_repo_config(
    raw: &Table,
    hstack_home: Option<&Path>,
) -> Result<RepoConfig, ConfigError> {
    check_table(raw, TOP_KEYS, "repo config", OPTIONAL_TOP_KEYS)?;
    let forge_account = as_token(required(raw, "forge_account"), "forge_account")?;
    let repo_path = as_absolute_path(required(raw, "repo_path"), "repo_path")?;
    let repo_id = as_slug(required(raw, "repo_id"), "repo_id")?;
    let default_base_branch =
        as_token(required(raw, "default_base_branch"), "default_base_branch")?;
    let toolchain_path = as_absolute_path(required(raw, "toolchain_path"), "toolchain_path")?;
    let home = match hstack_home {
        Some(home) => home.to_path_buf(),
        None => default_hstack_home()?,
    };
    let drivers = parse_drivers(raw, &repo_path, &home)?;
    let budgets = parse_budgets(raw)?;
    let setup = parse_setup(raw)?;
    let verification = parse_verification(raw)?;
    let trusted_authors = parse_trusted_authors(raw, &forge_account)?;
    Ok(RepoConfig {
        repo_id,
        repo_path,
        default_base_branch,
        forge_account,
        toolchain_path,
        drivers,
        budgets,
        setup,
        verification,
        trusted_authors,
    })
}

/// Resolves and parses the repository configuration named by `repo_id`.
///
/// # Errors
///
/// Returns [`ConfigError`] when `repo_id` is not a slug or its configuration is
/// invalid or missing.
pub fn resolve_repo_config(
    repo_id: &str,
    hstack_home: Option<&Path>,
) -> Result<RepoConfig, ConfigError> {
    if !is_slug(repo_id) {
        return Err(ConfigError::new(format!(
            "repo id must be a lowercase slug, got {}",
            py_repr(repo_id)
        )));
    }
    let home = match hstack_home {
        Some(home) => home.to_path_buf(),
        None => default_hstack_home()?,
    };
    let file_name = format!("{repo_id}.toml");
    let path = lexical_join(&home, &["repos", &file_name]);
    let config = load_repo_config(&path, Some(&home))?;
    if config.repo_id != repo_id {
        return Err(ConfigError::new(format!(
            "{}: repo_id {} does not match file name",
            path.display(),
            py_repr(&config.repo_id)
        )));
    }
    Ok(config)
}

fn sub_table<'a>(
    data: &'a Table,
    key: &str,
    keys: &[&str],
    optional: &[&str],
) -> Result<&'a Table, ConfigError> {
    let table = match data.get(key) {
        Some(Value::Table(table)) => table,
        _ => return Err(ConfigError::new(format!("[{key}] must be a table"))),
    };
    check_table(table, keys, &format!("[{key}]"), optional)?;
    Ok(table)
}

fn parse_drivers(
    data: &Table,
    repo_path: &Path,
    hstack_home: &Path,
) -> Result<DriversConfig, ConfigError> {
    let table = sub_table(data, "drivers", DRIVERS_KEYS, DRIVERS_OPTIONAL_KEYS)?;
    let builder_driver = as_choice(
        required(table, "builder_driver"),
        VALID_DRIVERS,
        "builder_driver",
    )?;
    let builder_model = as_string(required(table, "builder_model"), "builder_model")?;
    let builder_effort = as_choice(
        required(table, "builder_effort"),
        VALID_EFFORTS,
        "builder_effort",
    )?;
    let verifier_driver = as_choice(
        required(table, "verifier_driver"),
        VALID_DRIVERS,
        "verifier_driver",
    )?;
    let verifier_model = as_string(required(table, "verifier_model"), "verifier_model")?;
    let verifier_effort = as_choice(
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
            read_only_dir(item, at, repo_path, hstack_home)
        })?;
        for path in paths {
            if !read_only_dirs.contains(&path) {
                read_only_dirs.push(path);
            }
        }
    }
    validate_drivers(
        &builder_driver,
        &builder_model,
        &verifier_driver,
        &verifier_model,
        allow_same_vendor_verifier,
        &read_only_dirs,
    )?;
    Ok(DriversConfig {
        builder_driver,
        builder_model,
        builder_effort,
        verifier_driver,
        verifier_model,
        verifier_effort,
        allow_same_vendor_verifier,
        read_only_dirs,
    })
}

fn validate_drivers(
    builder_driver: &str,
    builder_model: &str,
    verifier_driver: &str,
    verifier_model: &str,
    allow_same_vendor_verifier: bool,
    read_only_dirs: &[PathBuf],
) -> Result<(), ConfigError> {
    let wrap = |message: String| ConfigError::new(format!("[drivers]: {message}"));
    let builder_vendor = vendor_model(builder_model).map_err(&wrap)?;
    if !driver_supports_vendor(builder_driver, builder_vendor) {
        return Err(wrap(format!(
            "builder driver {} cannot run model {}",
            py_repr(builder_driver),
            py_repr(builder_model)
        )));
    }
    let verifier_vendor = vendor_model(verifier_model).map_err(&wrap)?;
    if !driver_supports_vendor(verifier_driver, verifier_vendor) {
        return Err(wrap(format!(
            "verifier driver {} cannot run model {}",
            py_repr(verifier_driver),
            py_repr(verifier_model)
        )));
    }
    if builder_vendor == verifier_vendor && !allow_same_vendor_verifier {
        return Err(wrap(format!(
            "builder and verifier share vendor {}; verification must be cross-vendor unless allow_same_vendor_verifier = true, which makes a verifier PASS advice only",
            py_repr(builder_vendor)
        )));
    }
    if !read_only_dirs.is_empty() && builder_driver != "claude" && verifier_driver != "claude" {
        return Err(wrap(
            "read_only_dirs needs a claude builder or verifier, not only agy".to_string(),
        ));
    }
    Ok(())
}

fn vendor_model(model: &str) -> Result<&'static str, String> {
    if model.chars().any(is_python_space) {
        return Err(format!(
            "model {} must not contain whitespace",
            py_repr(model)
        ));
    }
    if model.starts_with("claude-") && model.len() > "claude-".len() {
        return Ok("anthropic");
    }
    if model.starts_with("gemini-") && model.len() > "gemini-".len() {
        return Ok("google");
    }
    Err(format!(
        "unknown model vendor for {}: expected claude-* or gemini-*",
        py_repr(model)
    ))
}

fn vendor_name(model: &str) -> &'static str {
    if model.starts_with("claude-") && model.len() > "claude-".len() {
        "anthropic"
    } else if model.starts_with("gemini-") && model.len() > "gemini-".len() {
        "google"
    } else {
        "unknown"
    }
}

fn driver_supports_vendor(driver: &str, vendor: &str) -> bool {
    matches!(
        (driver, vendor),
        ("claude", "anthropic") | ("agy", "anthropic") | ("agy", "google")
    )
}

fn read_only_dir(
    value: &Value,
    where_: &str,
    repo_path: &Path,
    hstack_home: &Path,
) -> Result<PathBuf, ConfigError> {
    let path = resolve_path(&as_absolute_path(value, where_)?);
    if !path.is_dir() {
        return Err(ConfigError::new(format!(
            "{where_} must be an existing folder, not a glob, got {}",
            py_repr(&path.to_string_lossy())
        )));
    }
    if let Err(message) = safe_profile_path(&path) {
        return Err(ConfigError::new(format!("{where_}: {message}")));
    }
    let home = home_dir();
    if holds(&path, &resolve_path(&home)) {
        return Err(ConfigError::new(format!(
            "{where_} must not be or hold the home folder, got {}",
            py_repr(&path.to_string_lossy())
        )));
    }
    let mut places: Vec<PathBuf> = vec![hstack_home.to_path_buf(), repo_path.to_path_buf()];
    places.extend(private_places(&home));
    for place in places {
        if holds(&path, &resolve_path(&place)) || holds(&place, &path) {
            return Err(ConfigError::new(format!(
                "{where_} must not hold or lie in {}, got {}",
                place.display(),
                py_repr(&path.to_string_lossy())
            )));
        }
    }
    Ok(path)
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
        } else {
            let candidate = home.join(pattern);
            if candidate.exists() {
                places.push(candidate);
            }
        }
    }
    places
}

fn parse_budgets(data: &Table) -> Result<BudgetsConfig, ConfigError> {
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
    let zero = BigInt::from(0);
    if max_fix_rounds < zero {
        return Err(ConfigError::new("[budgets]: max_fix_rounds must be >= 0"));
    }
    if max_builder_turns <= zero {
        return Err(ConfigError::new("[budgets]: max_builder_turns must be > 0"));
    }
    if max_builder_budget_usd <= 0.0 {
        return Err(ConfigError::new(
            "[budgets]: max_builder_budget_usd must be a finite number > 0",
        ));
    }
    if max_worker_timeout_s <= zero {
        return Err(ConfigError::new(
            "[budgets]: max_worker_timeout_s must be > 0",
        ));
    }
    Ok(BudgetsConfig {
        max_fix_rounds: ConfigInt::from_bigint(max_fix_rounds),
        max_builder_turns: ConfigInt::from_bigint(max_builder_turns),
        max_builder_budget_usd,
        max_worker_timeout_s: ConfigInt::from_bigint(max_worker_timeout_s),
    })
}

fn parse_setup(data: &Table) -> Result<SetupConfig, ConfigError> {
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
    for (index, name) in cache_dirs.iter().enumerate() {
        if cache_dirs[..index].contains(name) {
            return Err(ConfigError::new("cache_dirs must not repeat a directory"));
        }
    }
    if !cache_dirs.is_empty() && install_commands.is_empty() {
        return Err(ConfigError::new(
            "cache_dirs requires install_commands to fill them",
        ));
    }
    let deps_cache_dir = as_absolute_path(required(table, "deps_cache_dir"), "deps_cache_dir")?;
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
        env,
    })
}

fn cache_dir(value: &Value, where_: &str) -> Result<String, ConfigError> {
    let text = as_relative_path(value, where_)?;
    if text.contains('/') || text == "." {
        return Err(ConfigError::new(format!(
            "{where_} must be one directory name under HOME, got {}",
            py_repr(&text)
        )));
    }
    Ok(text)
}

fn parse_env(value: &Value) -> Result<Vec<(String, String)>, ConfigError> {
    let Value::Table(table) = value else {
        return Err(ConfigError::new("[setup] env must be a table"));
    };
    for (name, _) in table.iter() {
        if !is_env_name(name) || TIER1_ENV_KEYS.contains(&name) {
            return Err(ConfigError::new(format!(
                "[setup] env: {} is not a settable variable name",
                py_repr(name)
            )));
        }
    }
    let mut env = Vec::new();
    for (name, item) in table.iter() {
        let text = env_value(item, &format!("[setup] env.{name}"))?;
        env.push((name.to_string(), text));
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

fn env_value(value: &Value, where_: &str) -> Result<String, ConfigError> {
    let text = as_string(value, where_)?;
    let (paths, rest) = env_path_parts(&text);
    if paths
        .iter()
        .any(|matched| matched.split('/').any(|part| part.contains("..")))
        || rest.contains("..")
        || rest
            .chars()
            .any(|ch| ENV_UNSAFE.contains(&ch) || !is_python_printable(ch))
    {
        return Err(ConfigError::new(format!(
            "{where_} may name paths only as {{home}} or {{tmp}} plus relative segments, got {}",
            py_repr(&text)
        )));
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
            Some(ch) => is_python_space(ch) || matches!(ch, ':' | ',' | ';' | '='),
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

fn parse_verification(data: &Table) -> Result<VerificationConfig, ConfigError> {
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
        return Err(ConfigError::new(
            "tier1_commands must list at least one command",
        ));
    }
    let protected_paths = as_list(
        required(table, "protected_paths"),
        "protected_paths",
        as_relative_path,
    )?;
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
        |item, at| as_choice(item, VALID_SANDBOX_ALLOW, at),
    )?;
    let format_commands = match table.get("format_commands") {
        Some(value) => as_list(value, "format_commands", as_command)?,
        None => Vec::new(),
    };
    Ok(VerificationConfig {
        tier1_commands,
        protected_paths,
        protected_existing_paths,
        protected_package_json_keys,
        sandbox_allow,
        format_commands,
    })
}

fn parse_trusted_authors(data: &Table, forge_account: &str) -> Result<Vec<String>, ConfigError> {
    if !data.contains_key("intake") {
        return Ok(vec![forge_account.to_string()]);
    }
    let table = sub_table(data, "intake", INTAKE_KEYS, &[])?;
    as_list(
        required(table, "trusted_authors"),
        "trusted_authors",
        as_github_login,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_support::{
        EnvGuard, RFC_REPO_TOML, drop_line, lock_env, make_dir, replace_line, symlink, temp_root,
        toml_string, toml_strings, without_table, write_file,
    };

    const CRATE: &str = ".cargo/registry/src/index.crates.io-1949cf8c6b5b557f/axum-0.8.1";

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    fn commands(groups: &[&[&str]]) -> Vec<Vec<String>> {
        groups
            .iter()
            .map(|group| group.iter().map(|item| (*item).to_string()).collect())
            .collect()
    }

    fn write_repo(root: &Path, text: &str) -> PathBuf {
        write_file(root, "jev-ios-bridge.toml", text)
    }

    fn load_ok(path: &Path, home: Option<&Path>) -> RepoConfig {
        match load_repo_config(path, home) {
            Ok(config) => config,
            Err(err) => panic!("{err}"),
        }
    }

    fn load_err(path: &Path, home: Option<&Path>) -> String {
        match load_repo_config(path, home) {
            Ok(_) => panic!("expected an error"),
            Err(err) => err.to_string(),
        }
    }

    fn with_setup(extra: &str) -> String {
        let text =
            RFC_REPO_TOML.replace("\n[verification]\n", &format!("{extra}\n[verification]\n"));
        assert_ne!(text, RFC_REPO_TOML);
        text
    }

    fn setup_owner(root: &Path) -> (PathBuf, PathBuf) {
        let home = root.join("Users").join("owner");
        std::fs::create_dir_all(&home).expect("owner home");
        let hstack_home = root.join("data").join("hstack");
        for folder in [
            CRATE,
            ".hstack/holdouts",
            ".claude/projects",
            ".claude-work",
            ".ssh",
            ".gnupg",
            ".aws",
            ".config/gh",
            "Library/Keychains",
            "Codes/app/src",
            "../../data/hstack/holdouts",
        ] {
            make_dir(&home, folder);
        }
        (home, hstack_home)
    }

    fn load_with_folders(
        root: &Path,
        owner: &Path,
        folders: &[String],
    ) -> Result<Vec<PathBuf>, ConfigError> {
        let mut text = replace_line(
            RFC_REPO_TOML,
            "repo_path",
            &format!(
                "repo_path = {}",
                toml_string(&format!("{}/Codes/app", owner.display()))
            ),
        );
        let effort = format!(
            "verifier_effort = \"high\"\nread_only_dirs = {}",
            toml_strings(folders)
        );
        text = replace_line(&text, "verifier_effort", &effort);
        let path = write_repo(root, &text);
        Ok(load_repo_config(&path, None)?.drivers.read_only_dirs)
    }

    fn expand_test_folder(folder: &str, home: &Path) -> PathBuf {
        if folder == "~" {
            return home.to_path_buf();
        }
        if let Some(rest) = folder.strip_prefix("~/") {
            return home.join(rest);
        }
        PathBuf::from(folder)
    }

    #[test]
    fn loads_the_rfc_repo_config() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let config = load_ok(&write_repo(&root, RFC_REPO_TOML), None);
        assert_eq!(config.repo_id, "jev-ios-bridge");
        assert_eq!(
            config.repo_path,
            PathBuf::from("/Users/hugues_mini/Codes/AgentTools/jev-ios-bridge")
        );
        assert_eq!(config.default_base_branch, "main");
        assert_eq!(config.forge_account, "hugues-vnsgn");
        assert_eq!(config.toolchain_path, PathBuf::from("/opt/homebrew/bin"));
        assert_eq!(config.drivers.builder_driver, "claude");
        assert_eq!(config.drivers.builder_model, "claude-opus-5-5");
        assert_eq!(config.drivers.builder_effort, "high");
        assert_eq!(config.drivers.verifier_driver, "agy");
        assert_eq!(config.drivers.verifier_model, "gemini-4-neon");
        assert_eq!(config.drivers.verifier_effort, "high");
        assert_eq!(config.drivers.builder_vendor(), "anthropic");
        assert_eq!(config.drivers.verifier_vendor(), "google");
        assert_eq!(config.budgets.max_fix_rounds, 2);
        assert_eq!(config.budgets.max_builder_turns, 30);
        assert_eq!(config.budgets.max_builder_budget_usd, 5.0);
        assert_eq!(config.budgets.max_worker_timeout_s, 600);
        assert_eq!(
            config.setup.deps_cache_dir,
            PathBuf::from("/Users/hugues_mini/.hstack/deps-cache/jev-ios-bridge")
        );
        assert_eq!(
            config.setup.lockfiles,
            strings(&[
                "package-lock.json",
                ".scratch/appium-mcp-migration/candidate-stack/package-lock.json",
                "stack/package-lock.json",
            ])
        );
        assert_eq!(
            config.setup.install_commands,
            commands(&[
                &["npm", "ci", "--prefer-offline"],
                &[
                    "npm",
                    "ci",
                    "--prefer-offline",
                    "--prefix",
                    ".scratch/appium-mcp-migration/candidate-stack",
                ],
                &["npm", "ci", "--prefer-offline", "--prefix", "stack"],
            ])
        );
        assert_eq!(
            config.verification.tier1_commands,
            commands(&[&["npm", "run", "typecheck"], &["npm", "test"]])
        );
        assert_eq!(
            config.verification.protected_paths[6..],
            [".github/**".to_string(), "scripts/**".to_string()]
        );
        assert_eq!(config.verification.protected_paths.len(), 8);
        assert_eq!(
            config.verification.protected_existing_paths,
            strings(&["tests/**"])
        );
        assert_eq!(
            config.verification.protected_package_json_keys,
            strings(&["scripts"])
        );
        assert_eq!(
            config.verification.sandbox_allow,
            strings(&[
                "localhost",
                "tmpdir_unix_sockets",
                "private_tmp_write",
                "bin_ps_no_sandbox",
            ])
        );
        assert_eq!(config.trusted_authors, strings(&["hugues-vnsgn"]));
        assert_eq!(config.setup.cache_dirs, Vec::<String>::new());
        assert_eq!(config.setup.env, Vec::<(String, String)>::new());
    }

    const GRADLE_SETUP: &str = r#"cache_dirs = [".gradle", ".m2"]

[setup.env]
GRADLE_USER_HOME = "{home}/.gradle"
JAVA_TOOL_OPTIONS = "-Duser.home={home} -Djava.io.tmpdir={tmp} -XX:-UsePerfData"
LIB_PATH = "{tmp}/lib:{home}/.m2/lib"
"#;

    #[test]
    fn loads_setup_cache_dirs_and_env_templates() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let config = load_ok(&write_repo(&root, &with_setup(GRADLE_SETUP)), None);
        assert_eq!(config.setup.cache_dirs, strings(&[".gradle", ".m2"]));
        assert_eq!(
            config.setup.env,
            vec![
                ("GRADLE_USER_HOME".to_string(), "{home}/.gradle".to_string()),
                (
                    "JAVA_TOOL_OPTIONS".to_string(),
                    "-Duser.home={home} -Djava.io.tmpdir={tmp} -XX:-UsePerfData".to_string()
                ),
                (
                    "LIB_PATH".to_string(),
                    "{tmp}/lib:{home}/.m2/lib".to_string()
                ),
            ]
        );
    }

    #[test]
    fn env_paths_may_follow_any_delimiter() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let value = "{home},{tmp};{home}/a {tmp}/b:{home}=x";
        let text = with_setup(&format!("\n[setup.env]\nX = \"{value}\"\n"));
        let config = load_ok(&write_repo(&root, &text), None);
        assert_eq!(config.setup.env, vec![("X".to_string(), value.to_string())]);
    }

    #[test]
    fn rejects_unsafe_env_templates() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let lines: &[&str] = &[
            "PATH = \"{tmp}/bin\"",
            "HOME = \"{home}\"",
            "TMPDIR = \"{tmp}\"",
            "CI = \"0\"",
            "\"BAD-NAME\" = \"x\"",
            "\"1X\" = \"x\"",
            "X = \"/Users/someone/.gradle\"",
            "X = \"-Duser.home=/Users/someone\"",
            "X = \"{tmp}:/etc\"",
            "X = \"{home}/../..\"",
            "X = \"{home}/a/../../b\"",
            "X = \"{home}x\"",
            "X = \"x{home}\"",
            "X = \"{home}{tmp}\"",
            "X = \"-Da{tmp}/b\"",
            "X = \"{tmp}/\"",
            "X = \"{homes}/x\"",
            "X = \"{HOME}\"",
            "X = \"{cache}/x\"",
            "X = \"{home\"",
            "X = \"~/.gradle\"",
            "X = \"$HOME/.gradle\"",
            "X = \"`id`\"",
            "X = \"-Dx=..\"",
            "X = \"a\\nb\"",
            "X = \"a\\\\b\"",
            "X = \"\"",
            "X = 1",
        ];
        for line in lines {
            let text = with_setup(&format!("\n[setup.env]\n{line}\n"));
            let message = load_err(&write_repo(&root, &text), None);
            assert!(message.contains("env"), "{line}: {message:?}");
        }
    }

    #[test]
    fn rejects_bad_cache_dirs_and_env_shapes() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        for line in [
            "cache_dirs = [\"../.gradle\"]",
            "cache_dirs = [\"/abs\"]",
            "cache_dirs = [\".gradle/caches\"]",
            "cache_dirs = [\".\"]",
            "cache_dirs = [\".gradle\", \".gradle\"]",
            "cache_dirs = \".gradle\"",
            "env = \"GRADLE_USER_HOME={home}\"",
        ] {
            let text = with_setup(line);
            let _ = load_err(&write_repo(&root, &text), None);
        }
    }

    #[test]
    fn format_commands_are_optional() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let base = load_ok(&write_repo(&root, RFC_REPO_TOML), None);
        assert_eq!(base.verification.format_commands, Vec::<Vec<String>>::new());
        let text = format!("{RFC_REPO_TOML}format_commands = [[\"cargo\", \"fmt\", \"--all\"]]\n");
        let config = load_ok(&write_repo(&root, &text), None);
        assert_eq!(
            config.verification.format_commands,
            commands(&[&["cargo", "fmt", "--all"]])
        );
    }

    #[test]
    fn rejects_bad_format_commands() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        for value in [
            "\"cargo fmt\"",
            "[\"cargo fmt\"]",
            "[[]]",
            "[[\"cargo\", 1]]",
        ] {
            let text = format!("{RFC_REPO_TOML}format_commands = {value}\n");
            let message = load_err(&write_repo(&root, &text), None);
            assert!(message.contains("format_commands"), "{value}: {message:?}");
        }
    }

    #[test]
    fn cache_dirs_need_install_commands() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let text = replace_line(
            &with_setup(GRADLE_SETUP),
            "install_commands",
            "install_commands = []",
        );
        let message = load_err(&write_repo(&root, &text), None);
        assert!(
            message.contains("cache_dirs requires install_commands"),
            "{message:?}"
        );
    }

    #[test]
    fn intake_table_overrides_trusted_authors_and_validates_entries() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let explicit = format!(
            "{RFC_REPO_TOML}\n[intake]\ntrusted_authors = [\"hugues-vnsgn\", \"Alice-Dev\"]\n"
        );
        let config = load_ok(&write_repo(&root, &explicit), None);
        assert_eq!(
            config.trusted_authors,
            strings(&["hugues-vnsgn", "Alice-Dev"])
        );

        let empty = format!("{RFC_REPO_TOML}\n[intake]\ntrusted_authors = []\n");
        assert_eq!(
            load_ok(&write_repo(&root, &empty), None).trusted_authors,
            Vec::<String>::new()
        );

        let long_login = "a".repeat(40);
        let cases = [
            (
                format!("intake = []\n{RFC_REPO_TOML}"),
                "[intake] must be a table",
            ),
            (
                format!("{RFC_REPO_TOML}\n[intake]\n"),
                "[intake]: missing key.*trusted_authors",
            ),
            (
                format!(
                    "{RFC_REPO_TOML}\n[intake]\ntrusted_authors = [\"octo\"]\nlabels = [\"ready\"]\n"
                ),
                "[intake]: unknown",
            ),
            (
                format!("{RFC_REPO_TOML}\n[intake]\ntrusted_authors = \"octo\"\n"),
                "must be a list",
            ),
            (
                format!("{RFC_REPO_TOML}\n[intake]\ntrusted_authors = [\"-octo\"]\n"),
                "GitHub login",
            ),
            (
                format!("{RFC_REPO_TOML}\n[intake]\ntrusted_authors = [\"octo cat\"]\n"),
                "GitHub login",
            ),
            (
                format!("{RFC_REPO_TOML}\n[intake]\ntrusted_authors = [\"\"]\n"),
                "non-empty string",
            ),
            (
                format!("{RFC_REPO_TOML}\n[intake]\ntrusted_authors = [42]\n"),
                "non-empty string",
            ),
            (
                format!("{RFC_REPO_TOML}\n[intake]\ntrusted_authors = [\"{long_login}\"]\n"),
                "GitHub login",
            ),
        ];
        for (text, pattern) in cases {
            let message = load_err(&write_repo(&root, &text), None);
            if pattern.contains(".*") {
                let parts: Vec<&str> = pattern.split(".*").collect();
                assert!(
                    parts.iter().all(|part| message.contains(part)),
                    "{message:?} lacks {pattern:?}"
                );
            } else {
                assert!(message.contains(pattern), "{message:?} lacks {pattern:?}");
            }
        }
    }

    #[test]
    fn budget_accepts_integer_usd() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let text = replace_line(
            RFC_REPO_TOML,
            "max_builder_budget_usd",
            "max_builder_budget_usd = 5",
        );
        assert_eq!(
            load_ok(&write_repo(&root, &text), None)
                .budgets
                .max_builder_budget_usd,
            5.0
        );
    }

    #[test]
    fn expands_home_in_paths() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let mut env = EnvGuard::new();
        let home = root.join("home");
        env.set("HOME", &home.to_string_lossy());
        env.remove("HSTACK_HOME");
        let mut text = replace_line(RFC_REPO_TOML, "repo_path", "repo_path = \"~/Codes/jev\"");
        text = replace_line(&text, "toolchain_path", "toolchain_path = \"~/bin\"");
        text = replace_line(
            &text,
            "deps_cache_dir",
            "deps_cache_dir = \"~/.hstack/deps\"",
        );
        let config = load_ok(&write_repo(&root, &text), None);
        assert_eq!(config.repo_path, home.join("Codes/jev"));
        assert_eq!(config.toolchain_path, home.join("bin"));
        assert_eq!(config.setup.deps_cache_dir, home.join(".hstack/deps"));
    }

    #[test]
    fn rejects_unknown_keys() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let cases: &[(&str, &str)] = &[
            ("", "auto_merge = true"),
            ("", "anti_ouroboros = true"),
            ("", "skills = []"),
            ("drivers", "auto_merge = true"),
            ("drivers", "fallback_verifier_driver = \"claude\""),
            ("budgets", "max_verifier_turns = 5"),
            ("setup", "max_parallel = 2"),
            ("verification", "tier2_commands = []"),
        ];
        for (table, extra) in cases {
            let (text, where_) = if table.is_empty() {
                (
                    format!("{extra}\n{RFC_REPO_TOML}"),
                    "repo config".to_string(),
                )
            } else {
                (
                    RFC_REPO_TOML
                        .replace(&format!("[{table}]\n"), &format!("[{table}]\n{extra}\n")),
                    format!("[{table}]"),
                )
            };
            let message = load_err(&write_repo(&root, &text), None);
            assert!(
                message.contains(&format!("{where_}: unknown key")),
                "{table} {extra}: {message:?}"
            );
        }
    }

    #[test]
    fn rejects_unknown_table() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let text = format!("{RFC_REPO_TOML}\n[anti_ouroboros]\nenabled = true\n");
        let message = load_err(&write_repo(&root, &text), None);
        assert!(message.contains("unknown key"), "{message:?}");
    }

    #[test]
    fn rejects_missing_key() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let keys = [
            "repo_id",
            "repo_path",
            "default_base_branch",
            "forge_account",
            "toolchain_path",
            "builder_driver",
            "builder_model",
            "builder_effort",
            "verifier_driver",
            "verifier_model",
            "verifier_effort",
            "max_fix_rounds",
            "max_builder_turns",
            "max_builder_budget_usd",
            "max_worker_timeout_s",
            "deps_cache_dir",
            "lockfiles",
            "install_commands",
            "tier1_commands",
            "protected_paths",
            "protected_existing_paths",
            "protected_package_json_keys",
            "sandbox_allow",
        ];
        for key in keys {
            let text = drop_line(RFC_REPO_TOML, key);
            let message = load_err(&write_repo(&root, &text), None);
            assert!(message.contains("missing key"), "{key}: {message:?}");
            assert!(message.contains(key), "{key}: {message:?}");
        }
    }

    #[test]
    fn rejects_missing_table() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        for table in ["drivers", "budgets", "setup", "verification"] {
            let text = without_table(RFC_REPO_TOML, table);
            let message = load_err(&write_repo(&root, &text), None);
            assert!(message.contains("missing key"), "{table}: {message:?}");
            assert!(message.contains(table), "{table}: {message:?}");
        }
    }

    #[test]
    fn rejects_non_table_section() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        for table in ["drivers", "budgets", "setup", "verification"] {
            let text = format!(
                "{table} = \"claude\"\n{}",
                without_table(RFC_REPO_TOML, table)
            );
            let message = load_err(&write_repo(&root, &text), None);
            assert!(
                message.contains(&format!("[{table}] must be a table")),
                "{table}: {message:?}"
            );
        }
    }

    #[test]
    fn rejects_bad_budget_values() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let cases: &[(&str, &str)] = &[
            ("max_fix_rounds", "max_fix_rounds = true"),
            ("max_builder_turns", "max_builder_turns = false"),
            ("max_builder_budget_usd", "max_builder_budget_usd = true"),
            ("max_worker_timeout_s", "max_worker_timeout_s = true"),
            ("max_fix_rounds", "max_fix_rounds = 2.0"),
            ("max_worker_timeout_s", "max_worker_timeout_s = \"600\""),
            ("max_builder_budget_usd", "max_builder_budget_usd = inf"),
            ("max_builder_budget_usd", "max_builder_budget_usd = nan"),
            ("max_fix_rounds", "max_fix_rounds = -1"),
            ("max_builder_turns", "max_builder_turns = 0"),
            ("max_builder_budget_usd", "max_builder_budget_usd = 0.0"),
        ];
        for (key, line) in cases {
            let text = replace_line(RFC_REPO_TOML, key, line);
            let _ = load_err(&write_repo(&root, &text), None);
        }
    }

    #[test]
    fn accepts_arbitrary_precision_toml_integers() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let big = "9223372036854775808";
        let huge = "9".repeat(100);
        let mut text = replace_line(
            RFC_REPO_TOML,
            "max_fix_rounds",
            &format!("max_fix_rounds = {big}"),
        );
        text = replace_line(
            &text,
            "max_builder_turns",
            &format!("max_builder_turns = {huge}"),
        );
        text = replace_line(
            &text,
            "max_worker_timeout_s",
            "max_worker_timeout_s = 0x10000000000000000",
        );
        text = replace_line(
            &text,
            "max_builder_budget_usd",
            "max_builder_budget_usd = 9223372036854775808",
        );
        let config = load_ok(&write_repo(&root, &text), None);
        assert_eq!(config.budgets.max_fix_rounds.to_string(), big);
        assert_eq!(config.budgets.max_builder_turns.to_string(), huge);
        assert_eq!(
            config.budgets.max_worker_timeout_s.to_string(),
            "18446744073709551616"
        );
        assert_eq!(config.budgets.max_builder_budget_usd, 9223372036854775808.0);
    }

    #[test]
    fn rejects_bad_values() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let cases: &[(&str, &str)] = &[
            (
                "sandbox_allow",
                "sandbox_allow = [\"localhost\", \"network_all\"]",
            ),
            ("sandbox_allow", "sandbox_allow = [\"Localhost\"]"),
            ("sandbox_allow", "sandbox_allow = \"localhost\""),
            ("tier1_commands", "tier1_commands = []"),
            ("install_commands", "install_commands = [[]]"),
            ("tier1_commands", "tier1_commands = [[\"npm\", \"\"]]"),
            ("tier1_commands", "tier1_commands = [\"npm test\"]"),
            ("protected_paths", "protected_paths = [\"../outside\"]"),
            ("protected_paths", "protected_paths = [\".\"]"),
            ("protected_paths", "protected_paths = [\"./\"]"),
            ("protected_paths", "protected_paths = [\"./scripts/**\"]"),
            ("protected_paths", "protected_paths = [\"scripts//x\"]"),
            ("protected_paths", "protected_paths = [\"scripts/\"]"),
            (
                "protected_paths",
                "protected_paths = [\"package-lock.json \"]",
            ),
            ("lockfiles", "lockfiles = [\" package-lock.json\"]"),
            ("lockfiles", "lockfiles = [\"package-lock.json\\u0000\"]"),
            ("lockfiles", "lockfiles = [\"./package-lock.json\"]"),
            (
                "protected_existing_paths",
                "protected_existing_paths = [\"tests/./a\"]",
            ),
            ("repo_path", "repo_path = \"/Users/x\\u0000/repo\""),
            ("forge_account", "forge_account = \"-hugues\""),
            ("forge_account", "forge_account = \"--hostname=evil\""),
            ("forge_account", "forge_account = \"hugues vnsgn\""),
            ("forge_account", "forge_account = \"hugues\\n\""),
            ("default_base_branch", "default_base_branch = \"-main\""),
            (
                "default_base_branch",
                "default_base_branch = \"--upload-pack=x\"",
            ),
            ("default_base_branch", "default_base_branch = \"main dev\""),
            ("default_base_branch", "default_base_branch = \"main\\t\""),
            ("builder_model", "builder_model = \"claude-   \""),
            ("verifier_model", "verifier_model = \"gemini-4-neon \""),
            ("protected_paths", "protected_paths = [\"/etc/passwd\"]"),
            (
                "protected_package_json_keys",
                "protected_package_json_keys = [\"\"]",
            ),
            ("lockfiles", "lockfiles = \"package-lock.json\""),
            ("repo_id", "repo_id = \"../evil\""),
            ("repo_id", "repo_id = \"\""),
            ("repo_path", "repo_path = \"relative/repo\""),
            ("toolchain_path", "toolchain_path = \"\""),
            ("deps_cache_dir", "deps_cache_dir = \"cache\""),
            ("default_base_branch", "default_base_branch = \"   \""),
            ("forge_account", "forge_account = 7"),
            ("builder_driver", "builder_driver = \"codex\""),
            ("builder_effort", "builder_effort = \"max\""),
            ("verifier_effort", "verifier_effort = \"HIGH\""),
        ];
        for (key, line) in cases {
            let text = replace_line(RFC_REPO_TOML, key, line);
            let _ = load_err(&write_repo(&root, &text), None);
        }
    }

    #[test]
    fn rejects_bad_install_command_element() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        for commands_value in [
            "[[\"npm\", \"ci\"], []]",
            "[[\"npm\", \"ci\"], [\"\"]]",
            "[[\"npm\", \"ci\"], \"npm ci\"]",
            "[[\"npm\", 1]]",
        ] {
            let text = replace_line(
                RFC_REPO_TOML,
                "install_commands",
                &format!("install_commands = {commands_value}"),
            );
            let message = load_err(&write_repo(&root, &text), None);
            assert!(message.contains("install_commands"), "{message:?}");
        }
    }

    #[test]
    fn rejects_invalid_driver_pairing() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let cases = [
            (
                ("claude", "claude-opus-5-5"),
                ("claude", "claude-sonnet-5-5"),
            ),
            (("agy", "gemini-4-neon"), ("agy", "gemini-4-carbon")),
            (("agy", "claude-opus-5-5"), ("agy", "claude-sonnet-5-5")),
            (("claude", "gemini-4-neon"), ("agy", "gemini-4-carbon")),
            (("claude", "claude-opus-5-5"), ("agy", "claude-sonnet-5-5")),
            (("claude", "gpt-6"), ("agy", "gemini-4-neon")),
        ];
        for (builder, verifier) in cases {
            let mut text = replace_line(
                RFC_REPO_TOML,
                "builder_driver",
                &format!("builder_driver = \"{}\"", builder.0),
            );
            text = replace_line(
                &text,
                "builder_model",
                &format!("builder_model = \"{}\"", builder.1),
            );
            text = replace_line(
                &text,
                "verifier_driver",
                &format!("verifier_driver = \"{}\"", verifier.0),
            );
            text = replace_line(
                &text,
                "verifier_model",
                &format!("verifier_model = \"{}\"", verifier.1),
            );
            let message = load_err(&write_repo(&root, &text), None);
            assert!(message.contains("[drivers]"), "{message:?}");
        }
    }

    #[test]
    fn accepts_cross_vendor_agy_builder_and_verifier_pairing() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let text = replace_line(RFC_REPO_TOML, "builder_driver", "builder_driver = \"agy\"");
        let config = load_ok(&write_repo(&root, &text), None);
        assert_eq!(config.drivers.builder_driver, "agy");
        assert_eq!(config.drivers.builder_vendor(), "anthropic");
        assert_eq!(config.drivers.verifier_driver, "agy");
        assert_eq!(config.drivers.verifier_vendor(), "google");
    }

    fn claude_only_toml(opt_in: &str) -> String {
        let text = replace_line(
            RFC_REPO_TOML,
            "verifier_driver",
            "verifier_driver = \"claude\"",
        );
        replace_line(
            &text,
            "verifier_model",
            &format!("verifier_model = \"claude-opus-5-6\"\n{opt_in}"),
        )
    }

    #[test]
    fn same_vendor_verifier_needs_the_opt_in_key() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let path = write_repo(&root, &claude_only_toml(""));
        let message = load_err(&path, None);
        assert_eq!(
            message,
            format!(
                "{}: [drivers]: builder and verifier share vendor 'anthropic'; verification must be cross-vendor unless allow_same_vendor_verifier = true, which makes a verifier PASS advice only",
                path.display()
            )
        );
        let text = claude_only_toml("allow_same_vendor_verifier = false");
        let message = load_err(&write_repo(&root, &text), None);
        assert!(message.contains("share vendor"), "{message:?}");
        let text = claude_only_toml("allow_same_vendor_verifier = true");
        let config = load_ok(&write_repo(&root, &text), None);
        assert!(config.drivers.allow_same_vendor_verifier);
        assert_eq!(config.drivers.review(), "same-vendor");
    }

    #[test]
    fn opt_in_key_must_be_boolean() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        for value in ["\"true\"", "1"] {
            let text = claude_only_toml(&format!("allow_same_vendor_verifier = {value}"));
            let message = load_err(&write_repo(&root, &text), None);
            assert!(
                message.contains("allow_same_vendor_verifier must be true or false"),
                "{message:?}"
            );
        }
    }

    #[test]
    fn read_only_dirs_are_empty_by_default_and_resolved_when_set() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let mut env = EnvGuard::new();
        let (owner, hstack_home) = setup_owner(&root);
        env.set("HOME", &owner.to_string_lossy());
        env.set("HSTACK_HOME", &hstack_home.to_string_lossy());
        assert_eq!(
            load_ok(&write_repo(&root, RFC_REPO_TOML), None)
                .drivers
                .read_only_dirs,
            Vec::<PathBuf>::new()
        );
        assert_eq!(
            load_with_folders(&root, &owner, &[]).expect("no folders"),
            Vec::<PathBuf>::new()
        );
        let crate_dir = owner.join(CRATE);
        let link = root.join("link");
        symlink(&crate_dir, &link).expect("symlink");
        let folders = vec![
            format!("~/{CRATE}"),
            crate_dir.to_string_lossy().into_owned(),
            link.to_string_lossy().into_owned(),
        ];
        let dirs = load_with_folders(&root, &owner, &folders).expect("folders");
        assert_eq!(dirs, vec![crate_dir]);
    }

    #[test]
    fn read_only_dir_may_not_expose_a_private_place() {
        let _guard = lock_env();
        let folders: &[(&str, &str)] = &[
            ("~", "home folder"),
            ("~/..", "home folder"),
            ("/", "home folder"),
            ("~/.hstack", "hold or lie in"),
            ("~/.hstack/holdouts", "hold or lie in"),
            ("~/.claude", "hold or lie in"),
            ("~/.claude/projects", "hold or lie in"),
            ("~/.claude-work", "hold or lie in"),
            ("~/.ssh", "hold or lie in"),
            ("~/.gnupg", "hold or lie in"),
            ("~/.aws", "hold or lie in"),
            ("~/.config/gh", "hold or lie in"),
            ("~/Library", "hold or lie in"),
            ("~/Library/Keychains", "hold or lie in"),
            ("~/Codes", "hold or lie in"),
            ("~/Codes/app", "hold or lie in"),
            ("~/Codes/app/src", "hold or lie in"),
            ("~/../../data", "hold or lie in"),
            ("~/../../data/hstack", "hold or lie in"),
            ("~/../../data/hstack/holdouts", "hold or lie in"),
        ];
        for through_symlink in [false, true] {
            for (folder, reason) in folders {
                let (_dir, root) = temp_root();
                let mut env = EnvGuard::new();
                let (owner, hstack_home) = setup_owner(&root);
                env.set("HOME", &owner.to_string_lossy());
                env.set("HSTACK_HOME", &hstack_home.to_string_lossy());
                let folder_arg = if through_symlink {
                    let target = expand_test_folder(folder, &owner);
                    let link = root.join("link");
                    symlink(&target, &link).expect("symlink");
                    link.to_string_lossy().into_owned()
                } else {
                    (*folder).to_string()
                };
                let message = match load_with_folders(&root, &owner, &[folder_arg]) {
                    Ok(dirs) => panic!("{folder} (symlink {through_symlink}) gave {dirs:?}"),
                    Err(err) => err.to_string(),
                };
                assert!(
                    message.contains("read_only_dirs[0] must not") && message.contains(reason),
                    "{folder} (symlink {through_symlink}): {message:?}"
                );
            }
        }
    }

    #[test]
    fn read_only_dir_may_not_reach_a_private_place_that_is_a_symlink() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let mut env = EnvGuard::new();
        let (owner, hstack_home) = setup_owner(&root);
        env.set("HOME", &owner.to_string_lossy());
        env.set("HSTACK_HOME", &hstack_home.to_string_lossy());
        let keys = root.join("dotfiles").join("ssh");
        std::fs::create_dir_all(&keys).expect("keys dir");
        let ssh = owner.join(".ssh");
        std::fs::remove_dir(&ssh).expect("remove ssh dir");
        symlink(&keys, &ssh).expect("ssh symlink");
        for folder in [keys.clone(), keys.parent().expect("parent").to_path_buf()] {
            let message =
                match load_with_folders(&root, &owner, &[folder.to_string_lossy().into_owned()]) {
                    Ok(dirs) => panic!("{} gave {dirs:?}", folder.display()),
                    Err(err) => err.to_string(),
                };
            assert!(message.contains("must not hold or lie in"), "{message:?}");
        }
    }

    #[test]
    fn private_place_in_another_case_is_refused() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let mut env = EnvGuard::new();
        let (owner, hstack_home) = setup_owner(&root);
        env.set("HOME", &owner.to_string_lossy());
        env.set("HSTACK_HOME", &hstack_home.to_string_lossy());
        if !owner.join(".SSH").exists() {
            return;
        }
        let message = match load_with_folders(&root, &owner, &["~/.SSH".to_string()]) {
            Ok(dirs) => panic!("~/.SSH gave {dirs:?}"),
            Err(err) => err.to_string(),
        };
        assert!(message.contains("must not hold or lie in"), "{message:?}");
    }

    #[test]
    fn read_only_dir_must_be_an_existing_absolute_folder() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let mut env = EnvGuard::new();
        let (owner, hstack_home) = setup_owner(&root);
        env.set("HOME", &owner.to_string_lossy());
        env.set("HSTACK_HOME", &hstack_home.to_string_lossy());
        std::fs::write(owner.join("file.txt"), "x").expect("write file");
        std::fs::create_dir_all(owner.join("od\"d")).expect("odd dir");
        let cases = [
            ("~/.cargo/registry/src/gone", "existing folder"),
            ("~/.cargo/registry/src/*", "existing folder"),
            ("~/file.txt", "existing folder"),
            ("registry/src", "absolute path"),
            ("~/od\"d", "unsafe in a sandbox profile"),
        ];
        for (folder, reason) in cases {
            let folders = vec![format!("~/{CRATE}"), folder.to_string()];
            let message = match load_with_folders(&root, &owner, &folders) {
                Ok(dirs) => panic!("{folder} gave {dirs:?}"),
                Err(err) => err.to_string(),
            };
            assert!(
                message.contains("read_only_dirs[1]") && message.contains(reason),
                "{folder}: {message:?}"
            );
        }
    }

    #[test]
    fn read_only_dirs_need_a_claude_worker() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let mut env = EnvGuard::new();
        let (owner, hstack_home) = setup_owner(&root);
        env.set("HOME", &owner.to_string_lossy());
        env.set("HSTACK_HOME", &hstack_home.to_string_lossy());
        let text = replace_line(RFC_REPO_TOML, "builder_driver", "builder_driver = \"agy\"");
        let effort = format!("verifier_effort = \"high\"\nread_only_dirs = [\"~/{CRATE}\"]");
        let text = replace_line(&text, "verifier_effort", &effort);
        let message = load_err(&write_repo(&root, &text), None);
        assert!(
            message.contains("needs a claude builder or verifier"),
            "{message:?}"
        );
    }

    #[test]
    fn rejects_invalid_toml() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let message = load_err(&write_repo(&root, "repo_id = \n"), None);
        assert!(message.contains("invalid TOML"), "{message:?}");
    }

    #[test]
    fn rejects_missing_file() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let message = load_err(&root.join("absent.toml"), None);
        assert!(message.contains("cannot read"), "{message:?}");
    }

    #[test]
    fn default_hstack_home_reads_env() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let mut env = EnvGuard::new();
        env.set("HOME", &root.to_string_lossy());
        env.set("HSTACK_HOME", &root.join("custom").to_string_lossy());
        assert_eq!(default_hstack_home().expect("home"), root.join("custom"));
        env.set("HSTACK_HOME", "~/custom-hstack");
        assert_eq!(
            default_hstack_home().expect("home"),
            root.join("custom-hstack")
        );
        for unset in ["", "   ", "\t\n"] {
            env.set("HSTACK_HOME", unset);
            assert_eq!(default_hstack_home().expect("home"), root.join(".hstack"));
        }
        env.remove("HSTACK_HOME");
        assert_eq!(default_hstack_home().expect("home"), root.join(".hstack"));
    }

    #[test]
    fn resolve_repo_config_reads_from_home() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        make_dir(&root, "repos");
        write_file(&root.join("repos"), "jev-ios-bridge.toml", RFC_REPO_TOML);
        let config = match resolve_repo_config("jev-ios-bridge", Some(&root)) {
            Ok(config) => config,
            Err(err) => panic!("{err}"),
        };
        assert_eq!(config.repo_id, "jev-ios-bridge");
    }

    #[test]
    fn resolve_repo_config_uses_hstack_home_env() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let mut env = EnvGuard::new();
        make_dir(&root, "repos");
        write_file(&root.join("repos"), "jev-ios-bridge.toml", RFC_REPO_TOML);
        env.set("HSTACK_HOME", &root.to_string_lossy());
        let config = match resolve_repo_config("jev-ios-bridge", None) {
            Ok(config) => config,
            Err(err) => panic!("{err}"),
        };
        assert_eq!(
            config.repo_path.file_name().and_then(|name| name.to_str()),
            Some("jev-ios-bridge")
        );
    }

    #[test]
    fn resolve_repo_config_rejects_mismatched_repo_id() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        make_dir(&root, "repos");
        write_file(&root.join("repos"), "other-repo.toml", RFC_REPO_TOML);
        let message = match resolve_repo_config("other-repo", Some(&root)) {
            Ok(_) => panic!("expected an error"),
            Err(err) => err.to_string(),
        };
        assert!(message.contains("does not match"), "{message:?}");
    }

    #[test]
    fn resolve_repo_config_rejects_unsafe_repo_id() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        for repo_id in [
            "../jev-ios-bridge",
            "a/b",
            "..",
            ".",
            "",
            "Jev",
            "jev ios",
            "jev.toml",
            "/abs",
            "-x",
        ] {
            let message = match resolve_repo_config(repo_id, Some(&root)) {
                Ok(_) => panic!("{repo_id:?} accepted"),
                Err(err) => err.to_string(),
            };
            assert!(message.contains("slug"), "{repo_id:?}: {message:?}");
        }
    }
}
