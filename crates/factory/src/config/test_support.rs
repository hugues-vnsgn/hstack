use std::path::{Path, PathBuf};
use std::sync::{MutexGuard, PoisonError};

use tempfile::TempDir;

pub(crate) const RFC_REPO_TOML: &str = r#"repo_id = "jev-ios-bridge"
repo_path = "/Users/hugues_mini/Codes/AgentTools/jev-ios-bridge"
default_base_branch = "main"          # Owner to confirm: main vs. active release branch
forge_account = "hugues-vnsgn"        # CP injects GH_TOKEN from `gh auth token --user <account>`
toolchain_path = "/opt/homebrew/bin"  # Prepended to PATH in env allowlist

[drivers]
builder_driver = "claude"
builder_model = "claude-opus-5-5"
builder_effort = "high"
verifier_driver = "agy"
verifier_model = "gemini-4-neon"
verifier_effort = "high"

[budgets]
max_fix_rounds = 2
max_builder_turns = 30
max_builder_budget_usd = 5.00
max_worker_timeout_s = 600

[setup]
# Runs ONLY on base_sha; head_sha lockfile changes always fail DIFF_GATE
deps_cache_dir = "/Users/hugues_mini/.hstack/deps-cache/jev-ios-bridge"
lockfiles = [
  "package-lock.json",
  ".scratch/appium-mcp-migration/candidate-stack/package-lock.json",
  "stack/package-lock.json",
]
install_commands = [
  ["npm", "ci", "--prefer-offline"],
  ["npm", "ci", "--prefer-offline", "--prefix", ".scratch/appium-mcp-migration/candidate-stack"],
  ["npm", "ci", "--prefer-offline", "--prefix", "stack"],
]

[verification]
tier1_commands = [
  ["npm", "run", "typecheck"],
  ["npm", "test"],
]
protected_paths = [
  "package-lock.json",
  ".scratch/appium-mcp-migration/candidate-stack/package-lock.json",
  "stack/package-lock.json",
  ".gitattributes",
  "tsconfig.json",
  "tsconfig.build.json",
  ".github/**",
  "scripts/**",
]
protected_existing_paths = ["tests/**"]
protected_package_json_keys = ["scripts"]
sandbox_allow = ["localhost", "tmpdir_unix_sockets", "private_tmp_write", "bin_ps_no_sandbox"]
"#;

pub(crate) fn lock_env() -> MutexGuard<'static, ()> {
    crate::config::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn temp_root() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("create temp directory");
    let root = std::fs::canonicalize(dir.path()).expect("canonicalize temp directory");
    (dir, root)
}

pub(crate) fn write_file(root: &Path, name: &str, text: &str) -> PathBuf {
    let path = root.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent directory");
    }
    std::fs::write(&path, text).expect("write test file");
    path
}

pub(crate) fn make_dir(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    std::fs::create_dir_all(&path).expect("create test directory");
    path
}

pub(crate) fn set_env(key: &str, value: &str) {
    // SAFETY: config tests that touch the environment hold TEST_ENV_LOCK.
    unsafe {
        std::env::set_var(key, value);
    }
}

pub(crate) fn remove_env(key: &str) {
    // SAFETY: config tests that touch the environment hold TEST_ENV_LOCK.
    unsafe {
        std::env::remove_var(key);
    }
}

pub(crate) struct EnvGuard {
    saved: Vec<(String, Option<std::ffi::OsString>)>,
}

impl EnvGuard {
    pub(crate) fn new() -> Self {
        Self { saved: Vec::new() }
    }

    fn save(&mut self, key: &str) {
        if !self.saved.iter().any(|(name, _)| name == key) {
            self.saved.push((key.to_string(), std::env::var_os(key)));
        }
    }

    pub(crate) fn set(&mut self, key: &str, value: &str) {
        self.save(key);
        set_env(key, value);
    }

    pub(crate) fn remove(&mut self, key: &str) {
        self.save(key);
        remove_env(key);
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in &self.saved {
            match value {
                Some(value) => {
                    // SAFETY: env tests run one at a time under TEST_ENV_LOCK.
                    unsafe {
                        std::env::set_var(key, value);
                    }
                }
                None => {
                    // SAFETY: env tests run one at a time under TEST_ENV_LOCK.
                    unsafe {
                        std::env::remove_var(key);
                    }
                }
            }
        }
    }
}

pub(crate) fn toml_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

pub(crate) fn toml_strings(values: &[String]) -> String {
    let parts: Vec<String> = values.iter().map(|value| toml_string(value)).collect();
    format!("[{}]", parts.join(", "))
}

fn assignment_line(lines: &[&str], key: &str) -> Option<(usize, usize)> {
    let prefix = format!("{key} = ");
    let start = lines.iter().position(|line| line.starts_with(&prefix))?;
    let content = lines[start].strip_suffix('\n').unwrap_or(lines[start]);
    if content.ends_with('[') {
        let mut end = start;
        while end + 1 < lines.len() {
            end += 1;
            let next = lines[end].strip_suffix('\n').unwrap_or(lines[end]);
            if next == "]" {
                return Some((start, end));
            }
        }
        return Some((start, lines.len() - 1));
    }
    Some((start, start))
}

pub(crate) fn replace_line(text: &str, key: &str, line: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (start, end) = assignment_line(&lines, key).unwrap_or_else(|| panic!("missing key {key}"));
    let mut out = lines[..start].concat();
    out.push_str(line);
    if lines[end].ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&lines[end + 1..].concat());
    out
}

pub(crate) fn drop_line(text: &str, key: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (start, end) = assignment_line(&lines, key).unwrap_or_else(|| panic!("missing key {key}"));
    let mut out = lines[..start].concat();
    out.push_str(&lines[end + 1..].concat());
    out
}

pub(crate) fn without_table(text: &str, table: &str) -> String {
    let header = format!("[{table}]");
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let start = lines
        .iter()
        .position(|line| line.strip_suffix('\n').unwrap_or(line) == header)
        .unwrap_or_else(|| panic!("missing table {table}"));
    let mut end = start + 1;
    while end < lines.len() {
        let content = lines[end].strip_suffix('\n').unwrap_or(lines[end]);
        if content.is_empty() {
            break;
        }
        end += 1;
    }
    let mut out = lines[..start].concat();
    out.push_str(&lines[end..].concat());
    out
}

#[cfg(unix)]
pub(crate) fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
pub(crate) fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}
