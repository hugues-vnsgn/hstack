use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;

use hstack_factory::gates::{
    Side, parse_failed_test_files, repo_path_matches, repo_path_protected, run_diff_gate_rules,
    run_tier1_commands,
};
use hstack_factory::git::{self, DiffEntry as GitDiffEntry};
use hstack_factory::pystr::repr;
use hstack_factory::types::{
    Argv, CommandResult, Ended, EnvTemplates, RepoPath, SetupConfig, VerificationConfig,
};
use serde_json::{Value, json};

mod support;

fn path_of(text: &str) -> PathBuf {
    PathBuf::from(text)
}

fn words_of(value: &Value) -> Result<Vec<String>, String> {
    let Some(items) = value.as_array() else {
        return Err("command is not a list".to_owned());
    };
    let mut words = Vec::with_capacity(items.len());
    for item in items {
        let Value::String(word) = item else {
            return Err("command word is not text".to_owned());
        };
        words.push(word.clone());
    }
    Ok(words)
}

fn argv_of(value: &Value) -> Result<Argv, String> {
    let words = words_of(value)?;
    Argv::try_from(words).map_err(|err| err.to_string())
}

fn string_list(args: &Value, key: &str) -> Result<Vec<String>, String> {
    let Some(items) = args.get(key).and_then(Value::as_array) else {
        return Err(format!("{key} is not a list"));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Value::String(text) = item else {
            return Err(format!("{key} holds non-text"));
        };
        out.push(text.clone());
    }
    Ok(out)
}

fn words_json(argv: &Argv) -> Value {
    Value::Array(
        argv.words()
            .iter()
            .map(|word| Value::String(word.clone()))
            .collect(),
    )
}

fn encode_entries(entries: &[GitDiffEntry]) -> Value {
    Value::Array(
        entries
            .iter()
            .map(|entry| {
                let mut row = vec![
                    Value::String(entry.status.clone()),
                    support::path_text_value(entry.path.as_bytes()),
                ];
                if let Some(new_path) = &entry.new_path {
                    row.push(support::path_text_value(new_path.as_bytes()));
                }
                Value::Array(row)
            })
            .collect(),
    )
}

#[derive(Clone)]
struct FileData {
    path: Vec<u8>,
    text: Vec<u8>,
    mode: String,
}

fn file_list(value: &Value) -> Result<Vec<FileData>, String> {
    let Some(items) = value.as_array() else {
        return Err("file list is not a list".to_owned());
    };
    let mut files = Vec::with_capacity(items.len());
    for item in items {
        let Some(record) = item.as_object() else {
            return Err("file record is not an object".to_owned());
        };
        let Some(path) = record.get("path") else {
            return Err("file record has no path".to_owned());
        };
        let Some(text) = record.get("text") else {
            return Err("file record has no text".to_owned());
        };
        let mode = match record.get("mode") {
            Some(Value::String(mode)) => mode.clone(),
            Some(Value::Null) | None => "100644".to_owned(),
            Some(_) => return Err("file mode is not text".to_owned()),
        };
        files.push(FileData {
            path: support::bytes_of(path),
            text: support::bytes_of(text),
            mode,
        });
    }
    Ok(files)
}

fn ascii_lower(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .map(|byte| match byte {
            b'A'..=b'Z' => byte + 32,
            _ => *byte,
        })
        .collect()
}

fn derive_entries(base: &[FileData], head: &[FileData]) -> Result<Vec<GitDiffEntry>, String> {
    let base_map: BTreeMap<&[u8], &FileData> = base
        .iter()
        .map(|file| (file.path.as_slice(), file))
        .collect();
    let head_map: BTreeMap<&[u8], &FileData> = head
        .iter()
        .map(|file| (file.path.as_slice(), file))
        .collect();
    let base_only: Vec<&FileData> = base
        .iter()
        .filter(|file| !head_map.contains_key(file.path.as_slice()))
        .collect();
    let head_only: Vec<&FileData> = head
        .iter()
        .filter(|file| !base_map.contains_key(file.path.as_slice()))
        .collect();
    for old in &base_only {
        for new in &head_only {
            if old.text == new.text {
                return support::wait("git::Git rename detection");
            }
        }
    }
    let mut lowered: HashMap<Vec<u8>, Vec<u8>> = HashMap::new();
    for file in base.iter().chain(head.iter()) {
        let lower = ascii_lower(&file.path);
        if let Some(previous) = lowered.insert(lower, file.path.clone())
            && previous != file.path
        {
            return support::wait("git::Git case-sensitive paths");
        }
    }
    let mut all_paths: Vec<Vec<u8>> = base
        .iter()
        .chain(head.iter())
        .map(|file| file.path.clone())
        .collect();
    all_paths.sort();
    all_paths.dedup();
    let mut entries = Vec::new();
    for path in all_paths {
        match (
            base_map.get(path.as_slice()).copied(),
            head_map.get(path.as_slice()).copied(),
        ) {
            (None, Some(_)) => entries.push(GitDiffEntry {
                status: "A".to_owned(),
                path: RepoPath::new(path),
                new_path: None,
            }),
            (Some(_), None) => entries.push(GitDiffEntry {
                status: "D".to_owned(),
                path: RepoPath::new(path),
                new_path: None,
            }),
            (Some(old), Some(new)) => {
                if old.text != new.text || old.mode != new.mode {
                    let status = if (old.mode == "120000") != (new.mode == "120000") {
                        "T"
                    } else {
                        "M"
                    };
                    entries.push(GitDiffEntry {
                        status: status.to_owned(),
                        path: RepoPath::new(path),
                        new_path: None,
                    });
                }
            }
            (None, None) => {}
        }
    }
    Ok(entries)
}

fn dispatch(call: &str, args: &Value) -> Result<Value, String> {
    match call {
        "path_matches" => {
            let path = RepoPath::new(support::arg_str(args, "path").as_bytes().to_vec());
            let patterns = string_list(args, "patterns")?;
            Ok(json!({
                "allowed": repo_path_matches(&path, &patterns),
                "protected": repo_path_protected(&path, &patterns),
            }))
        }
        "parse_name_status" => {
            let raw = support::bytes_of(support::arg(args, "raw"));
            let entries = git::parse_name_status(&raw).map_err(|err| err.to_string())?;
            Ok(encode_entries(&entries))
        }
        "failed_test_files" => {
            let output = support::arg_str(args, "output");
            let checkout = path_of(support::arg_str(args, "checkout"));
            let failed = parse_failed_test_files(output, &checkout);
            Ok(Value::Array(
                failed.into_iter().map(Value::String).collect(),
            ))
        }
        "diff_gate" => {
            let base = file_list(support::arg(args, "base"))?;
            let head = file_list(support::arg(args, "head"))?;
            let entries = match args.get("name_status") {
                Some(raw) => {
                    let bytes = support::bytes_of(raw);
                    git::parse_name_status(&bytes).map_err(|err| err.to_string())?
                }
                None => derive_entries(&base, &head)?,
            };
            let lockfiles = string_list(args, "lockfiles")?;
            let protected_paths = string_list(args, "protected_paths")?;
            let protected_existing_paths = string_list(args, "protected_existing_paths")?;
            let protected_package_json_keys = string_list(args, "protected_package_json_keys")?;
            let allowed_protected_paths = string_list(args, "allowed_protected_paths")?;
            let setup = SetupConfig {
                deps_cache_dir: PathBuf::from("deps"),
                lockfiles,
                install_commands: Vec::new(),
                cache_dirs: Vec::new(),
                env: EnvTemplates::default(),
            };
            let verification = VerificationConfig {
                tier1_commands: Vec::new(),
                protected_paths,
                protected_existing_paths,
                protected_package_json_keys,
                sandbox_allow: Vec::new(),
                format_commands: Vec::new(),
            };
            let base_map: HashMap<Vec<u8>, Vec<u8>> = base
                .iter()
                .map(|file| (file.path.clone(), file.text.clone()))
                .collect();
            let head_map: HashMap<Vec<u8>, Vec<u8>> = head
                .iter()
                .map(|file| (file.path.clone(), file.text.clone()))
                .collect();
            let reader = |side: Side, path: &RepoPath| -> Option<Vec<u8>> {
                match side {
                    Side::Base => base_map.get(path.as_bytes()).cloned(),
                    Side::Head => head_map.get(path.as_bytes()).cloned(),
                }
            };
            let result = run_diff_gate_rules(
                &entries,
                "$BASE",
                "$HEAD",
                &verification,
                &setup,
                &allowed_protected_paths,
                reader,
            );
            let violations: Vec<Value> = result
                .violations
                .iter()
                .map(|item| {
                    json!({
                        "path": item.path,
                        "status": item.status,
                        "rule": item.rule,
                        "detail": item.detail,
                    })
                })
                .collect();
            let changed_files: Vec<Value> = result
                .changed_files
                .iter()
                .map(|path| support::path_text_value(path.as_bytes()))
                .collect();
            Ok(json!({
                "passed": result.passed(),
                "changed_files": changed_files,
                "violations": violations,
            }))
        }
        "tier1" => {
            let checkout = path_of(support::arg_str(args, "checkout"));
            let commands_values = support::arg(args, "commands")
                .as_array()
                .ok_or_else(|| "commands is not a list".to_owned())?;
            let mut commands = Vec::with_capacity(commands_values.len());
            for command in commands_values {
                commands.push(argv_of(command)?);
            }
            let allowed_values = support::arg(args, "allowed_failures")
                .as_array()
                .ok_or_else(|| "allowed_failures is not a list".to_owned())?;
            let mut allowed = Vec::with_capacity(allowed_values.len());
            for command in allowed_values {
                allowed.push(argv_of(command)?);
            }
            let results_values = support::arg(args, "results")
                .as_array()
                .ok_or_else(|| "results is not a list".to_owned())?;
            let mut remaining: VecDeque<RawResult> = VecDeque::new();
            for result in results_values {
                let Some(record) = result.as_object() else {
                    return Err("result is not an object".to_owned());
                };
                let timed_out = record
                    .get("timed_out")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let exit_code = match record.get("exit_code") {
                    Some(Value::Null) | None => None,
                    Some(value) => Some(
                        value
                            .as_i64()
                            .ok_or_else(|| "exit_code is not an integer".to_owned())?
                            as i32,
                    ),
                };
                let stdout = result_text(record.get("stdout"))?;
                let stderr = result_text(record.get("stderr"))?;
                let duration_s = record
                    .get("duration_s")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "duration_s is not a number".to_owned())?;
                let end = if timed_out {
                    Ended::TimedOut
                } else {
                    let Some(code) = exit_code else {
                        return Err("a command has no exit code only when it timed out".to_owned());
                    };
                    Ended::Exited(code)
                };
                remaining.push_back(RawResult {
                    end,
                    stdout,
                    stderr,
                    duration_s,
                });
            }
            let mut ran: Vec<Argv> = Vec::new();
            let outcome = run_tier1_commands(&commands, &allowed, &checkout, |command| {
                ran.push(command.clone());
                let next = remaining
                    .pop_front()
                    .expect("the case supplies enough command results");
                Ok(CommandResult {
                    command: command.clone(),
                    end: next.end,
                    stdout: next.stdout,
                    stderr: next.stderr,
                    duration_s: next.duration_s,
                })
            })
            .map_err(|err| err.to_string())?;
            let ran_values: Vec<Value> = ran.iter().map(words_json).collect();
            Ok(json!({
                "ran": ran_values,
                "unused_results": remaining.len(),
                "passed": outcome.passed(),
                "rerun_files": outcome.rerun_files,
                "summary": outcome.summary,
                "allowed_failures": serde_json::to_value(&outcome.allowed_failures).map_err(|err| err.to_string())?,
                "commands": outcome.commands,
                "failed_commands": outcome.failed_commands,
            }))
        }
        other => Err(format!("unknown call {}", repr(other))),
    }
}

struct RawResult {
    end: Ended,
    stdout: String,
    stderr: String,
    duration_s: f64,
}

fn result_text(value: Option<&Value>) -> Result<String, String> {
    match value {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(text)) => Ok(text.clone()),
        Some(other) => {
            let bytes = support::bytes_of(other);
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        }
    }
}

fn parity_area(area: &str) {
    parity_area_with(area, &[], &[]);
}

fn parity_area_with(area: &str, allowed: &[&str], overrides: &[(&str, Value)]) {
    let (report, _lock) = support::run_area_with(area, allowed, overrides, &dispatch, &|_, _| None);
    eprintln!("{}", report.summary(area));
    report.assert_clean(area);
}

#[test]
fn path_patterns() {
    parity_area("path_patterns");
}

#[test]
fn name_status() {
    parity_area("name_status");
}

#[test]
fn failed_test_files() {
    parity_area_with(
        "failed_test_files",
        &[],
        &[
            (
                "edge-gradle-report-5",
                json!({"ok": ["core/build/test-results/test/TEST-a.xml"]}),
            ),
            (
                "edge-gradle-report-9",
                json!({"ok": ["core/build/test-results/test/TEST-a.xml"]}),
            ),
        ],
    );
}

#[test]
fn diff_gate() {
    parity_area_with(
        "diff_gate",
        &[],
        &[
            (
                "a-protected-file-name-that-is-not-utf8-blocks-the-diff-gate",
                json!({"ok": {
                    "passed": false,
                    "changed_files": [
                        {"$bytes": "Y29uZmlnL3Jhd/8udHh0"},
                        "src/app.txt",
                    ],
                    "violations": [{
                        "path": "config/raw\u{fffd}.txt",
                        "status": "D",
                        "rule": "protected_path",
                        "detail": "path is protected",
                    }],
                }}),
            ),
            (
                "edge-name-not-utf8",
                json!({"ok": {
                    "passed": false,
                    "changed_files": [
                        {"$bytes": "c3JjL/8udHM="},
                        {"$bytes": "dGVzdHMv/y50cw=="},
                    ],
                    "violations": [{
                        "path": "tests/\u{fffd}.ts",
                        "status": "A",
                        "rule": "protected_path",
                        "detail": "path is protected",
                    }],
                }}),
            ),
            (
                "edge-package-json-nan",
                json!({"ok": {
                    "passed": false,
                    "changed_files": ["package.json"],
                    "violations": [{
                        "path": "package.json",
                        "status": "M",
                        "rule": "protected_package_json_key",
                        "detail": "head blob is missing, invalid JSON, has duplicate keys, or is not a JSON object; failing closed",
                    }],
                }}),
            ),
            (
                "edge-package-json-equal-values-7",
                json!({"ok": {
                    "passed": false,
                    "changed_files": ["package.json"],
                    "violations": [{
                        "path": "package.json",
                        "status": "M",
                        "rule": "protected_package_json_key",
                        "detail": "base blob is missing, invalid JSON, has duplicate keys, or is not a JSON object; failing closed",
                    }],
                }}),
            ),
        ],
    );
}

#[test]
fn tier1_summary() {
    let skips = [(
        "edge-no-exit-code",
        "no real program has no exit code without timing out",
    )];
    let (report, _lock) =
        support::run_area_with_skips("tier1_summary", &[], &[], &skips, &dispatch, &is_wait);
        support::run_area_with_skips("tier1_summary", &[], &[], &skips, &dispatch, &|_, _| None);
    eprintln!("{}", report.summary("tier1_summary"));
    report.assert_clean("tier1_summary");
}
