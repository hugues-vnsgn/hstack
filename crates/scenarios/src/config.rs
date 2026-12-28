//! The repo config and the work item spec that a scenario starts from.

use serde_json::{Map, Value, json};

pub(crate) fn usual_config(owner: &str, toolchain: &str, home: &str) -> Value {
    json!({
        "repo_id": "widgets",
        "repo_path": owner,
        "default_base_branch": "main",
        "forge_account": "octo",
        "toolchain_path": toolchain,
        "drivers": {
            "builder_driver": "claude",
            "builder_model": "claude-opus-5-6",
            "builder_effort": "high",
            "verifier_driver": "agy",
            "verifier_model": "gemini-4-neon",
            "verifier_effort": "high",
        },
        "budgets": {
            "max_fix_rounds": 2,
            "max_builder_turns": 30,
            "max_builder_budget_usd": 5.0,
            "max_worker_timeout_s": 120,
        },
        "setup": {
            "deps_cache_dir": format!("{home}/deps-cache/widgets"),
            "lockfiles": ["package-lock.json"],
            "install_commands": [["widget", "install"]],
        },
        "verification": {
            "tier1_commands": [["widget", "check"], ["widget", "lint"]],
            "protected_paths": ["config/**"],
            "protected_existing_paths": ["tests/**"],
            "protected_package_json_keys": ["scripts"],
            "sandbox_allow": [],
        },
    })
}

/// Write a config as TOML. A null value leaves the key out.
pub(crate) fn toml(config: &Value) -> String {
    let empty = Map::new();
    let (tables, plain): (Vec<_>, Vec<_>) = config
        .as_object()
        .unwrap_or(&empty)
        .iter()
        .filter(|(_, value)| !value.is_null())
        .partition(|(_, value)| value.is_object());
    let mut text = String::new();
    for (key, value) in plain {
        text += &format!("{key} = {}\n", inline(value));
    }
    for (key, table) in tables {
        text += &format!("\n[{key}]\n");
        for (key, value) in table.as_object().unwrap_or(&empty) {
            if !value.is_null() {
                text += &format!("{key} = {}\n", inline(value));
            }
        }
    }
    text
}

fn inline(value: &Value) -> String {
    match value {
        Value::Object(table) => {
            let items: Vec<String> = table
                .iter()
                .map(|(key, value)| format!("{key} = {}", inline(value)))
                .collect();
            format!("{{ {} }}", items.join(", "))
        }
        Value::Array(items) => {
            format!(
                "[{}]",
                items.iter().map(inline).collect::<Vec<_>>().join(", ")
            )
        }
        plain => plain.to_string(),
    }
}

/// A work item spec. `front` holds the lines between `title` and the body.
#[derive(Debug, Clone)]
pub struct Spec {
    pub id: String,
    pub repo: String,
    pub title: String,
    pub front: Vec<String>,
    pub body: String,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            id: "wi-1".into(),
            repo: "widgets".into(),
            title: "Greet the whole world".into(),
            front: vec!["base_branch: main".into()],
            body: "\n## Problem\n\nThe greeting in src/app.txt is too short.\nUsers expect the \
                   whole world to be greeted.\n\n## Acceptance Criteria\n\n- [ ] src/app.txt says \
                   hello world.\n"
                .into(),
        }
    }
}

impl Spec {
    /// The usual spec with one more line of front matter.
    pub fn with(line: &str) -> Self {
        let mut spec = Self::default();
        spec.front.push(line.into());
        spec
    }

    pub(crate) fn text(&self) -> String {
        let front: String = self.front.iter().map(|line| format!("{line}\n")).collect();
        format!(
            "---\nid: {}\nrepo: {}\ntitle: {}\n{front}---\n{}",
            self.id, self.repo, self.title, self.body
        )
    }
}

/// The `holdout.toml` of a hidden set with one file that `widget expect` compares.
pub fn holdout_manifest(file: &str) -> String {
    format!("files = [\"{file}\"]\ncommands = [[\"widget\", \"expect\", \"{file}\"]]\n")
}
