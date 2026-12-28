//! Shared value checks and Python-compatible text helpers.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use num_bigint::BigInt;
use num_traits::ToPrimitive;
use same_file::is_same_file;
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use super::ConfigError;
use super::toml::{Table, Value};

pub(crate) fn is_python_space(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{001c}'..='\u{001f}')
}

pub(crate) fn strip_python(text: &str) -> &str {
    text.trim_matches(is_python_space)
}

pub(crate) fn is_python_printable(ch: char) -> bool {
    ch == ' '
        || !matches!(
            ch.general_category_group(),
            GeneralCategoryGroup::Other | GeneralCategoryGroup::Separator
        )
}

pub(crate) fn is_slug(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let slug_char = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let mut index = 0;
    while index < bytes.len() && slug_char(bytes[index]) {
        index += 1;
    }
    if index == 0 {
        return false;
    }
    while index < bytes.len() {
        if bytes[index] != b'-' && bytes[index] != b'_' {
            return false;
        }
        index += 1;
        let start = index;
        while index < bytes.len() && slug_char(bytes[index]) {
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    true
}

pub(crate) fn is_github_login(text: &str) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 39
        && bytes[0].is_ascii_alphanumeric()
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
}

pub(crate) fn is_repo_relative(text: &str) -> bool {
    if text.is_empty() || text.starts_with('/') {
        return false;
    }
    if text.contains('\\') || text != strip_python(text) {
        return false;
    }
    let mut parts = Vec::new();
    for part in text.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        parts.push(part);
    }
    if parts.is_empty() || parts.contains(&"..") {
        return false;
    }
    parts.join("/") == text
}

pub(crate) fn py_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if is_python_printable(c) => out.push(c),
            c => {
                let code = u32::from(c);
                if code <= 0xff {
                    let _ = write!(out, "\\x{code:02x}");
                } else if code <= 0xffff {
                    let _ = write!(out, "\\u{code:04x}");
                } else {
                    let _ = write!(out, "\\U{code:08x}");
                }
            }
        }
    }
    out.push(quote);
    out
}

pub(crate) fn check_string(value: &str, where_: &str) -> Result<(), ConfigError> {
    if strip_python(value).is_empty() {
        return Err(ConfigError::new(format!(
            "{where_} must be a non-empty string"
        )));
    }
    if value.contains('\0') {
        return Err(ConfigError::new(format!(
            "{where_} must not contain a NUL byte"
        )));
    }
    Ok(())
}

pub(crate) fn as_string(value: &Value, where_: &str) -> Result<String, ConfigError> {
    match value {
        Value::String(text) => {
            check_string(text, where_)?;
            Ok(text.clone())
        }
        _ => Err(ConfigError::new(format!(
            "{where_} must be a non-empty string"
        ))),
    }
}

pub(crate) fn token_text(value: &str, where_: &str) -> Result<String, ConfigError> {
    check_string(value, where_)?;
    if value.starts_with('-')
        || value
            .chars()
            .any(|ch| is_python_space(ch) || !is_python_printable(ch))
    {
        return Err(ConfigError::new(format!(
            "{where_} must not start with '-' or contain whitespace or control characters, got {}",
            py_repr(value)
        )));
    }
    Ok(value.to_string())
}

pub(crate) fn as_token(value: &Value, where_: &str) -> Result<String, ConfigError> {
    let text = as_string(value, where_)?;
    token_text(&text, where_)
}

pub(crate) fn slug_text(value: &str, where_: &str) -> Result<String, ConfigError> {
    check_string(value, where_)?;
    if !is_slug(value) {
        return Err(ConfigError::new(format!(
            "{where_} must be a lowercase slug, got {}",
            py_repr(value)
        )));
    }
    Ok(value.to_string())
}

pub(crate) fn as_slug(value: &Value, where_: &str) -> Result<String, ConfigError> {
    let text = as_string(value, where_)?;
    slug_text(&text, where_)
}

pub(crate) fn github_login_text(value: &str, where_: &str) -> Result<String, ConfigError> {
    check_string(value, where_)?;
    if !is_github_login(value) {
        return Err(ConfigError::new(format!(
            "{where_} must be a GitHub login, got {}",
            py_repr(value)
        )));
    }
    Ok(value.to_string())
}

pub(crate) fn as_github_login(value: &Value, where_: &str) -> Result<String, ConfigError> {
    let text = as_string(value, where_)?;
    github_login_text(&text, where_)
}

pub(crate) fn as_choice(
    value: &Value,
    allowed: &[&str],
    where_: &str,
) -> Result<String, ConfigError> {
    let text = as_string(value, where_)?;
    if !allowed.contains(&text.as_str()) {
        let mut sorted = allowed.to_vec();
        sorted.sort_unstable();
        return Err(ConfigError::new(format!(
            "{where_} must be one of {}, got {}",
            sorted.join(", "),
            py_repr(&text)
        )));
    }
    Ok(text)
}

pub(crate) fn relative_path_text(value: &str, where_: &str) -> Result<String, ConfigError> {
    check_string(value, where_)?;
    if !is_repo_relative(value) {
        return Err(ConfigError::new(format!(
            "{where_} must be a repository-relative path, got {}",
            py_repr(value)
        )));
    }
    Ok(value.to_string())
}

pub(crate) fn as_relative_path(value: &Value, where_: &str) -> Result<String, ConfigError> {
    let text = as_string(value, where_)?;
    relative_path_text(&text, where_)
}

pub(crate) fn as_int(value: &Value, where_: &str) -> Result<BigInt, ConfigError> {
    match value {
        Value::Integer(number) => Ok(number.clone()),
        _ => Err(ConfigError::new(format!("{where_} must be an integer"))),
    }
}

/// An arbitrary-precision integer read from a config file.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConfigInt(BigInt);

impl ConfigInt {
    pub(crate) fn from_bigint(value: BigInt) -> Self {
        Self(value)
    }
}

impl std::fmt::Display for ConfigInt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::fmt::Debug for ConfigInt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

macro_rules! impl_config_int_eq {
    ($($kind:ty),* $(,)?) => {
        $(
            impl PartialEq<$kind> for ConfigInt {
                fn eq(&self, other: &$kind) -> bool {
                    self.0 == BigInt::from(*other)
                }
            }

            impl PartialEq<ConfigInt> for $kind {
                fn eq(&self, other: &ConfigInt) -> bool {
                    BigInt::from(*self) == other.0
                }
            }

            impl PartialOrd<$kind> for ConfigInt {
                fn partial_cmp(&self, other: &$kind) -> Option<std::cmp::Ordering> {
                    self.0.partial_cmp(&BigInt::from(*other))
                }
            }

            impl PartialOrd<ConfigInt> for $kind {
                fn partial_cmp(&self, other: &ConfigInt) -> Option<std::cmp::Ordering> {
                    BigInt::from(*self).partial_cmp(&other.0)
                }
            }
        )*
    };
}

impl_config_int_eq!(i128);

impl From<i128> for ConfigInt {
    fn from(value: i128) -> Self {
        Self(BigInt::from(value))
    }
}

pub(crate) fn as_bool(value: &Value, where_: &str) -> Result<bool, ConfigError> {
    match value {
        Value::Boolean(flag) => Ok(*flag),
        _ => Err(ConfigError::new(format!("{where_} must be true or false"))),
    }
}

pub(crate) fn as_number(value: &Value, where_: &str) -> Result<f64, ConfigError> {
    let number = match value {
        Value::Integer(big) => big
            .to_f64()
            .ok_or_else(|| ConfigError::new(format!("{where_} must be finite")))?,
        Value::Float(value) => *value,
        _ => return Err(ConfigError::new(format!("{where_} must be a number"))),
    };
    if !number.is_finite() {
        return Err(ConfigError::new(format!("{where_} must be finite")));
    }
    Ok(number)
}

pub(crate) fn as_list<T>(
    value: &Value,
    where_: &str,
    item: impl Fn(&Value, &str) -> Result<T, ConfigError>,
) -> Result<Vec<T>, ConfigError> {
    let Value::Array(values) = value else {
        return Err(ConfigError::new(format!("{where_} must be a list")));
    };
    let mut items = Vec::with_capacity(values.len());
    for (index, element) in values.iter().enumerate() {
        items.push(item(element, &format!("{where_}[{index}]"))?);
    }
    Ok(items)
}

pub(crate) fn as_command(value: &Value, where_: &str) -> Result<Vec<String>, ConfigError> {
    let command = as_list(value, where_, string_item)?;
    if command.is_empty() {
        return Err(ConfigError::new(format!(
            "{where_} must be a non-empty command"
        )));
    }
    Ok(command)
}

fn string_item(value: &Value, where_: &str) -> Result<String, ConfigError> {
    as_string(value, where_)
}

pub(crate) fn home_dir() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from(""))
}

pub(crate) fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        if let Component::CurDir = component {
            continue;
        }
        out.push(component.as_os_str());
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

pub(crate) fn expand_user(text: &str) -> Result<PathBuf, ConfigError> {
    if let Some(rest) = text.strip_prefix('~') {
        let (user, tail) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        };
        if user.is_empty() {
            let home = home_dir();
            let combined = format!("{}{}", home.to_string_lossy(), tail);
            return Ok(normalize_lexical(Path::new(&combined)));
        }
        return Err(ConfigError::new("Could not determine home directory."));
    }
    Ok(normalize_lexical(Path::new(text)))
}

pub(crate) fn as_absolute_path(value: &Value, where_: &str) -> Result<PathBuf, ConfigError> {
    let text = as_string(value, where_)?;
    let path = expand_user(&text)?;
    if !path.is_absolute() {
        return Err(ConfigError::new(format!(
            "{where_} must be an absolute path, got {}",
            py_repr(&path.to_string_lossy())
        )));
    }
    Ok(path)
}

pub(crate) fn resolve_path(path: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(path) {
        return real;
    }
    let mut current = path.to_path_buf();
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        if let Ok(real) = std::fs::canonicalize(&current) {
            let mut result = real;
            for part in tail.iter().rev() {
                if part == ".." {
                    result.pop();
                } else if part != "." {
                    result.push(part);
                }
            }
            return result;
        }
        match (current.parent(), current.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name.to_os_string());
                current = parent.to_path_buf();
            }
            _ => return normalize_lexical(path),
        }
    }
}

pub(crate) fn holds(outer: &Path, inner: &Path) -> bool {
    if !outer.exists() {
        return false;
    }
    let mut current = Some(inner);
    while let Some(path) = current {
        if path.exists() && is_same_file(path, outer).unwrap_or(false) {
            return true;
        }
        current = path.parent();
    }
    false
}

pub(crate) fn safe_profile_path(path: &Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    if text
        .chars()
        .any(|ch| matches!(ch, '"' | '\\' | '\n' | '\r' | '\0'))
    {
        return Err(format!(
            "path {} contains a character unsafe in a sandbox profile",
            py_repr(&text)
        ));
    }
    Ok(())
}

pub(crate) fn lexical_join(base: &Path, parts: &[&str]) -> PathBuf {
    let mut path = base.to_path_buf();
    for part in parts {
        path.push(part);
    }
    normalize_lexical(&path)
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

pub(crate) fn required<'a>(table: &'a Table, key: &str) -> &'a Value {
    table.get(key).expect("required key checked")
}

pub(crate) fn check_table(
    data: &Table,
    keys: &[&str],
    where_: &str,
    optional: &[&str],
) -> Result<(), ConfigError> {
    let mut missing: Vec<&str> = keys
        .iter()
        .copied()
        .filter(|key| !data.contains_key(key))
        .collect();
    let mut unknown: Vec<&str> = Vec::new();
    for key in data.keys() {
        if !keys.contains(&key) && !optional.contains(&key) {
            unknown.push(key);
        }
    }
    if !missing.is_empty() {
        missing.sort_unstable();
        return Err(ConfigError::new(format!(
            "{where_}: missing key(s) {}",
            missing.join(", ")
        )));
    }
    if !unknown.is_empty() {
        unknown.sort_unstable();
        return Err(ConfigError::new(format!(
            "{where_}: unknown key(s) {}",
            unknown.join(", ")
        )));
    }
    Ok(())
}
