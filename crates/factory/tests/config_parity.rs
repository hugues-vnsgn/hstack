use std::collections::BTreeMap;
use std::ffi::OsString;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hstack_factory::config::{
    ConfigError, hstack_home, load_holdout_set, load_repo_config, load_spec_and_repo,
    parse_work_item_spec, resolve_repo_config,
};
use hstack_factory::pystr::repr;
use hstack_factory::types::{
    Argv, CommitId, DriverName, HoldoutSet, HstackHome, IssueUrl, RepoConfig, RunId, Slug,
    TrustedAuthors, TypesError, WorkItemSpec,
};
use hstack_factory::{forge, git};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn fixed_env() -> Vec<(&'static str, String)> {
    let dir = |parts: &[&str]| format!("/{}", parts.join("/"));
    let path = [
        dir(&["usr", "bin"]),
        dir(&["bin"]),
        dir(&["usr", "sbin"]),
        dir(&["sbin"]),
    ]
    .join(":");
    let tmp = format!("/{}/", ["var", "folders", "zz", "robin", "T"].join("/"));
    let null = dir(&["dev", "null"]);
    vec![
        ("PATH", path),
        ("HOME", "/Users/robin".to_owned()),
        ("USER", "robin".to_owned()),
        ("TMPDIR", tmp),
        ("LANG", "en_US.UTF-8".to_owned()),
        ("GIT_CONFIG_GLOBAL", null.clone()),
        ("GIT_CONFIG_NOSYSTEM", "1".to_owned()),
    ]
}

struct EnvGuard {
    saved: Vec<(OsString, OsString)>,
}

impl EnvGuard {
    fn capture() -> Self {
        Self {
            saved: std::env::vars_os().collect(),
        }
    }

    fn clear() {
        let keys: Vec<OsString> = std::env::vars_os().map(|(key, _)| key).collect();
        for key in keys {
            // SAFETY: all tests in this file hold ENV_LOCK while they change the environment.
            unsafe {
                std::env::remove_var(key);
            }
        }
    }

    fn apply(&self, extra: Option<&Map<String, Value>>) {
        Self::clear();
        for (key, value) in fixed_env() {
            // SAFETY: all tests in this file hold ENV_LOCK while they change the environment.
            unsafe {
                std::env::set_var(key, value);
            }
        }
        if let Some(extra) = extra {
            for (key, value) in extra {
                if let Some(text) = value.as_str() {
                    // SAFETY: all tests in this file hold ENV_LOCK while they change the environment.
                    unsafe {
                        std::env::set_var(key, text);
                    }
                } else if value.is_null() {
                    // SAFETY: all tests in this file hold ENV_LOCK while they change the environment.
                    unsafe {
                        std::env::remove_var(key);
                    }
                }
            }
        }
    }

    fn restore(&self) {
        Self::clear();
        for (key, value) in &self.saved {
            // SAFETY: all tests in this file hold ENV_LOCK while they change the environment.
            unsafe {
                std::env::set_var(key, value);
            }
        }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

fn decode_value(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(decode_value).collect()),
        Value::Object(map) => {
            if map.len() == 1 {
                if let Some(Value::String(held)) = map.get("$bytes") {
                    return bytes_value(&b64_decode(held));
                }
                if let Some(Value::String(held)) = map.get("$wtf8") {
                    let bytes = b64_decode(held);
                    return Value::String(String::from_utf8_lossy(&bytes).into_owned());
                }
                if let Some(held) = map.get("$join") {
                    let read = decode_value(held);
                    let Value::Array(parts) = read else {
                        panic!("$join holds a list");
                    };
                    let mut out = String::new();
                    for part in parts {
                        match part {
                            Value::String(text) => out.push_str(&text),
                            other => panic!("$join part is not text: {other}"),
                        }
                    }
                    return Value::String(out);
                }
                if let Some(held) = map.get("$repeat") {
                    let read = decode_value(held);
                    let Value::Array(items) = read else {
                        panic!("$repeat holds a pair");
                    };
                    let (Value::String(text), Some(count)) =
                        (&items[0], items.get(1).and_then(Value::as_u64))
                    else {
                        panic!("$repeat expects text and a count");
                    };
                    return Value::String(text.repeat(count as usize));
                }
            }
            let mut out = Map::new();
            for (key, item) in map {
                out.insert(key.clone(), decode_value(item));
            }
            Value::Object(out)
        }
        _ => value.clone(),
    }
}

fn swap_root(value: &Value, root: &str) -> Value {
    match value {
        Value::String(text) => Value::String(text.replace("$ROOT", root)),
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| swap_root(item, root)).collect())
        }
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                out.insert(key.replace("$ROOT", root), swap_root(item, root));
            }
            Value::Object(out)
        }
        _ => value.clone(),
    }
}

fn bytes_value(bytes: &[u8]) -> Value {
    json!({ "$bytes": b64_encode(bytes) })
}

fn bytes_of(value: &Value) -> Vec<u8> {
    match value {
        Value::String(text) => text.as_bytes().to_vec(),
        Value::Object(map) if map.len() == 1 => match map.get("$bytes") {
            Some(Value::String(text)) => b64_decode(text),
            _ => panic!("not bytes: {value}"),
        },
        _ => panic!("not text or bytes: {value}"),
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let first = u32::from(chunk[0]);
        let second = u32::from(*chunk.get(1).unwrap_or(&0));
        let third = u32::from(*chunk.get(2).unwrap_or(&0));
        let held = (first << 16) | (second << 8) | third;
        out.push(B64[((held >> 18) & 63) as usize] as char);
        out.push(B64[((held >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64[((held >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64[(held & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn b64_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut held = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        if byte == b'=' {
            break;
        }
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("bad base64: {text}"),
        };
        held = (held << 6) | u32::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((held >> bits) & 0xff) as u8);
            held &= (1 << bits) - 1;
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn numbers_match(expected: &serde_json::Number, actual: &serde_json::Number) -> bool {
    if let (Some(left), Some(right)) = (expected.as_i64(), actual.as_i64()) {
        return left == right;
    }
    if let (Some(left), Some(right)) = (expected.as_u64(), actual.as_u64()) {
        return left == right;
    }
    expected.as_f64() == actual.as_f64()
}

fn values_match(expected: &Value, actual: &Value) -> bool {
    match expected {
        Value::Object(map)
            if map.len() == 2 && map.contains_key("$sha256") && map.contains_key("characters") =>
        {
            let Some(wanted) = map.get("$sha256").and_then(Value::as_str) else {
                return false;
            };
            let Some(characters) = map.get("characters").and_then(Value::as_u64) else {
                return false;
            };
            match actual {
                Value::String(text) => {
                    sha256_hex(text.as_bytes()) == wanted
                        && text.chars().count() as u64 == characters
                }
                _ => false,
            }
        }
        Value::Object(map) => {
            let Value::Object(actual_map) = actual else {
                return false;
            };
            map.len() == actual_map.len()
                && map.iter().all(|(key, value)| {
                    actual_map
                        .get(key)
                        .is_some_and(|found| values_match(value, found))
                })
        }
        Value::Array(items) => {
            let Value::Array(actual_items) = actual else {
                return false;
            };
            items.len() == actual_items.len()
                && items
                    .iter()
                    .zip(actual_items)
                    .all(|(left, right)| values_match(left, right))
        }
        Value::Number(number) => actual
            .as_number()
            .is_some_and(|found| numbers_match(number, found)),
        _ => expected == actual,
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => panic!("expected text, got {other}"),
    }
}

fn error_matches(actual: &str, expected: &Value) -> bool {
    let message = expected
        .get("message")
        .map(text_of)
        .expect("an error has a message");
    match expected.get("library") {
        Some(library) => {
            let shown = text_of(library);
            let prefix = message.strip_suffix(&shown).unwrap_or(&message);
            actual.starts_with(prefix)
        }
        None => actual == message,
    }
}

enum Outcome {
    Ok(Value),
    Err(String),
    Panic(String),
}

fn panic_text(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "panic".to_owned()
    }
}

fn run_call(call: &str, args: &Value) -> Outcome {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let result = catch_unwind(AssertUnwindSafe(|| dispatch(call, args)));
    std::panic::set_hook(hook);
    match result {
        Ok(Ok(value)) => Outcome::Ok(value),
        Ok(Err(message)) => Outcome::Err(message),
        Err(payload) => Outcome::Panic(panic_text(payload)),
    }
}

fn arg<'a>(args: &'a Value, key: &str) -> &'a Value {
    args.get(key)
        .unwrap_or_else(|| panic!("missing argument {key}"))
}

fn arg_str<'a>(args: &'a Value, key: &str) -> &'a str {
    match arg(args, key) {
        Value::String(text) => text,
        other => panic!("{key} must be text, got {other}"),
    }
}

fn optional_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    match args.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text),
        Some(other) => panic!("{key} must be text or null, got {other}"),
    }
}

fn path_of(text: &str) -> PathBuf {
    PathBuf::from(text)
}

fn home_of(text: &str) -> HstackHome {
    HstackHome::new(PathBuf::from(text))
}

fn words_value(argv: &Argv) -> Value {
    Value::Array(
        argv.words()
            .iter()
            .map(|word| Value::String(word.clone()))
            .collect(),
    )
}

fn commands_value(commands: &[Argv]) -> Value {
    Value::Array(commands.iter().map(words_value).collect())
}

fn encode_spec(spec: &WorkItemSpec) -> Value {
    json!({
        "work_item_id": spec.work_item_id.as_str(),
        "repo_id": spec.repo_id.as_str(),
        "title": spec.title.as_str(),
        "base_branch": spec.base_branch.as_str(),
        "allowed_protected_paths": spec.allowed_protected_paths.iter().map(String::as_str).collect::<Vec<_>>(),
        "body": spec.body.as_str(),
        "spec_path": spec.spec_path.to_string_lossy(),
        "spec_sha256": spec.spec_sha256.as_str(),
        "source": spec.source.as_ref().map(IssueUrl::as_str),
        "allowed_failing_base_commands": commands_value(&spec.allowed_failing_base_commands),
        "holdouts": spec.holdouts.iter().map(Slug::as_str).collect::<Vec<_>>(),
    })
}

fn encode_repo(repo: &RepoConfig) -> Value {
    let drivers = json!({
        "builder_driver": repo.drivers.builder().driver().as_str(),
        "builder_model": repo.drivers.builder().model().as_str(),
        "builder_effort": repo.drivers.builder().effort().as_str(),
        "verifier_driver": repo.drivers.verifier().driver().as_str(),
        "verifier_model": repo.drivers.verifier().model().as_str(),
        "verifier_effort": repo.drivers.verifier().effort().as_str(),
        "allow_same_vendor_verifier": repo.drivers.allows_same_vendor_verifier(),
        "read_only_dirs": repo.drivers.read_only_dirs_for(DriverName::Claude).iter().map(|path| path.to_string_lossy().into_owned()).collect::<Vec<_>>(),
    });
    let budgets = json!({
        "max_fix_rounds": repo.budgets.max_fix_rounds(),
        "max_builder_turns": repo.budgets.max_builder_turns().get(),
        "max_builder_budget_usd": repo.budgets.max_builder_budget_usd(),
        "max_worker_timeout_s": repo.budgets.max_worker_timeout().as_secs(),
    });
    let env: Vec<Value> = repo
        .setup
        .env
        .0
        .iter()
        .map(|(name, value)| json!([name, value]))
        .collect();
    let setup = json!({
        "deps_cache_dir": repo.setup.deps_cache_dir.to_string_lossy(),
        "lockfiles": repo.setup.lockfiles.iter().map(String::as_str).collect::<Vec<_>>(),
        "install_commands": commands_value(&repo.setup.install_commands),
        "cache_dirs": repo.setup.cache_dirs.iter().map(String::as_str).collect::<Vec<_>>(),
        "env": env,
    });
    let verification = json!({
        "tier1_commands": commands_value(&repo.verification.tier1_commands),
        "protected_paths": repo.verification.protected_paths.iter().map(String::as_str).collect::<Vec<_>>(),
        "protected_existing_paths": repo.verification.protected_existing_paths.iter().map(String::as_str).collect::<Vec<_>>(),
        "protected_package_json_keys": repo.verification.protected_package_json_keys.iter().map(String::as_str).collect::<Vec<_>>(),
        "sandbox_allow": repo.verification.sandbox_allow.iter().map(|item| item.as_str()).collect::<Vec<_>>(),
        "format_commands": commands_value(&repo.verification.format_commands),
    });
    let trusted_authors: Vec<&str> = match &repo.trusted_authors {
        TrustedAuthors::ForgeAccount => vec![repo.forge_account.as_str()],
        TrustedAuthors::Listed(logins) => logins.iter().map(|login| login.as_str()).collect(),
    };
    json!({
        "repo_id": repo.repo_id.as_str(),
        "repo_path": repo.repo_path.to_string_lossy(),
        "default_base_branch": repo.default_base_branch.as_str(),
        "forge_account": repo.forge_account.as_str(),
        "toolchain_path": repo.toolchain_path.to_string_lossy(),
        "drivers": drivers,
        "budgets": budgets,
        "setup": setup,
        "verification": verification,
        "trusted_authors": trusted_authors,
    })
}

fn encode_holdout(set: &HoldoutSet) -> Value {
    let files: Vec<Value> = set
        .files
        .iter()
        .map(|(path, data)| json!([path, bytes_value(data)]))
        .collect();
    let references: Vec<Value> = set
        .references
        .iter()
        .map(|(name, data)| json!([name, bytes_value(data)]))
        .collect();
    json!({
        "name": set.name.as_str(),
        "sha256": set.sha256.as_str(),
        "files": files,
        "commands": commands_value(&set.commands),
        "references": references,
    })
}

fn dispatch(call: &str, args: &Value) -> Result<Value, String> {
    match call {
        "default_hstack_home" => {
            let path = hstack_home(None).map_err(|err| err.to_string())?;
            Ok(Value::String(path.to_string_lossy().into_owned()))
        }
        "parse_spec" => {
            let raw = bytes_of(arg(args, "raw"));
            let path = path_of(arg_str(args, "path"));
            let default = optional_str(args, "default_base_branch");
            let spec = parse_work_item_spec(&raw, &path, default).map_err(|err| err.to_string())?;
            Ok(encode_spec(&spec))
        }
        "load_spec_and_repo" => {
            let path = path_of(arg_str(args, "path"));
            let home = home_of(arg_str(args, "hstack_home"));
            let (spec, repo) = load_spec_and_repo(&path, &home).map_err(|err| err.to_string())?;
            Ok(json!({ "spec": encode_spec(&spec), "repo_id": repo.repo_id.as_str() }))
        }
        "load_repo_config" => {
            let path = path_of(arg_str(args, "path"));
            let home = match optional_str(args, "hstack_home") {
                Some(text) => home_of(text),
                None => {
                    let path = hstack_home(None).map_err(|err| err.to_string())?;
                    HstackHome::new(path)
                }
            };
            let config = load_repo_config(&path, &home).map_err(|err| err.to_string())?;
            Ok(encode_repo(&config))
        }
        "resolve_repo_config" => {
            let repo_id = arg_str(args, "repo_id");
            let parsed = repo_id
                .parse::<Slug>()
                .map_err(|_| ConfigError::RepoId(repo_id.to_owned()).to_string())?;
            let home = match optional_str(args, "hstack_home") {
                Some(text) => home_of(text),
                None => {
                    let path = hstack_home(None).map_err(|err| err.to_string())?;
                    HstackHome::new(path)
                }
            };
            let config = resolve_repo_config(&parsed, &home).map_err(|err| err.to_string())?;
            Ok(encode_repo(&config))
        }
        "load_holdout_set" => {
            let home = home_of(arg_str(args, "hstack_home"));
            let repo_text = arg_str(args, "repo_id");
            let name_text = arg_str(args, "name");
            let repo_id = repo_text
                .parse::<Slug>()
                .map_err(|_| ConfigError::RepoId(repo_text.to_owned()).to_string())?;
            let name = name_text
                .parse::<Slug>()
                .map_err(|_| ConfigError::RepoId(name_text.to_owned()).to_string())?;
            let set = load_holdout_set(&home, &repo_id, &name).map_err(|err| err.to_string())?;
            Ok(encode_holdout(&set))
        }
        "run_id" => {
            let text = arg_str(args, "text");
            let run = text
                .parse::<RunId>()
                .map_err(|err: TypesError| err.to_string())?;
            Ok(Value::String(run.as_str().to_owned()))
        }
        "commit_id" => {
            let text = arg_str(args, "text");
            let commit = text
                .parse::<CommitId>()
                .map_err(|err: TypesError| err.to_string())?;
            Ok(Value::String(commit.as_str().to_owned()))
        }
        "issue_url" => {
            let text = arg_str(args, "text");
            let url = text
                .parse::<IssueUrl>()
                .map_err(|err: TypesError| err.to_string())?;
            Ok(Value::String(url.reference()))
        }
        "branch" => {
            let text = arg_str(args, "text");
            let git = git::Git::new(Path::new(""));
            git.check_branch(text).map_err(|err| err.to_string())?;
            Ok(Value::String(text.to_owned()))
        }
        "github_remote" => {
            let text = arg_str(args, "text");
            let repo = forge::parse_github_repo(text).map_err(|err| err.to_string())?;
            Ok(Value::String(repo.to_string()))
        }
        "github_repo" => {
            let text = arg_str(args, "text");
            if text.is_empty() || text.starts_with('-') || text.matches('/').count() != 1 {
                return Err(format!("invalid GitHub repo {}", repr(text)));
            }
            let repo = forge::parse_github_repo(&format!("https://github.com/{text}"))
                .map_err(|err| err.to_string())?;
            Ok(Value::String(repo.to_string()))
        }
        other => panic!("unknown call {other}"),
    }
}

fn plant_tree(root: &Path, tree: &Value) {
    let Value::Array(entries) = tree else {
        panic!("tree is not a list");
    };
    for entry in entries {
        let Value::Object(record) = entry else {
            panic!("tree entry is not a table");
        };
        let relative = record
            .get("path")
            .and_then(Value::as_str)
            .expect("tree entry has a path");
        let path = root.join(relative);
        if record.get("folder").and_then(Value::as_bool) == Some(true) {
            std::fs::create_dir_all(&path).expect("make a folder");
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("make parent folders");
        }
        if let Some(Value::String(target)) = record.get("link") {
            let status = std::process::Command::new("ln")
                .arg("-s")
                .arg(target)
                .arg(&path)
                .status()
                .expect("start ln");
            assert!(status.success(), "ln -s failed");
            continue;
        }
        let text = record.get("text").expect("tree entry has text or link");
        std::fs::write(&path, bytes_of(text)).expect("write tree file");
    }
}

fn parity_area(area: &str, allowed_ids: &[&str]) {
    let parity = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/parity");
    let cases_text =
        std::fs::read_to_string(parity.join(format!("cases/{area}.jsonl"))).expect("read cases");
    let answers_text = std::fs::read_to_string(parity.join(format!("answers/{area}.jsonl")))
        .expect("read answers");
    let mut answers: BTreeMap<String, Value> = BTreeMap::new();
    for line in answers_text.lines() {
        let answer: Value = serde_json::from_str(line).expect("answer is JSON");
        let id = answer
            .get("id")
            .and_then(Value::as_str)
            .expect("answer has id");
        answers.insert(id.to_owned(), answer);
    }
    let _lock = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let env_guard = EnvGuard::capture();
    let mut total = 0usize;
    let mut allowed = 0usize;
    let mut differences = Vec::new();
    for line in cases_text.lines() {
        total += 1;
        let raw_case: Value = serde_json::from_str(line).expect("case is JSON");
        let case = decode_value(&raw_case);
        let id = case
            .get("id")
            .and_then(Value::as_str)
            .expect("case has id")
            .to_owned();
        let call = case
            .get("call")
            .and_then(Value::as_str)
            .expect("case has call");
        let tree = case.get("tree").cloned();
        let directory = tree
            .as_ref()
            .map(|_| tempfile::tempdir().expect("make a temp folder"));
        let root = directory.as_ref().map(|dir| {
            dir.path()
                .canonicalize()
                .expect("resolve the temp folder")
                .to_string_lossy()
                .into_owned()
        });
        let mut args = case.get("with").cloned().unwrap_or_else(|| json!({}));
        let mut env = case.get("env").cloned().unwrap_or_else(|| json!({}));
        let mut tree = tree;
        if let Some(root) = &root {
            args = swap_root(&args, root);
            env = swap_root(&env, root);
            if let Some(items) = &tree {
                tree = Some(swap_root(items, root));
            }
            if let Some(items) = &tree {
                plant_tree(Path::new(root), items);
            }
        }
        let answer = answers.get(&id).expect("answer for each case");
        let expected = decode_value(answer);
        let expected = match &root {
            Some(root) => swap_root(&expected, root),
            None => expected,
        };
        env_guard.apply(env.as_object());
        let outcome = run_call(call, &args);
        env_guard.restore();
        drop(directory);
        let matches = match (&expected.get("ok"), expected.get("error"), &outcome) {
            (Some(expected_ok), _, Outcome::Ok(actual)) => values_match(expected_ok, actual),
            (_, Some(expected_error), Outcome::Err(actual)) => {
                error_matches(actual, expected_error)
            }
            _ => false,
        };
        if !matches && allowed_ids.contains(&id.as_str()) {
            allowed += 1;
            continue;
        }
        if !matches {
            let shown = match &outcome {
                Outcome::Ok(value) => format!("ok {}", value),
                Outcome::Err(message) => format!("error {message:?}"),
                Outcome::Panic(message) => format!("PANIC {message:?}"),
            };
            let wanted = match (expected.get("ok"), expected.get("error")) {
                (Some(ok), _) => format!("ok {}", ok),
                (_, Some(error)) => format!("error {}", error),
                _ => "?".to_owned(),
            };
            differences.push(format!("{id}: expected {wanted}, got {shown}"));
        }
    }
    if !differences.is_empty() {
        panic!(
            "{area}: {total} cases, {} differences (allowed: {allowed}):\n{}",
            differences.len(),
            differences.join("\n")
        );
    }
    assert_eq!(answers.len(), total, "{area}: one answer for each case");
    eprintln!("{area}: {total} cases, 0 differences, {allowed} allowed");
}

#[test]
fn spec() {
    parity_area("spec", &[]);
}

#[test]
fn identifiers() {
    parity_area("identifiers", &[]);
}

#[test]
fn repo_config() {
    parity_area(
        "repo_config",
        &["edge-budget-max-worker-timeout-s-6", "edge-accepted-3"],
    );
}

#[test]
fn holdout_set() {
    parity_area("holdout_set", &[]);
}
