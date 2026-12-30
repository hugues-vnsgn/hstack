//! The answers of hStack 0.3.1 for `gh`, issues and specs, with a stand-in `gh`.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hstack_factory::config::hstack_home;
use hstack_factory::forge::ingest::{IngestError, render_spec, write_spec};
use hstack_factory::forge::{self, Forge};
use hstack_factory::os::user;
use hstack_factory::pystr::repr;
use hstack_factory::scratch::Scratch;
use hstack_factory::text::private_paths::PathHider;
use hstack_factory::text::redact::redact_secrets;
use hstack_factory::types::{
    AttemptRole, BudgetsConfig, CommitId, DriverName, DriversConfig, EffortLevel, EnvTemplates,
    ForgeToken, GitHubIssue, GithubLogin, GithubRepo, HstackHome, PendingAction, PrDraft,
    PullRequest, RepoConfig, RunId, RunRecord, RunState, SetupConfig, Slug, Timestamp,
    TrustedAuthors, Vendor, VerificationConfig, WorkerConfig,
};
use serde_json::{Map, Value, json};

mod support;

const GH_SCRIPT: &str = r#"here=${0%/*}
n=$(cat "$here/counter" 2>NULL || echo 0)
printf '%s' "$((n + 1))" > "$here/counter"
pwd -P > "$here/cwd.$n"
if [ "${GH_TOKEN+x}" = x ]; then
  printf '%s' "$GH_TOKEN" > "$here/token.$n"
fi
env > "$here/env.$n"
: > "$here/args.$n"
for arg in "$@"; do
  case "$arg" in
    --body-file=*)
      bodypath=${arg#--body-file=}
      cat "$bodypath" > "$here/body.$n"
      : > "$here/hasbody.$n"
      printf '%s\0' "--body-file=\$SCRATCH/${bodypath##*/}" >> "$here/args.$n"
      ;;
    *)
      printf '%s\0' "$arg" >> "$here/args.$n"
      ;;
  esac
done
if [ -f "$here/timed_out.$n" ]; then
  sleep 60
fi
cat "$here/stdout.$n" 2>NULL
cat "$here/stderr.$n" >&2
code=$(cat "$here/exit.$n" 2>NULL)
if [ -z "$code" ]; then code=0; fi
exit "$code"
"#;

struct StandIn {
    folder: tempfile::TempDir,
}

impl StandIn {
    fn new(answers: &[Value]) -> Result<Self, String> {
        let folder = tempfile::tempdir().map_err(|error| format!("temp folder: {error}"))?;
        let root = folder.path();
        let shell = ["", "bin", "sh"].join("/");
        let null_device = format!("/{}", ["dev", "null"].join("/"));
        let script = format!("#!{shell}\n{}", GH_SCRIPT.replace("NULL", &null_device));
        fs::write(root.join("gh"), script).map_err(|error| format!("write gh: {error}"))?;
        let made = Command::new("chmod")
            .arg("+x")
            .arg(root.join("gh"))
            .status()
            .map_err(|error| format!("chmod gh: {error}"))?;
        if !made.success() {
            return Err("chmod gh failed".to_owned());
        }
        let part = |answer: &Value, name: &str| -> Vec<u8> {
            match answer.get(name) {
                Some(value) if !value.is_null() => support::bytes_of(value),
                _ => Vec::new(),
            }
        };
        for (index, answer) in answers.iter().enumerate() {
            let code = answer.get("exit").and_then(Value::as_i64).unwrap_or(0);
            for (name, data) in [
                ("stdout", part(answer, "stdout")),
                ("stderr", part(answer, "stderr")),
                ("exit", code.to_string().into_bytes()),
            ] {
                fs::write(root.join(format!("{name}.{index}")), data)
                    .map_err(|error| format!("write answer: {error}"))?;
            }
            if answer
                .get("timed_out")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                fs::write(root.join(format!("timed_out.{index}")), b"1")
                    .map_err(|error| format!("write timeout: {error}"))?;
            }
        }
        Ok(Self { folder })
    }

    fn path(&self) -> &Path {
        self.folder.path()
    }

    fn calls(&self) -> Result<Vec<RecordedCall>, String> {
        let root = self.path();
        let mut calls = Vec::new();
        let mut index = 0usize;
        loop {
            let args_file = root.join(format!("args.{index}"));
            if !args_file.exists() {
                break;
            }
            let raw = fs::read(&args_file).map_err(|error| format!("read args: {error}"))?;
            let mut args = Vec::new();
            let mut start = 0usize;
            for (at, byte) in raw.iter().enumerate() {
                if *byte == 0 {
                    args.push(String::from_utf8_lossy(&raw[start..at]).into_owned());
                    start = at + 1;
                }
            }
            if start < raw.len() {
                args.push(String::from_utf8_lossy(&raw[start..]).into_owned());
            }
            let token_file = root.join(format!("token.{index}"));
            let token = if token_file.exists() {
                let raw = fs::read(&token_file).map_err(|error| format!("read token: {error}"))?;
                Some(String::from_utf8_lossy(&raw).into_owned())
            } else {
                None
            };
            let cwd = fs::read_to_string(root.join(format!("cwd.{index}")))
                .map_err(|error| format!("read cwd: {error}"))?
                .trim_end_matches('\n')
                .to_owned();
            let env = read_env(&root.join(format!("env.{index}")))?;
            let mut call = Map::new();
            call.insert(
                "args".to_owned(),
                Value::Array(args.iter().cloned().map(Value::String).collect()),
            );
            call.insert(
                "token".to_owned(),
                token.clone().map_or(Value::Null, Value::String),
            );
            if root.join(format!("hasbody.{index}")).exists() {
                let body = fs::read(root.join(format!("body.{index}")))
                    .map_err(|error| format!("read body: {error}"))?;
                let body =
                    String::from_utf8(body).map_err(|_| "the body file is not UTF-8".to_owned())?;
                call.insert("body".to_owned(), Value::String(body));
            }
            calls.push(RecordedCall {
                normalized: Value::Object(call),
                args,
                token,
                cwd,
                env,
                toolchain: root.to_owned(),
            });
            index += 1;
        }
        Ok(calls)
    }
}

struct RecordedCall {
    normalized: Value,
    args: Vec<String>,
    token: Option<String>,
    cwd: String,
    env: BTreeMap<String, String>,
    toolchain: PathBuf,
}

fn read_env(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("read env: {error}"))?;
    let mut env = BTreeMap::new();
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if matches!(name, "PWD" | "SHLVL" | "_" | "OLDPWD") {
            continue;
        }
        env.insert(name.to_owned(), value.to_owned());
    }
    Ok(env)
}

fn system_folders() -> Vec<PathBuf> {
    let parts = [
        &["opt", "homebrew", "bin"][..],
        &["usr", "local", "bin"],
        &["usr", "bin"],
        &["bin"],
        &["usr", "sbin"],
        &["sbin"],
    ];
    parts
        .iter()
        .map(|parts| PathBuf::from(format!("/{}", parts.join("/"))))
        .collect()
}

fn expected_env(toolchain: &Path, token: Option<&str>) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    let mut keys = vec!["HOME", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL"];
    if token.is_none() {
        keys.extend(["XDG_CONFIG_HOME", "GH_CONFIG_DIR"]);
    }
    for key in keys {
        if let Ok(value) = std::env::var(key) {
            env.insert(key.to_owned(), value);
        }
    }
    let home = user::home().expect("a home folder");
    let mut dirs = vec![toolchain.to_owned(), home.join(".local").join("bin")];
    dirs.extend(system_folders());
    let mut folders: Vec<String> = Vec::new();
    for dir in dirs {
        let text = dir.to_string_lossy().into_owned();
        if !folders.contains(&text) {
            folders.push(text);
        }
    }
    env.insert("PATH".to_owned(), folders.join(":"));
    for key in ["GH_PROMPT_DISABLED", "GH_NO_UPDATE_NOTIFIER", "NO_COLOR"] {
        env.insert(key.to_owned(), "1".to_owned());
    }
    if let Some(token) = token {
        env.insert("GH_TOKEN".to_owned(), token.to_owned());
    }
    env
}

fn check_metadata(call: &RecordedCall) -> Result<(), String> {
    let expected = expected_env(&call.toolchain, call.token.as_deref());
    if call.env != expected {
        return Err(format!(
            "the variables of gh differ:\nexpected {:?}\nactual   {:?}",
            expected, call.env
        ));
    }
    let is_token_read = call.args.first().is_some_and(|arg| arg == "auth");
    let cwd = PathBuf::from(&call.cwd);
    if is_token_read {
        let current = std::env::current_dir()
            .and_then(fs::canonicalize)
            .map_err(|error| format!("current folder: {error}"))?;
        let recorded = fs::canonicalize(&cwd).unwrap_or(cwd);
        if recorded != current {
            return Err(format!(
                "the token read ran in {} instead of {}",
                recorded.display(),
                current.display()
            ));
        }
    } else {
        let prefix = match call.args.as_slice() {
            [first, second, ..] if first == "pr" && second == "create" => "hstack-pr-",
            _ => "hstack-gh-",
        };
        let leaf = cwd
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if !leaf.starts_with(prefix) {
            return Err(format!(
                "gh ran in {} instead of a {prefix} folder",
                cwd.display()
            ));
        }
    }
    Ok(())
}

fn check_calls(expected: &[Value], calls: &[RecordedCall]) -> Result<(), String> {
    if expected.len() != calls.len() {
        return Err(format!(
            "expected {} calls of gh, got {}: {:?}",
            expected.len(),
            calls.len(),
            calls
                .iter()
                .map(|call| &call.normalized)
                .collect::<Vec<_>>()
        ));
    }
    for (want, got) in expected.iter().zip(calls) {
        if !support::values_match(want, &got.normalized) {
            return Err(format!(
                "a call of gh differs: expected {want}, got {}",
                got.normalized
            ));
        }
        check_metadata(got)?;
    }
    Ok(())
}

#[derive(Debug)]
struct CaseError {
    class: &'static str,
    message: String,
}

impl CaseError {
    fn safe(message: impl Into<String>) -> Self {
        Self {
            class: "SafeOutputError",
            message: message.into(),
        }
    }

    fn forge(error: forge::ForgeError) -> Self {
        let class = match error {
            forge::ForgeError::Unknown(_) => "SafeOutputUnknownError",
            _ => "SafeOutputError",
        };
        Self {
            class,
            message: error.to_string(),
        }
    }

    fn ingest(error: IngestError) -> Self {
        Self::ingest_message(error.to_string())
    }

    fn ingest_message(message: impl Into<String>) -> Self {
        Self {
            class: "IngestError",
            message: message.into(),
        }
    }

    fn harness(message: impl Into<String>) -> Self {
        Self {
            class: "",
            message: message.into(),
        }
    }
}

fn require_owner_repo(text: &str) -> Result<GithubRepo, CaseError> {
    if text.is_empty() || text.starts_with('-') || text.matches('/').count() != 1 {
        return Err(CaseError::safe(format!(
            "invalid GitHub repo {}",
            repr(&redact_secrets(text))
        )));
    }
    forge::parse_github_repo(&format!("https://github.com/{text}")).map_err(CaseError::forge)
}

fn require_token(args: &Value) -> Result<ForgeToken, CaseError> {
    let text = support::arg_str(args, "token");
    ForgeToken::new(text.to_owned()).map_err(|error| CaseError::safe(error.to_string()))
}

fn show_json(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::String(text) => repr(text),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}

fn pr_number(args: &Value) -> Result<u64, CaseError> {
    let value = support::arg(args, "number");
    let number = match value {
        Value::Number(number) => number.as_u64().filter(|number| *number >= 1),
        _ => None,
    };
    number.ok_or_else(|| CaseError::safe(format!("invalid PR number {}", show_json(value))))
}

fn issue_number(args: &Value) -> Result<u64, CaseError> {
    let value = support::arg(args, "number");
    let number = match value {
        Value::Number(number) => number.as_u64().filter(|number| *number >= 1),
        _ => None,
    };
    number.ok_or_else(|| CaseError::safe(format!("invalid issue number {}", show_json(value))))
}

fn worker(role: AttemptRole, driver: DriverName, model: &str) -> WorkerConfig {
    WorkerConfig::new(role, driver, model, EffortLevel::High).expect("a worker")
}

fn make_repo(repo_id: &str, base_branch: &str, trusted: &[String], toolchain: &Path) -> RepoConfig {
    let drivers = DriversConfig::new(
        worker(AttemptRole::Builder, DriverName::Claude, "claude-opus-5-5"),
        worker(AttemptRole::Verifier, DriverName::Agy, "gemini-4-neon"),
        false,
        Vec::new(),
    )
    .expect("drivers");
    let trusted_authors = TrustedAuthors::Listed(
        trusted
            .iter()
            .map(|login| login.parse::<GithubLogin>().expect("a trusted login"))
            .collect(),
    );
    RepoConfig {
        repo_id: repo_id.parse::<Slug>().expect("a repo id"),
        repo_path: PathBuf::from("repo"),
        default_base_branch: base_branch.to_owned(),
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
        trusted_authors,
        skills: None,
    }
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_str().expect("text").to_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn optional_sha(value: Option<&Value>) -> Option<CommitId> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.parse::<CommitId>().expect("a commit id")),
        Some(other) => panic!("not a commit id: {other}"),
    }
}

fn optional_text(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(other) => panic!("not text: {other}"),
    }
}

fn parse_run(value: &Value) -> RunRecord {
    let field = |name: &str| support::arg(value, name);
    let state = support::arg_str(value, "state")
        .parse::<RunState>()
        .expect("a run state");
    let pending = optional_text(value.get("pending_action"))
        .map(|text| text.parse::<PendingAction>().expect("a pending action"));
    RunRecord {
        run_id: support::arg_str(value, "run_id")
            .parse::<RunId>()
            .expect("a run id"),
        work_item_id: support::arg_str(value, "work_item_id")
            .parse::<Slug>()
            .expect("a work item id"),
        repo_id: support::arg_str(value, "repo_id")
            .parse::<Slug>()
            .expect("a repo id"),
        spec_path: support::arg_str(value, "spec_path").to_owned(),
        spec_sha256: support::arg_str(value, "spec_sha256").to_owned(),
        base_branch: support::arg_str(value, "base_branch").to_owned(),
        base_sha: support::arg_str(value, "base_sha")
            .parse::<CommitId>()
            .expect("a base sha"),
        branch_name: support::arg_str(value, "branch_name").to_owned(),
        clone_path: support::arg_str(value, "clone_path").to_owned(),
        head_sha: optional_sha(value.get("head_sha")),
        builder_vendor: support::arg_str(value, "builder_vendor")
            .parse::<Vendor>()
            .expect("a vendor"),
        verifier_vendor: support::arg_str(value, "verifier_vendor")
            .parse::<Vendor>()
            .expect("a vendor"),
        state,
        block_reason: optional_text(value.get("block_reason")),
        pending_action: pending,
        fix_rounds_used: field("fix_rounds_used")
            .as_u64()
            .expect("a fix round count"),
        override_sha: optional_sha(value.get("override_sha")),
        pr_number: value.get("pr_number").and_then(Value::as_u64),
        pr_url: optional_text(value.get("pr_url")),
        created_at: support::arg_str(value, "created_at")
            .parse::<Timestamp>()
            .expect("a timestamp"),
        updated_at: support::arg_str(value, "updated_at")
            .parse::<Timestamp>()
            .expect("a timestamp"),
        allow_same_vendor_verifier: field("allow_same_vendor_verifier")
            .as_bool()
            .expect("a bool"),
        progress: None,
    }
}

fn parse_issue(value: &Value) -> GitHubIssue {
    GitHubIssue {
        number: support::arg(value, "number").as_u64().expect("a number"),
        title: support::arg_str(value, "title").to_owned(),
        body: support::arg_str(value, "body").to_owned(),
        author_login: support::arg_str(value, "author_login").to_owned(),
        state: support::arg_str(value, "state").to_owned(),
        html_url: support::arg_str(value, "html_url").to_owned(),
        updated_at: support::arg_str(value, "updated_at").to_owned(),
        is_pull_request: support::arg(value, "is_pull_request")
            .as_bool()
            .expect("a bool"),
    }
}

fn encode_issue(issue: &GitHubIssue) -> Value {
    json!({
        "number": issue.number,
        "title": issue.title,
        "body": issue.body,
        "author_login": issue.author_login,
        "state": issue.state,
        "html_url": issue.html_url,
        "updated_at": issue.updated_at,
        "is_pull_request": issue.is_pull_request,
    })
}

/// Differences 26 to 29 in `differences.md`: hStack asks for two fields more than 0.3.1 and for a
/// longer list, and looks at a pull request by its address. This turns a call that 0.3.1 made into
/// the one that is right now.
fn call_of_now(call: &Value) -> Value {
    let mut call = call.clone();
    let Some(args) = call.get_mut("args").and_then(Value::as_array_mut) else {
        return call;
    };
    let words: Vec<String> = args
        .iter()
        .map(|arg| arg.as_str().unwrap_or_default().to_owned())
        .collect();
    let fields = "--json=number,url,state,headRefOid";
    let fields_now = json!(format!("{fields},baseRefName,isCrossRepository"));
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["pr", "list", repo, head, state, last] if last == fields => {
            *args = vec![
                json!("pr"),
                json!("list"),
                json!(repo),
                json!(head),
                json!(state),
                json!("--limit=1000"),
                fields_now,
            ];
        }
        ["pr", "view", number, repo, last] if last == fields => {
            let repo = repo.strip_prefix("--repo=").expect("a repository");
            let url = format!("https://github.com/{repo}/pull/{number}");
            *args = vec![json!("pr"), json!("view"), json!(url), fields_now];
        }
        _ => {}
    }
    call
}

/// What GitHub says about the two new fields, in an answer that was recorded without them.
fn answer_of_now(answer: &Value) -> Value {
    let mut answer = answer.clone();
    let recorded = answer.get("stdout").and_then(Value::as_str);
    let Some(mut said) = recorded.and_then(|text| serde_json::from_str::<Value>(text).ok()) else {
        return answer;
    };
    let prs = match &mut said {
        Value::Array(prs) => prs.iter_mut().collect(),
        one => vec![one],
    };
    for pr in prs.into_iter().filter_map(Value::as_object_mut) {
        pr.insert("baseRefName".to_owned(), json!("main"));
        pr.insert("isCrossRepository".to_owned(), json!(false));
    }
    answer["stdout"] = json!(said.to_string());
    answer
}

fn encode_pr(info: &hstack_factory::types::PrInfo) -> Value {
    json!({
        "number": info.number,
        "url": info.url,
        "state": info.state.as_str(),
        "head_ref_oid": info.head_ref_oid.as_str(),
    })
}

fn encode_pull(pr: &PullRequest) -> Value {
    json!({
        "pr_number": pr.number,
        "pr_url": pr.url,
        "head_sha": pr.head_sha.as_str(),
        "branch_name": pr.branch_name,
    })
}

fn run_case(call: &str, args: &Value) -> (Result<Value, CaseError>, Vec<RecordedCall>) {
    match call {
        "render_spec" => {
            let issue = parse_issue(support::arg(args, "issue"));
            let repo = support::arg(args, "repo");
            let repo_id = support::arg_str(repo, "repo_id");
            let base_branch = repo
                .get("default_base_branch")
                .and_then(Value::as_str)
                .unwrap_or("main");
            let trusted = string_list(repo.get("trusted_authors"));
            let config = make_repo(repo_id, base_branch, &trusted, Path::new(""));
            let owner_repo = support::arg_str(args, "owner_repo");
            let hstack_home = support::arg_str(args, "hstack_home");
            let home = HstackHome::new(PathBuf::from(hstack_home));
            let result = require_owner_repo(owner_repo)
                .map_err(|error| CaseError::ingest_message(error.message))
                .and_then(|owner_repo| {
                    render_spec(&issue, &config, &owner_repo, &home)
                        .map_err(CaseError::ingest)
                        .and_then(|(work_item_id, content)| {
                            let text = String::from_utf8(content).map_err(|error| {
                                CaseError::harness(format!("the spec is not UTF-8: {error}"))
                            })?;
                            Ok(json!({
                                "work_item_id": work_item_id.as_str(),
                                "spec": text,
                            }))
                        })
                });
            return (result, Vec::new());
        }
        "write_spec" => {
            let path = PathBuf::from(support::arg_str(args, "path"));
            let content = support::arg_str(args, "content");
            let issue_number = support::arg(args, "issue_number")
                .as_u64()
                .expect("an issue number");
            let refresh = support::arg(args, "refresh").as_bool().expect("a bool");
            let result = write_spec(&path, content.as_bytes(), issue_number, refresh)
                .map_err(CaseError::ingest)
                .and_then(|()| {
                    let mut files = Vec::new();
                    for entry in fs::read_dir(path.parent().expect("a parent"))
                        .map_err(|error| CaseError::harness(error.to_string()))?
                    {
                        let entry = entry.map_err(|error| CaseError::harness(error.to_string()))?;
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let text = fs::read_to_string(entry.path()).map_err(|error| {
                            CaseError::harness(format!("read {}: {error}", entry.path().display()))
                        })?;
                        // Python's `Path.read_text()` opens with universal newlines.
                        let text = text.replace("\r\n", "\n").replace('\r', "\n");
                        files.push((name, text));
                    }
                    files.sort_by(|left, right| left.0.cmp(&right.0));
                    let object: Map<String, Value> = files
                        .into_iter()
                        .map(|(name, text)| (name, Value::String(text)))
                        .collect();
                    Ok(Value::Object(object))
                });
            return (result, Vec::new());
        }
        _ => {}
    }
    let mut gh_answers = support::arg(args, "gh")
        .as_array()
        .cloned()
        .unwrap_or_default();
    if matches!(call, "find_pr" | "view_pr") {
        gh_answers = gh_answers.iter().map(answer_of_now).collect();
    }
    let standin = match StandIn::new(&gh_answers) {
        Ok(standin) => standin,
        Err(error) => return (Err(CaseError::harness(error)), Vec::new()),
    };
    let toolchain = standin.path().to_owned();
    let result = match call {
        "forge_token" => {
            let account = support::arg_str(args, "account");
            forge::read_token(account, &toolchain)
                .map(|token| Value::String(token.expose().to_owned()))
                .map_err(CaseError::forge)
        }
        "find_pr" => {
            let owner = support::arg_str(args, "owner_repo");
            let branch = support::arg_str(args, "branch");
            let work = (|| {
                let repo = require_owner_repo(owner)?;
                let token = require_token(args)?;
                let config = make_repo("widgets", "main", &[], &toolchain);
                let scratch = Scratch::unrecorded();
                let client = Forge::with_token(&config, repo, &scratch, token);
                client.find_pr_for_branch(branch).map_err(CaseError::forge)
            })();
            work.map(|info| info.map_or(Value::Null, |info| encode_pr(&info)))
        }
        "view_pr" => {
            let owner = support::arg_str(args, "owner_repo");
            let work = (|| {
                let repo = require_owner_repo(owner)?;
                let number = pr_number(args)?;
                let token = require_token(args)?;
                let config = make_repo("widgets", "main", &[], &toolchain);
                let scratch = Scratch::unrecorded();
                let client = Forge::with_token(&config, repo, &scratch, token);
                let url = format!("https://github.com/{owner}/pull/{number}");
                client.inspect_pr(number, &url).map_err(CaseError::forge)
            })();
            work.map(|info| encode_pr(&info))
        }
        "create_pr" => {
            let run = parse_run(support::arg(args, "run"));
            let sha_text = support::arg_str(args, "sha");
            let owner = support::arg_str(args, "owner_repo");
            let title = support::arg_str(args, "title");
            let body = support::arg_str(args, "body");
            let work = (|| {
                let sha = sha_text
                    .parse::<CommitId>()
                    .map_err(|error| CaseError::safe(format!("--sha {error}")))?;
                let repo = parse_repo_config(args, &toolchain);
                let parsed_repo = require_owner_repo(owner)?;
                let token = require_token(args)?;
                let draft = PrDraft::new(title.to_owned(), body.to_owned())
                    .map_err(|error| CaseError::safe(error.to_string()))?;
                let default_home =
                    hstack_home(None).map_err(|error| CaseError::harness(error.to_string()))?;
                let hider = PathHider::new(&HstackHome::new(default_home));
                let scratch = Scratch::unrecorded();
                let client = Forge::with_token(&repo, parsed_repo, &scratch, token);
                client
                    .open_verified_pr(&run, &sha, &draft, &hider)
                    .map_err(CaseError::forge)
            })();
            work.map(|pr| encode_pull(&pr))
        }
        "merge_pr" => {
            let owner = support::arg_str(args, "owner_repo");
            (|| {
                let parsed_repo = require_owner_repo(owner)?;
                let number = pr_number(args)?;
                let sha_text = support::arg_str(args, "sha");
                let sha = sha_text
                    .parse::<CommitId>()
                    .map_err(|error| CaseError::safe(format!("--sha {error}")))?;
                let token = require_token(args)?;
                let config = make_repo("widgets", "main", &[], &toolchain);
                let scratch = Scratch::unrecorded();
                let client = Forge::with_token(&config, parsed_repo, &scratch, token);
                let url = format!("https://github.com/{owner}/pull/{number}");
                let pr = PullRequest {
                    number,
                    url,
                    head_sha: sha,
                    branch_name: "hstack/x".to_owned(),
                };
                client.execute_pr_merge(&pr).map_err(CaseError::forge)?;
                Ok(encode_pull(&pr))
            })()
        }
        "pr_checks" => {
            let owner = support::arg_str(args, "owner_repo");
            let work = (|| {
                let repo = require_owner_repo(owner)?;
                let number = pr_number(args)?;
                let token = require_token(args)?;
                let config = make_repo("widgets", "main", &[], &toolchain);
                let scratch = Scratch::unrecorded();
                let client = Forge::with_token(&config, repo, &scratch, token);
                client.check_pr_checks(number).map_err(CaseError::forge)
            })();
            work.map(|()| Value::String("every check passed".to_owned()))
        }
        "issue" => {
            let owner = support::arg_str(args, "owner_repo");
            let work = (|| {
                let repo = require_owner_repo(owner)?;
                let number = issue_number(args)?;
                let token = require_token(args)?;
                let config = make_repo("widgets", "main", &[], &toolchain);
                let scratch = Scratch::unrecorded();
                let client = Forge::with_token(&config, repo, &scratch, token);
                client.fetch_issue(number).map_err(CaseError::forge)
            })();
            work.map(|issue| encode_issue(&issue))
        }
        other => Err(CaseError::harness(format!("unknown call {other}"))),
    };
    let calls = match standin.calls() {
        Ok(calls) => calls,
        Err(error) => return (Err(CaseError::harness(error)), Vec::new()),
    };
    (result, calls)
}

fn parse_repo_config(args: &Value, toolchain: &Path) -> RepoConfig {
    let repo = support::arg(args, "repo");
    let repo_id = support::arg_str(repo, "repo_id");
    let base_branch = repo
        .get("default_base_branch")
        .and_then(Value::as_str)
        .unwrap_or("main");
    let trusted = string_list(repo.get("trusted_authors"));
    make_repo(repo_id, base_branch, &trusted, toolchain)
}

fn read_answers(area: &str) -> Vec<Value> {
    let parity = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/parity");
    let text =
        fs::read_to_string(parity.join(format!("answers/{area}.jsonl"))).expect("read answers");
    text.lines()
        .map(|line| {
            support::decode_value(&serde_json::from_str::<Value>(line).expect("answer JSON"))
        })
        .collect()
}

fn timed_out_cases(area: &str) -> Vec<String> {
    let parity = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/parity");
    let text = fs::read_to_string(parity.join(format!("cases/{area}.jsonl"))).expect("read cases");
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("case JSON"))
        .filter(|case| {
            case.get("with")
                .and_then(|with| with.get("gh"))
                .and_then(Value::as_array)
                .and_then(|gh| gh.first())
                .and_then(|first| first.get("timed_out"))
                .is_some()
        })
        .filter_map(|case| case.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

fn one_mark(value: &mut Value) {
    match value {
        Value::String(text) => {
            *text = text.replace("\u{fffd}\u{fffd}\u{fffd}", "\u{fffd}");
        }
        Value::Array(items) => {
            for item in items {
                one_mark(item);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                one_mark(item);
            }
        }
        _ => {}
    }
}

fn compare(
    area: &str,
    allowed: &[&str],
    overrides: &[(&str, Value)],
    extra_skips: &[(&str, &str)],
) {
    let answers = read_answers(area);
    let timed_out = timed_out_cases(area);
    let mut skips: Vec<(&str, &str)> = timed_out
        .iter()
        .map(|id| {
            (
                id.as_str(),
                "the call has timed_out set; github.rs tests the limit with a short one",
            )
        })
        .collect();
    skips.extend_from_slice(extra_skips);
    let parity = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/parity");
    let cases_text =
        fs::read_to_string(parity.join(format!("cases/{area}.jsonl"))).expect("read cases");
    let ran_indices: Vec<usize> = cases_text
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let case: Value = serde_json::from_str(line).expect("case JSON");
            let id = case.get("id").and_then(Value::as_str)?;
            (!skips.iter().any(|(skip, _)| *skip == id)).then_some(index)
        })
        .collect();
    let scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("forge-parity-tmp-{area}"));
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch).expect("a temporary folder");
    let cursor = RefCell::new(0usize);
    let problems = RefCell::new(Vec::<String>::new());
    let ask = |call: &str, args: &Value| -> Result<Value, String> {
        // The cases name a fixed TMPDIR that no machine has; Scratch needs a real one.
        // SAFETY: the parity runner holds the support environment lock for the whole area.
        unsafe {
            std::env::set_var("TMPDIR", &scratch);
        }
        let position = {
            let mut at = cursor.borrow_mut();
            let position = *at;
            *at += 1;
            position
        };
        let index = ran_indices[position];
        let (result, calls) = run_case(call, args);
        if let Err(actual) = &result
            && let Some(expected_class) = answers
                .get(index)
                .and_then(|answer| answer.get("error"))
                .and_then(|error| error.get("class"))
                .and_then(Value::as_str)
            && actual.class != expected_class
        {
            problems.borrow_mut().push(format!(
                "case {index}: expected error class {expected_class}, got {} (message {})",
                actual.class, actual.message
            ));
        }
        let expected = answers
            .get(index)
            .and_then(|answer| answer.get("gh"))
            .and_then(Value::as_array)
            .map(|calls| calls.iter().map(call_of_now).collect::<Vec<_>>())
            .unwrap_or_default();
        if let Err(problem) = check_calls(&expected, &calls) {
            problems
                .borrow_mut()
                .push(format!("case {}: {problem}", index));
        }
        result.map_err(|error| error.message)
    };
    let (report, _lock) =
        support::run_area_with_skips(area, allowed, overrides, &skips, &ask, &|_, _| None);
    eprintln!("{}", report.summary(area));
    let problems = problems.borrow();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    drop(problems);
    assert_eq!(
        *cursor.borrow(),
        answers.len() - report.skipped,
        "{area}: every case ran"
    );
    assert_eq!(report.allowed, allowed.len(), "{area}: allowed differences");
    report.assert_clean(area);
    let _ = fs::remove_dir_all(&scratch);
}

fn answer_by_id(area: &str, id: &str) -> Value {
    let parity = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/parity");
    let text =
        fs::read_to_string(parity.join(format!("answers/{area}.jsonl"))).expect("read answers");
    text.lines()
        .map(|line| {
            support::decode_value(&serde_json::from_str::<Value>(line).expect("answer JSON"))
        })
        .find(|answer| answer.get("id").and_then(Value::as_str) == Some(id))
        .expect("an answer for the case")
}

fn one_mark_override(area: &str, id: &'static str) -> (&'static str, Value) {
    let answer = answer_by_id(area, id);
    let mut ok = answer.get("ok").cloned().expect("an ok answer");
    one_mark(&mut ok);
    (id, json!({ "ok": ok }))
}

#[test]
fn forge_token_and_prs() {
    let overrides = [
        // Rust refuses NaN in JSON, the fifth difference of `differences.md`.
        (
            "edge-view-pr-nan",
            json!({ "error": "gh pr view returned malformed JSON: {\"number\": NaN}" }),
        ),
        // The twenty-ninth: a pull request in another repository than `origin` gets words of its own.
        (
            "edge-view-pr-url-value-2",
            json!({ "error": "PR #42 is in other/widgets, but `origin` names acme/widgets. Set `origin` to other/widgets and try again" }),
        ),
    ];
    compare("gh_pr", &[], &overrides, &[]);
}

#[test]
fn pr_checks() {
    compare("gh_checks", &[], &[], &[]);
}

#[test]
fn issues() {
    // The eighteenth difference in `differences.md`: half of an emoji in an issue or a pull
    // request. Python refuses such an issue; Rust shows U+FFFD in its place.
    let overrides = [
        one_mark_override(
            "gh_issue",
            "issue-ingest-gh-trust-gate-fails-closed-with-clear-reason-32",
        ),
        one_mark_override(
            "gh_issue",
            "issue-ingest-gh-trust-gate-fails-closed-with-clear-reason-33",
        ),
        one_mark_override("gh_issue", "edge-issue-lone-surrogate"),
    ];
    compare("gh_issue", &[], &overrides, &[]);
}

#[test]
fn specs() {
    // The eighteenth difference in `differences.md`: half of an emoji in an issue or a pull
    // request. Python refuses such an issue; Rust shows U+FFFD in its place.
    let marks = "\u{fffd}".repeat(3);
    let body_spec = format!(
        "---\nid: gh-42-greet-the-whole-world\nrepo: widgets\ntitle: Greet the whole world\nbase_branch: main\nsource: https://github.com/acme/widgets/issues/42\n---\nbad {marks} surrogate"
    );
    let title_spec = format!(
        "---\nid: gh-42-bad-surrogate\nrepo: widgets\ntitle: bad {marks} surrogate\nbase_branch: main\nsource: https://github.com/acme/widgets/issues/42\n---\n## Problem\r\n\r\nThe greeting in src/app.txt is too short.\r\n"
    );
    let overrides = [
        (
            "spec-ingest-gh-trust-gate-fails-closed-with-clear-reason",
            json!({ "ok": { "work_item_id": "gh-42-greet-the-whole-world", "spec": body_spec } }),
        ),
        (
            "spec-ingest-gh-trust-gate-fails-closed-with-clear-reason-32",
            json!({ "ok": { "work_item_id": "gh-42-bad-surrogate", "spec": title_spec } }),
        ),
    ];
    let skipped = [("edge-spec-odd-repo-id", "no Slug can hold Widgets")];
    compare("ingest", &[], &overrides, &skipped);
}
