use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use hstack_factory::gates::{
    parse_failed_test_files, repo_path_matches, repo_path_protected, run_diff_gate,
    run_tier1_commands,
};
use hstack_factory::git::{self, DiffEntry as GitDiffEntry, Mirror};
use hstack_factory::pystr::repr;
use hstack_factory::types::{
    Argv, AttemptRole, BudgetsConfig, CommandResult, CommitId, DriverName, DriversConfig,
    EffortLevel, Ended, EnvTemplates, HstackHome, RepoConfig, RepoPath, SetupConfig,
    TrustedAuthors, VerificationConfig, WorkerConfig,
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

fn system_git() -> PathBuf {
    let path = std::env::var_os("PATH").expect("PATH is set");
    std::env::split_paths(&path)
        .map(|directory| directory.join("git"))
        .find(|candidate| candidate.is_file())
        .expect("git is on PATH")
}

fn run_git(folder: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .current_dir(folder)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("git {args:?} could not start: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(output.stdout)
}

fn fast_import_stream(base: &[FileData], head: &[FileData]) -> Vec<u8> {
    let mut stream = Vec::new();
    for files in [base, head] {
        stream.extend_from_slice(
            b"commit refs/heads/main\ncommitter Robin <robin@example.invalid> 0 +0000\n",
        );
        let message = b"change";
        stream.extend_from_slice(format!("data {}\n", message.len()).as_bytes());
        stream.extend_from_slice(message);
        stream.push(b'\n');
        stream.extend_from_slice(b"deleteall\n");
        for file in files {
            let mode = if file.mode.is_empty() {
                "100644"
            } else {
                file.mode.as_str()
            };
            stream.extend_from_slice(format!("M {mode} inline \"").as_bytes());
            for byte in &file.path {
                stream.extend_from_slice(format!("\\{byte:03o}").as_bytes());
            }
            stream.extend_from_slice(b"\"\n");
            stream.extend_from_slice(format!("data {}\n", file.text.len()).as_bytes());
            stream.extend_from_slice(&file.text);
            stream.push(b'\n');
        }
    }
    stream
}

fn mirror_repo(toolchain: &Path) -> RepoConfig {
    let worker = |role, driver, model| {
        WorkerConfig::new(role, driver, model, EffortLevel::High).expect("a worker")
    };
    let drivers = DriversConfig::new(
        worker(AttemptRole::Builder, DriverName::Claude, "claude-opus-5-5"),
        worker(AttemptRole::Verifier, DriverName::Agy, "gemini-4-neon"),
        false,
        Vec::new(),
    )
    .expect("drivers");
    RepoConfig {
        repo_id: "demo-repo".parse().expect("a slug"),
        repo_path: PathBuf::from("/repo"),
        default_base_branch: "main".to_owned(),
        forge_account: "octo".to_owned(),
        toolchain_path: toolchain.to_owned(),
        tool_dirs: Vec::new(),
        drivers,
        budgets: BudgetsConfig::new(2, 30, 5.0, 600).expect("budgets"),
        setup: SetupConfig {
            deps_cache_dir: PathBuf::from("deps"),
            lockfiles: Vec::new(),
            install_commands: Vec::new(),
            cache_dirs: Vec::new(),
            env: EnvTemplates::default(),
        },
        verification: VerificationConfig {
            tier1_commands: Vec::new(),
            protected_paths: Vec::new(),
            test_paths: Vec::new(),
            protected_existing_paths: Vec::new(),
            protected_package_json_keys: Vec::new(),
            sandbox_allow: Vec::new(),
            format_commands: Vec::new(),
        },
        trusted_authors: TrustedAuthors::ForgeAccount,
        skills: None,
    }
}

fn fake_status_git(toolchain: &Path, raw: &[u8]) -> Result<(), String> {
    let raw_path = toolchain.join("name-status.raw");
    std::fs::write(&raw_path, raw).map_err(|error| format!("write raw status: {error}"))?;
    let shell = ["", "bin", "sh"].join("/");
    let real_git = system_git();
    let script = format!(
        "#!{shell}\nfor word in \"$@\"; do\n  if [ \"$word\" = \"diff\" ]; then\n    \
         cat '{}'\n    exit 0\n  fi\ndone\nexec '{}' \"$@\"\n",
        raw_path.display(),
        real_git.display()
    );
    let path = toolchain.join("git");
    std::fs::write(&path, script).map_err(|error| format!("write fake git: {error}"))?;
    let status = Command::new("chmod")
        .arg("0755")
        .arg(&path)
        .status()
        .map_err(|error| format!("chmod fake git: {error}"))?;
    if !status.success() {
        return Err("chmod fake git failed".to_owned());
    }
    Ok(())
}

fn make_mirror(
    folder: &Path,
    base: &[FileData],
    head: &[FileData],
    name_status: Option<&[u8]>,
) -> Result<(Mirror, CommitId, CommitId), String> {
    let toolchain = folder.join("toolchain");
    std::fs::create_dir_all(&toolchain).map_err(|error| format!("toolchain folder: {error}"))?;
    if let Some(raw) = name_status {
        fake_status_git(&toolchain, raw)?;
    }
    let home = HstackHome::new(folder.join("home"));
    let repo = mirror_repo(&toolchain);
    let mirror_path = home.mirror(&repo.repo_id);
    if let Some(parent) = mirror_path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("mirror parent: {error}"))?;
    }
    let status = Command::new("git")
        .current_dir(folder)
        .args(["init", "-q", "--bare"])
        .arg(&mirror_path)
        .status()
        .map_err(|error| format!("git init: {error}"))?;
    if !status.success() {
        return Err("git init failed".to_owned());
    }
    let stream = fast_import_stream(base, head);
    let mut child = Command::new("git")
        .current_dir(&mirror_path)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("git fast-import: {error}"))?;
    child
        .stdin
        .take()
        .expect("fast-import stdin")
        .write_all(&stream)
        .map_err(|error| format!("write fast-import: {error}"))?;
    let output = child
        .wait_with_output()
        .map_err(|error| format!("wait fast-import: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git fast-import failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let found = run_git(&mirror_path, &["rev-parse", "main~1", "main"])?;
    let text = String::from_utf8(found).map_err(|error| format!("rev-parse text: {error}"))?;
    let mut lines = text.split_whitespace();
    let base = lines
        .next()
        .ok_or("no base commit")?
        .parse::<CommitId>()
        .map_err(|error| format!("base commit: {error}"))?;
    let head = lines
        .next()
        .ok_or("no head commit")?
        .parse::<CommitId>()
        .map_err(|error| format!("head commit: {error}"))?;
    Ok((Mirror::at(&home, &repo), base, head))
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
            let base_files = file_list(support::arg(args, "base"))?;
            let head_files = file_list(support::arg(args, "head"))?;
            let name_status = args.get("name_status").map(support::bytes_of);
            let scratch = std::env::var_os("CARGO_TARGET_TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../target")
                        .join("parity-tmp")
                });
            std::fs::create_dir_all(&scratch)
                .map_err(|error| format!("scratch folder: {error}"))?;
            let folder = tempfile::Builder::new()
                .prefix("hstack-gates-")
                .tempdir_in(&scratch)
                .map_err(|error| format!("temp folder: {error}"))?;
            let (mirror, base, head) = make_mirror(
                folder.path(),
                &base_files,
                &head_files,
                name_status.as_deref(),
            )?;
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
                test_paths: Vec::new(),
                protected_existing_paths,
                protected_package_json_keys,
                sandbox_allow: Vec::new(),
                format_commands: Vec::new(),
            };
            let result = run_diff_gate(
                &mirror,
                &base,
                &head,
                &verification,
                &setup,
                &allowed_protected_paths,
                None,
            )
            .map_err(|error| error.to_string())?;
            let violations: Vec<Value> = result
                .violations
                .iter()
                .map(|item| {
                    json!({
                        "path": item.path,
                        "status": item.status,
                        "rule": item.rule,
                        "detail": item
                            .detail
                            .replace(base.as_str(), "$BASE")
                            .replace(head.as_str(), "$HEAD"),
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

/// The answers come from a Mac, where `A` and `a` name one file. Two cases have both names.
fn tells_case_apart() -> bool {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    !package.join("SRC").exists()
}

#[test]
fn failed_test_files() {
    let reports = |names: &[&str]| {
        let paths = names.iter();
        let paths = paths.map(|name| format!("core/build/test-results/test/TEST-{name}.xml"));
        json!({"ok": paths.collect::<Vec<_>>()})
    };
    let mut overrides = vec![
        ("edge-gradle-report-5", reports(&["a"])),
        ("edge-gradle-report-9", reports(&["a"])),
    ];
    if tells_case_apart() {
        overrides.push(("edge-gradle-order", reports(&["B", "_", "a", "b"])));
    }
    parity_area_with("failed_test_files", &[], &overrides);
}

#[test]
fn diff_gate() {
    let mut overrides = vec![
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
    ];
    if tells_case_apart() {
        overrides.push((
            "edge-lockfile-in-another-case",
            json!({"ok": {
                "passed": false,
                "changed_files": ["Package-Lock.json"],
                "violations": [{
                    "path": "Package-Lock.json",
                    "status": "A",
                    "rule": "lockfile",
                    "detail": "lockfile changes always fail DIFF_GATE",
                }],
            }}),
        ));
    }
    parity_area_with("diff_gate", &[], &overrides);
}

#[test]
fn tier1_summary() {
    let skips = [(
        "edge-no-exit-code",
        "no real program has no exit code without timing out",
    )];
    let (report, _lock) =
        support::run_area_with_skips("tier1_summary", &[], &[], &skips, &dispatch, &|_, _| None);
    eprintln!("{}", report.summary("tier1_summary"));
    report.assert_clean("tier1_summary");
}
