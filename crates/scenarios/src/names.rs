//! Puts a fixed name in the place of what differs from one start to the next: paths, run ids,
//! commits, times and process numbers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Result;
use regex::{Captures, Regex};
use serde_json::{Map, Value, json};

use crate::world::{Run, World};

const LONG_LINE: usize = 160;
const SHOWN: usize = 70;

/// Text that Python's own libraries word, and that another program words in its own way.
const LIBRARY_WORDING: [&str; 8] = [
    r"(invalid (?:TOML|holdout\.toml): ).*",
    r"(cannot read (?:spec|repo config): ).*",
    r"((?:spec|title|body) is not (?:valid )?UTF-8: ).*",
    r"(corrupt JSON: ).*",
    r"(invalid command '.*': ).*",
    r"(cannot start gh [a-z ]+: ).*",
    r"(agy usage unreadable: ).*",
    r"(\.git: cannot (?:open|read)).*",
];

/// The commits that the snapshot names, in the order that it met them.
///
/// hStack can save the same edits two times. The two commits are one commit if git made them in the
/// same second, so commits that differ only in their time share a name.
struct Commits {
    world: Git,
    names: HashMap<String, String>,
    shown: Vec<Value>,
}

/// Where to ask for a commit.
struct Git {
    program: PathBuf,
    repository: PathBuf,
}

impl Git {
    fn ask(&self, args: &[&str]) -> Option<String> {
        let done = Command::new(&self.program)
            .arg("-C")
            .arg(&self.repository)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .ok()?;
        done.status
            .success()
            .then(|| String::from_utf8_lossy(&done.stdout).trim_end().to_owned())
    }
}

impl Commits {
    fn new(world: &World) -> Self {
        let mirror = world.mirror();
        let repository = if mirror.is_dir() {
            mirror
        } else {
            world.origin()
        };
        let program = world.git_program().to_path_buf();
        Self {
            world: Git {
                program,
                repository,
            },
            names: HashMap::new(),
            shown: Vec::new(),
        }
    }

    fn name(&mut self, sha: &str) -> String {
        if let Some(name) = self.names.get(sha) {
            return name.clone();
        }
        let shown = self.about(sha);
        let same = self
            .shown
            .iter()
            .position(|known| *known == shown && !shown.is_null());
        let at = same.unwrap_or_else(|| {
            self.shown.push(shown);
            self.shown.len() - 1
        });
        let name = format!("<commit-{}>", at + 1);
        self.names.insert(sha.to_owned(), name.clone());
        name
    }

    fn about(&mut self, sha: &str) -> Value {
        let format = "--format=%T%n%P%n%an <%ae>%n%cn <%ce>%n%B";
        let Some(about) = self.world.ask(&["show", "-s", format, sha]) else {
            return Value::Null;
        };
        let tree = [
            "diff-tree",
            "--root",
            "-r",
            "--no-commit-id",
            "--name-status",
            sha,
        ];
        let changes = self.world.ask(&tree).unwrap_or_default();
        let mut parts = about.splitn(5, '\n');
        let mut next = || parts.next().unwrap_or_default().to_owned();
        let (tree, parents) = (next(), next());
        let parents: Vec<String> = parents
            .split(' ')
            .filter(|sha| !sha.is_empty())
            .map(|parent| self.name(parent))
            .collect();
        json!({"tree": tree, "parents": parents, "author": next(), "committer": next(),
            "message": next(), "changes": changes.lines().collect::<Vec<_>>()})
    }
}

pub(crate) struct Names {
    paths: Vec<(String, &'static str)>,
    runs: Vec<String>,
    commits: Commits,
    patterns: Vec<(Regex, &'static str)>,
    commit: Regex,
    /// The version and the checksum of the rules, as `status` shows them.
    stamp: Regex,
    full_text: bool,
}

impl Names {
    pub(crate) fn new(world: &World, runs: &[Run]) -> Result<Self> {
        let path = |path: &Path| path.to_string_lossy().into_owned();
        let mut patterns = vec![
            (Regex::new(r"<tmp>/[\w./+-]*[\w+-]")?, "<tmp>/..."),
            (
                Regex::new(r"<home>/hstack-holdout-[\w./-]*\w")?,
                "<home>/hstack-holdout-...",
            ),
            (Regex::new(r"/\.work-\w+")?, "/.work-..."),
            (
                Regex::new(r"\d{4}-\d\d-\d\d[T ]\d\d:\d\d:\d\d(?:\.\d+)?(?:\+00:00|Z)")?,
                "<time>",
            ),
            (Regex::new(r"\b(in|within) \d+\.\d+s\b")?, "$1 <seconds>"),
            (
                Regex::new(r"\b(live|stale)( +\d+ \w+ +)\d+s *")?,
                "$1$2<seconds> ",
            ),
            (Regex::new(r"\bprocess group \d+")?, "process group <pid>"),
            (
                Regex::new(r"(?m)^(PASS|FAIL)  sandbox(?:_exec)? .*$")?,
                "$1  <cage-check>",
            ),
            (Regex::new(r"got '<user>/\.ssh'")?, "got '<user>/.SSH'"),
        ];
        for wording in LIBRARY_WORDING {
            patterns.push((Regex::new(wording)?, "$1<detail>"));
        }
        Ok(Self {
            // The longest path comes first, because each one lies in the last.
            paths: vec![
                (path(&world.home()), "<home>"),
                (path(&world.user_home()), "<user>"),
                (path(&world.tmp()), "<tmp>"),
                (path(world.root()), "<root>"),
            ],
            runs: runs.iter().map(|run| run.id.clone()).collect(),
            commits: Commits::new(world),
            patterns,
            commit: Regex::new(r"\b[0-9a-f]{40}\b")?,
            stamp: Regex::new(r"hStack [0-9A-Za-z.+-]+ \(([0-9a-f]{12})\)")?,
            full_text: world.full_text,
        })
    }

    pub(crate) fn text(&mut self, text: &str) -> String {
        let mut text = text.to_owned();
        for (path, name) in &self.paths {
            text = text.replace(path, name);
        }
        for (at, run) in self.runs.iter().enumerate() {
            text = text.replace(run, &format!("<run-{}>", at + 1));
            if let Some(short) = run.get(..8).filter(|_| run.len() == 32) {
                text = text.replace(short, &format!("<run-{}:8>", at + 1));
            }
        }
        for (pattern, name) in &self.patterns {
            text = pattern.replace_all(&text, *name).into_owned();
        }
        let text = self.stamp.replace_all(&text, |found: &Captures| {
            let checksum = if is_checksum(&found[1]) {
                "<checksum>"
            } else {
                &found[1]
            };
            format!("hStack <version> ({checksum})")
        });
        let commits = &mut self.commits;
        let text = self
            .commit
            .replace_all(&text, |found: &Captures| commits.name(&found[0]));
        if self.full_text || text.chars().count() <= LONG_LINE {
            return text.into_owned();
        }
        let shown: String = text.chars().take(SHOWN).collect();
        format!("{shown}...#{:016x}", fnv(text.as_bytes()))
    }

    /// What the named commits hold.
    pub(crate) fn commits(&mut self) -> Vec<Value> {
        let mut shown = self.commits.shown.clone();
        for commit in shown.iter_mut().filter(|commit| !commit.is_null()) {
            commit["message"] = self.value(&commit["message"]);
        }
        shown
    }

    /// Stand in for a JSON text that other scenarios show whole.
    pub(crate) fn hash(&mut self, text: &str) -> String {
        let value: Value = serde_json::from_str(text).unwrap_or_default();
        format!(
            "<json>#{:016x}",
            fnv(self.value(&value).to_string().as_bytes())
        )
    }

    /// Name JSON, or lines of it, or a text that only claims to be JSON.
    pub(crate) fn json(&mut self, text: &str) -> Value {
        if let Ok(value) = serde_json::from_str(text) {
            return self.value(&value);
        }
        let mut line = |line: &str| match serde_json::from_str(line) {
            Ok(value) => self.value(&value),
            Err(_) => json!(self.text(line)),
        };
        text.lines().map(&mut line).collect()
    }

    /// Name a text. One with several lines becomes a list of lines.
    pub(crate) fn lines(&mut self, text: &str) -> Value {
        match text.strip_suffix('\n').unwrap_or(text) {
            one if !one.contains('\n') => json!(self.text(one)),
            many => many
                .split('\n')
                .map(|line| json!(self.text(line)))
                .collect(),
        }
    }

    pub(crate) fn value(&mut self, value: &Value) -> Value {
        match value {
            Value::String(text) => self.lines(text),
            Value::Array(items) => items.iter().map(|item| self.value(item)).collect(),
            Value::Object(fields) => {
                let mut named = Map::new();
                // The names depend on the order of the fields, and another crate can switch on the
                // feature of `serde_json` that keeps fields in the order of the text.
                let mut fields: Vec<_> = fields.iter().collect();
                fields.sort_by_key(|(key, _)| *key);
                for (key, value) in fields {
                    let measured =
                        matches!(key.as_str(), "duration_s" | "age_s" | "pid" | "started");
                    let value = match key.as_str() {
                        _ if measured && value.is_number() => json!("<number>"),
                        // Both change with each release, and the second with each rule.
                        "hstack_version" if value.is_string() => json!("<version>"),
                        "rules_sha256" if value.as_str().is_some_and(is_checksum) => {
                            json!("<checksum>")
                        }
                        _ => self.value(value),
                    };
                    named.insert(self.text(key), value);
                }
                Value::Object(named)
            }
            plain => plain.clone(),
        }
    }
}

/// Whether the text can be the checksum of the rules. Zeroes stand for no checksum.
fn is_checksum(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|byte| byte.is_ascii_hexdigit())
        && text.bytes().any(|byte| byte != b'0')
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeroes_are_no_checksum() {
        assert!(is_checksum(&"0a".repeat(32)));
        for text in [
            String::new(),
            "0".repeat(12),
            "0".repeat(64),
            "xyz".to_owned(),
        ] {
            assert!(!is_checksum(&text), "{text}");
        }
    }
}
