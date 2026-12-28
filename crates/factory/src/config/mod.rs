//! Reading what the owner wrote: repo configs, work item specs and hidden test sets.
//!
//! From `factory/config.py`. Everything is checked here, at the border. What the other modules get
//! is a type of [`crate::types`] that keeps its own rules.
//!
//! An unknown key is refused, because a typo in a rule must not switch the rule off. The keys of a
//! file are checked in the order of 0.3.1, so a file with two faults names the same one.

mod holdout;
mod repo;
mod spec;

use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};

pub use holdout::load_holdout_set;
pub use repo::{load_repo_config, resolve_repo_config};
pub use spec::{load_spec_and_repo, load_work_item_spec, parse_work_item_spec};

use crate::os::fs::FsError;
use crate::pystr::repr;
use crate::types::{Argv, GithubLogin, HstackHome, Slug};

/// Why a file of the owner cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// `what` is `repo config` or `spec`.
    #[error("{}: cannot read {what}: {source}", path.display())]
    Unreadable {
        path: PathBuf,
        what: &'static str,
        source: FsError,
    },
    /// `problem` names the key or the line, and what is wrong there.
    #[error("{}: {problem}", path.display())]
    Invalid { path: PathBuf, problem: String },
    /// A message whose path and line have no colon between them, as Python writes them.
    #[error("{0}")]
    Text(String),
    #[error("holdout set {} at {}: {problem}", repr(name), folder.display())]
    HoldoutSet {
        name: String,
        folder: PathBuf,
        problem: String,
    },
    /// A name that no config file can have.
    #[error("repo id must be a lowercase slug, got {}", repr(.0))]
    RepoId(String),
    #[error("cannot find the home folder: {0}")]
    NoUserHome(#[from] io::Error),
}

/// The hStack home as the user named it: `--home`, else `HSTACK_HOME`, else `~/.hstack`.
///
/// A leading `~` is filled in. An `HSTACK_HOME` of only spaces counts as not set. Links stay, so
/// [`resolve_home`] must follow before anything uses it.
///
/// # Errors
///
/// If it needs the user's home folder and the system does not know it.
pub fn hstack_home(given: Option<&Path>) -> Result<PathBuf, ConfigError> {
    let path = match given {
        Some(path) => {
            let text = path.to_string_lossy();
            if text.starts_with('~') {
                expand_user(&text).map_err(ConfigError::NoUserHome)?
            } else {
                normalize_path(path)
            }
        }
        None => {
            let configured = std::env::var_os("HSTACK_HOME")
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_default();
            let trimmed = crate::pystr::strip(&configured);
            if trimmed.is_empty() {
                let home = home_folder().map_err(ConfigError::NoUserHome)?;
                normalize_path(&home.join(".hstack"))
            } else if trimmed.starts_with('~') {
                expand_user(trimmed).map_err(ConfigError::NoUserHome)?
            } else {
                normalize_path(Path::new(trimmed))
            }
        }
    };
    Ok(path)
}

/// The hStack home without links, as every other module needs it. The folder may not exist yet.
pub fn resolve_home(home: &Path) -> HstackHome {
    HstackHome::new(crate::os::fs::resolve(home))
}

pub(crate) fn invalid(path: &Path, problem: impl Into<String>) -> ConfigError {
    ConfigError::Invalid {
        path: path.to_path_buf(),
        problem: problem.into(),
    }
}

pub(crate) fn line_invalid(path: &Path, line: usize, problem: impl Into<String>) -> ConfigError {
    let mut at = path.as_os_str().to_os_string();
    at.push(format!(":{line}"));
    ConfigError::Invalid {
        path: PathBuf::from(at),
        problem: problem.into(),
    }
}

pub(crate) fn unreadable(path: &Path, what: &'static str, source: io::Error) -> ConfigError {
    ConfigError::Unreadable {
        path: path.to_path_buf(),
        what,
        source: FsError::new(path, source),
    }
}

/// The user's home folder from `HOME`, or from the system when it is not set.
pub(crate) fn home_folder() -> io::Result<PathBuf> {
    match std::env::var_os("HOME") {
        Some(home) => Ok(PathBuf::from(home)),
        None => crate::os::user::home(),
    }
}

/// Fills a leading `~` as Python's `Path.expanduser` does, and normalizes the path.
pub(crate) fn expand_user(text: &str) -> io::Result<PathBuf> {
    let Some(rest) = text.strip_prefix('~') else {
        return Ok(normalize_path(Path::new(text)));
    };
    let (user, tail) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    if !user.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Could not determine home directory.",
        ));
    }
    let home = home_folder()?;
    let mut combined = OsString::from(home);
    combined.push(tail);
    Ok(normalize_path(Path::new(&combined)))
}

pub(crate) fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        if !matches!(component, Component::CurDir) {
            out.push(component.as_os_str());
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

pub(crate) fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

pub(crate) fn required<'a>(table: &'a toml::Table, key: &str) -> &'a toml::Value {
    table.get(key).expect("required key checked")
}

/// Parses a TOML document with the `toml` crate. A float too large for `f64` stays infinite,
/// as Python's `tomllib` gives it, so the `finite` rule names the field.
pub(crate) fn parse_toml(text: &str) -> Result<toml::Table, String> {
    let parsed = toml::de::DeTable::parse(text).map_err(|err| err.to_string())?;
    convert_table(parsed.into_inner())
}

fn convert_table(table: toml::de::DeTable<'_>) -> Result<toml::Table, String> {
    let mut out = toml::Table::new();
    for (key, value) in table {
        out.insert(
            key.into_inner().into_owned(),
            convert_value(value.into_inner())?,
        );
    }
    Ok(out)
}

fn convert_value(value: toml::de::DeValue<'_>) -> Result<toml::Value, String> {
    match value {
        toml::de::DeValue::String(text) => Ok(toml::Value::String(text.into_owned())),
        toml::de::DeValue::Integer(number) => i64::from_str_radix(number.as_str(), number.radix())
            .map(toml::Value::Integer)
            .map_err(|_| "integer number overflowed".to_owned()),
        toml::de::DeValue::Float(number) => number
            .as_str()
            .parse::<f64>()
            .map(toml::Value::Float)
            .map_err(|_| "invalid float".to_owned()),
        toml::de::DeValue::Boolean(flag) => Ok(toml::Value::Boolean(flag)),
        toml::de::DeValue::Datetime(value) => Ok(toml::Value::Datetime(value)),
        toml::de::DeValue::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items.iter() {
                out.push(convert_value(item.get_ref().clone())?);
            }
            Ok(toml::Value::Array(out))
        }
        toml::de::DeValue::Table(table) => Ok(toml::Value::Table(convert_table(table)?)),
    }
}

pub(crate) fn check_table(
    data: &toml::Table,
    keys: &[&str],
    optional: &[&str],
    where_: &str,
) -> Result<(), String> {
    let mut missing: Vec<&str> = keys
        .iter()
        .copied()
        .filter(|key| !data.contains_key(*key))
        .collect();
    let mut unknown: Vec<&str> = data
        .keys()
        .map(String::as_str)
        .filter(|key| !keys.contains(key) && !optional.contains(key))
        .collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        return Err(format!("{where_}: missing key(s) {}", missing.join(", ")));
    }
    if !unknown.is_empty() {
        unknown.sort_unstable();
        return Err(format!("{where_}: unknown key(s) {}", unknown.join(", ")));
    }
    Ok(())
}

pub(crate) fn string_text(value: &str, where_: &str) -> Result<String, String> {
    if crate::pystr::strip(value).is_empty() {
        return Err(format!("{where_} must be a non-empty string"));
    }
    if value.contains('\0') {
        return Err(format!("{where_} must not contain a NUL byte"));
    }
    Ok(value.to_owned())
}

pub(crate) fn as_string(value: &toml::Value, where_: &str) -> Result<String, String> {
    match value {
        toml::Value::String(text) => string_text(text, where_),
        _ => Err(format!("{where_} must be a non-empty string")),
    }
}

pub(crate) fn token_text(value: &str, where_: &str) -> Result<String, String> {
    let text = string_text(value, where_)?;
    if text.starts_with('-')
        || text
            .chars()
            .any(|ch| crate::pystr::is_space(ch) || !crate::pystr::is_printable(ch))
    {
        return Err(format!(
            "{where_} must not start with '-' or contain whitespace or control characters, got {}",
            repr(&text)
        ));
    }
    Ok(text)
}

pub(crate) fn as_token(value: &toml::Value, where_: &str) -> Result<String, String> {
    let text = as_string(value, where_)?;
    token_text(&text, where_)
}

pub(crate) fn slug_text(value: &str, where_: &str) -> Result<Slug, String> {
    let text = string_text(value, where_)?;
    match text.parse::<Slug>() {
        Ok(slug) => Ok(slug),
        Err(_) => Err(format!(
            "{where_} must be a lowercase slug, got {}",
            repr(&text)
        )),
    }
}

pub(crate) fn as_slug(value: &toml::Value, where_: &str) -> Result<Slug, String> {
    let text = as_string(value, where_)?;
    slug_text(&text, where_)
}

pub(crate) fn github_login_text(value: &str, where_: &str) -> Result<GithubLogin, String> {
    let text = string_text(value, where_)?;
    match text.parse::<GithubLogin>() {
        Ok(login) => Ok(login),
        Err(_) => Err(format!(
            "{where_} must be a GitHub login, got {}",
            repr(&text)
        )),
    }
}

pub(crate) fn as_github_login(value: &toml::Value, where_: &str) -> Result<GithubLogin, String> {
    let text = as_string(value, where_)?;
    github_login_text(&text, where_)
}

pub(crate) fn as_choice(
    value: &toml::Value,
    allowed: &[&str],
    where_: &str,
) -> Result<String, String> {
    let text = as_string(value, where_)?;
    if !allowed.contains(&text.as_str()) {
        let mut sorted = allowed.to_vec();
        sorted.sort_unstable();
        return Err(format!(
            "{where_} must be one of {}, got {}",
            sorted.join(", "),
            repr(&text)
        ));
    }
    Ok(text)
}

pub(crate) fn is_repo_relative(text: &str) -> bool {
    if text.is_empty()
        || text.starts_with('/')
        || text.contains('\\')
        || text != crate::pystr::strip(text)
    {
        return false;
    }
    !text
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
}

pub(crate) fn relative_path_text(value: &str, where_: &str) -> Result<String, String> {
    let text = string_text(value, where_)?;
    if !is_repo_relative(&text) {
        return Err(format!(
            "{where_} must be a repository-relative path, got {}",
            repr(&text)
        ));
    }
    Ok(text)
}

pub(crate) fn as_relative_path(value: &toml::Value, where_: &str) -> Result<String, String> {
    let text = as_string(value, where_)?;
    relative_path_text(&text, where_)
}

pub(crate) fn as_list<T>(
    value: &toml::Value,
    where_: &str,
    item: impl Fn(&toml::Value, &str) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    let toml::Value::Array(values) = value else {
        return Err(format!("{where_} must be a list"));
    };
    let mut items = Vec::with_capacity(values.len());
    for (index, element) in values.iter().enumerate() {
        items.push(item(element, &format!("{where_}[{index}]"))?);
    }
    Ok(items)
}

pub(crate) fn as_command(value: &toml::Value, where_: &str) -> Result<Argv, String> {
    let words = as_list(value, where_, as_string)?;
    if words.is_empty() {
        return Err(format!("{where_} must be a non-empty command"));
    }
    Argv::try_from(words).map_err(|err| err.to_string())
}

pub(crate) fn absolute_path(value: &toml::Value, where_: &str) -> Result<PathBuf, String> {
    let text = as_string(value, where_)?;
    let path = expand_user(&text).map_err(|err| err.to_string())?;
    if !path.is_absolute() {
        return Err(format!(
            "{where_} must be an absolute path, got {}",
            repr(&path.to_string_lossy())
        ));
    }
    Ok(path)
}

pub(crate) fn safe_profile_path(path: &Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    if text
        .chars()
        .any(|ch| matches!(ch, '"' | '\\' | '\n' | '\r' | '\0'))
    {
        return Err(format!(
            "path {} contains a character unsafe in a sandbox profile",
            repr(&text)
        ));
    }
    Ok(())
}
