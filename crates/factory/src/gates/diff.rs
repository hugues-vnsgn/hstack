//! The rules of the Diff Gate, over a list of entries and file readers.

use std::collections::HashSet;

use serde_json::{Map, Value};

use crate::git::DiffEntry;
use crate::pystr::repr;
use crate::types::{RepoPath, SetupConfig, VerificationConfig};

use super::paths::{is_package_json, repo_path_matches, repo_path_protected};

const KNOWN_STATUS: &[char] = &['A', 'C', 'D', 'M', 'R', 'T'];
const EXISTING_FILE_STATUS: &[char] = &['D', 'M', 'R', 'T'];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Base,
    Head,
}

/// One rule that a change breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleViolation {
    pub path: RepoPath,
    pub status: String,
    pub rule: String,
    pub detail: String,
}

/// What the Diff Gate rules decide about a list of entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffGateRules {
    pub changed_files: Vec<RepoPath>,
    pub violations: Vec<RuleViolation>,
}

impl DiffGateRules {
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }
}

fn number_parts(number: &serde_json::Number) -> NumberValue {
    if let Some(value) = number.as_i64() {
        NumberValue::Int(i128::from(value))
    } else if let Some(value) = number.as_u64() {
        NumberValue::Int(i128::from(value))
    } else {
        NumberValue::Float(number.as_f64().unwrap_or(f64::NAN))
    }
}

enum NumberValue {
    Int(i128),
    Float(f64),
}

fn int_float_equal(integer: i128, float: f64) -> bool {
    if !float.is_finite() || float.fract() != 0.0 {
        return false;
    }
    if float < i128::MIN as f64 || float > i128::MAX as f64 {
        return false;
    }
    float as i128 == integer
}

fn numbers_equal(left: &serde_json::Number, right: &serde_json::Number) -> bool {
    match (number_parts(left), number_parts(right)) {
        (NumberValue::Int(one), NumberValue::Int(two)) => one == two,
        (NumberValue::Float(one), NumberValue::Float(two)) => one == two,
        (NumberValue::Int(one), NumberValue::Float(two))
        | (NumberValue::Float(two), NumberValue::Int(one)) => int_float_equal(one, two),
    }
}

/// Python equality between JSON values: `true == 1`, `false == 0`, and `1 == 1.0`.
pub fn json_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(one), Value::Bool(two)) => one == two,
        (Value::Bool(one), Value::Number(two)) => {
            let wanted = if *one { 1 } else { 0 };
            numbers_equal(&serde_json::Number::from(wanted), two)
        }
        (Value::Number(one), Value::Bool(two)) => {
            let wanted = if *two { 1 } else { 0 };
            numbers_equal(one, &serde_json::Number::from(wanted))
        }
        (Value::Number(one), Value::Number(two)) => numbers_equal(one, two),
        (Value::String(one), Value::String(two)) => one == two,
        (Value::Array(one), Value::Array(two)) => {
            one.len() == two.len()
                && one
                    .iter()
                    .zip(two)
                    .all(|(left, right)| json_equal(left, right))
        }
        (Value::Object(one), Value::Object(two)) => {
            one.len() == two.len()
                && one
                    .iter()
                    .all(|(key, value)| two.get(key).is_some_and(|found| json_equal(value, found)))
        }
        _ => false,
    }
}

fn read_json_object(
    side: Side,
    path: &RepoPath,
    read_file: &impl Fn(Side, &RepoPath) -> Option<Vec<u8>>,
) -> Option<Map<String, Value>> {
    let bytes = read_file(side, path)?;
    match crate::text::json::parse_unique(&bytes) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

fn package_json_violations(
    entry: &DiffEntry,
    keys: &[String],
    allowed_protected_paths: &[String],
    read_file: &impl Fn(Side, &RepoPath) -> Option<Vec<u8>>,
) -> Vec<RuleViolation> {
    let rule = "protected_package_json_key";
    let kind = entry.status.chars().next().unwrap_or('\0');
    let mut violations = Vec::new();
    for path in entry.touched() {
        if !is_package_json(path) {
            continue;
        }
        let in_base = path == &entry.path && kind != 'A' && kind != 'C';
        let in_head = Some(path) == entry.new_path.as_ref().or(Some(&entry.path)) && kind != 'D';
        let base_obj = if in_base {
            read_json_object(Side::Base, path, read_file)
        } else {
            Some(Map::new())
        };
        let head_obj = if in_head {
            read_json_object(Side::Head, path, read_file)
        } else {
            Some(Map::new())
        };
        if base_obj.is_none() || head_obj.is_none() {
            let side = if base_obj.is_none() { "base" } else { "head" };
            let detail = format!(
                "{side} blob is missing, invalid JSON, has duplicate keys, or is not a JSON object; failing closed"
            );
            violations.push(RuleViolation {
                path: path.clone(),
                status: entry.status.clone(),
                rule: rule.to_owned(),
                detail,
            });
            continue;
        }
        if repo_path_matches(path, allowed_protected_paths) {
            continue;
        }
        let base_obj = base_obj.expect("checked above");
        let head_obj = head_obj.expect("checked above");
        for key in keys {
            let present_base = base_obj.contains_key(key);
            let present_head = head_obj.contains_key(key);
            let value_base = base_obj.get(key).filter(|value| !value.is_null());
            let value_head = head_obj.get(key).filter(|value| !value.is_null());
            let changed = present_base != present_head
                || match (value_base, value_head) {
                    (Some(one), Some(two)) => !json_equal(one, two),
                    (None, None) => false,
                    _ => true,
                };
            if changed {
                violations.push(RuleViolation {
                    path: path.clone(),
                    status: entry.status.clone(),
                    rule: rule.to_owned(),
                    detail: format!("package.json key {} changed", repr(key)),
                });
            }
        }
    }
    violations
}

/// The rules of the Diff Gate over entries that a caller already has.
pub fn run_diff_gate_rules(
    entries: &[DiffEntry],
    base_sha: &str,
    head_sha: &str,
    verification: &VerificationConfig,
    setup: &SetupConfig,
    allowed_protected_paths: &[String],
    read_file: impl Fn(Side, &RepoPath) -> Option<Vec<u8>>,
) -> DiffGateRules {
    if entries.is_empty() {
        let detail = format!("{base_sha}..{head_sha} changes no files");
        return DiffGateRules {
            changed_files: Vec::new(),
            violations: vec![RuleViolation {
                path: RepoPath::new(Vec::new()),
                status: String::new(),
                rule: "empty_diff".to_owned(),
                detail,
            }],
        };
    }
    let mut changed_files = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        for path in entry.touched() {
            if seen.insert(path.clone()) {
                changed_files.push(path.clone());
            }
        }
    }
    let mut violations = Vec::new();
    for entry in entries {
        if !entry
            .status
            .chars()
            .next()
            .is_some_and(|kind| KNOWN_STATUS.contains(&kind))
        {
            violations.push(RuleViolation {
                path: entry.path.clone(),
                status: entry.status.clone(),
                rule: "unsupported_status".to_owned(),
                detail: "unknown diff status".to_owned(),
            });
        }
    }
    for entry in entries {
        for path in entry.touched() {
            if repo_path_protected(path, &setup.lockfiles) {
                violations.push(RuleViolation {
                    path: path.clone(),
                    status: entry.status.clone(),
                    rule: "lockfile".to_owned(),
                    detail: "lockfile changes always fail DIFF_GATE".to_owned(),
                });
            }
        }
    }
    for entry in entries {
        for path in entry.touched() {
            if repo_path_protected(path, &verification.protected_paths)
                && !repo_path_matches(path, allowed_protected_paths)
            {
                violations.push(RuleViolation {
                    path: path.clone(),
                    status: entry.status.clone(),
                    rule: "protected_path".to_owned(),
                    detail: "path is protected".to_owned(),
                });
            }
        }
    }
    for entry in entries {
        if entry
            .status
            .chars()
            .next()
            .is_some_and(|kind| EXISTING_FILE_STATUS.contains(&kind))
            && repo_path_protected(&entry.path, &verification.protected_existing_paths)
            && !repo_path_matches(&entry.path, allowed_protected_paths)
        {
            violations.push(RuleViolation {
                path: entry.path.clone(),
                status: entry.status.clone(),
                rule: "protected_existing_path".to_owned(),
                detail: "existing file is protected".to_owned(),
            });
        }
    }
    if !verification.protected_package_json_keys.is_empty() {
        for entry in entries {
            violations.extend(package_json_violations(
                entry,
                &verification.protected_package_json_keys,
                allowed_protected_paths,
                &read_file,
            ));
        }
    }
    DiffGateRules {
        changed_files,
        violations,
    }
}
