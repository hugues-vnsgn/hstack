#![allow(dead_code)]
// SAFETY: every environment change in this test-only module runs under ENV_LOCK.
#![allow(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

static ENV_LOCK: Mutex<()> = Mutex::new(());

const WAIT_PREFIX: &str = "\u{0}WAIT:";

pub fn wait<T>(reason: &str) -> Result<T, String> {
    Err(format!("{WAIT_PREFIX}{reason}"))
}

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
            // SAFETY: all tests hold ENV_LOCK while they change the environment.
            unsafe {
                std::env::remove_var(key);
            }
        }
    }

    fn apply(&self, extra: Option<&Map<String, Value>>) {
        Self::clear();
        for (key, value) in fixed_env() {
            // SAFETY: all tests hold ENV_LOCK while they change the environment.
            unsafe {
                std::env::set_var(key, value);
            }
        }
        if let Some(extra) = extra {
            for (key, value) in extra {
                if let Some(text) = value.as_str() {
                    // SAFETY: all tests hold ENV_LOCK while they change the environment.
                    unsafe {
                        std::env::set_var(key, text);
                    }
                } else if value.is_null() {
                    // SAFETY: all tests hold ENV_LOCK while they change the environment.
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
            // SAFETY: all tests hold ENV_LOCK while they change the environment.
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

pub fn decode_value(value: &Value) -> Value {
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

pub fn swap_root(value: &Value, root: &str) -> Value {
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

pub fn bytes_value(bytes: &[u8]) -> Value {
    json!({ "$bytes": b64_encode(bytes) })
}

pub fn bytes_of(value: &Value) -> Vec<u8> {
    match value {
        Value::String(text) => text.as_bytes().to_vec(),
        Value::Object(map) if map.len() == 1 => match map.get("$bytes") {
            Some(Value::String(text)) => b64_decode(text),
            _ => panic!("not bytes: {value}"),
        },
        _ => panic!("not text or bytes: {value}"),
    }
}

pub fn path_text_value(bytes: &[u8]) -> Value {
    match std::str::from_utf8(bytes) {
        Ok(text) => Value::String(text.to_owned()),
        Err(_) => bytes_value(bytes),
    }
}

pub const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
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

pub fn b64_decode(text: &str) -> Vec<u8> {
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

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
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

pub fn values_match(expected: &Value, actual: &Value) -> bool {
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

pub fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => panic!("expected text, got {other}"),
    }
}

fn shared_piece(library: &str, input: &str) -> Option<String> {
    let chars: Vec<char> = input.chars().collect();
    for window in chars.windows(8) {
        let piece: String = window.iter().collect();
        if library.contains(&piece) {
            return Some(piece);
        }
    }
    None
}

fn error_kind_matches(class: &str, actual: &str) -> bool {
    match class {
        "UnicodeDecodeError" => {
            let lower = actual.to_lowercase();
            lower.contains("utf-8")
                || lower.contains("utf8")
                || lower.contains("codec can't decode")
                || lower.contains("invalid utf-8")
        }
        "RuntimeError" => {
            actual.contains("no such user")
                || actual.contains("home folder")
                || actual.contains("home directory")
                || actual.contains("Could not determine")
        }
        _ => !actual.is_empty(),
    }
}

fn error_matches(actual: &str, expected: &Value, file_texts: &[String]) -> Result<(), String> {
    let message = expected
        .get("message")
        .map(text_of)
        .expect("an error has a message");
    match expected.get("library") {
        Some(library) => {
            let shown = text_of(library);
            let prefix = message.strip_suffix(&shown).unwrap_or(&message);
            if !actual.starts_with(prefix) {
                return Err(format!("expected error prefix {prefix:?}"));
            }
            if !prefix.is_empty() {
                let tail = &actual[prefix.len()..];
                for text in file_texts {
                    if let Some(piece) = shared_piece(tail, text) {
                        return Err(format!(
                            "library part holds 8 characters or more of the file: {piece:?}"
                        ));
                    }
                }
            }
            if prefix.is_empty() {
                let class = expected.get("class").and_then(Value::as_str).unwrap_or("");
                if !error_kind_matches(class, actual) {
                    return Err(format!(
                        "error is not the expected kind {class}: {actual:?}"
                    ));
                }
            }
            Ok(())
        }
        None if actual == message => Ok(()),
        None => Err(format!("expected error {message:?}")),
    }
}

pub enum Outcome {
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

#[allow(clippy::type_complexity)]
fn run_call(
    call: &str,
    args: &Value,
    dispatch: &dyn Fn(&str, &Value) -> Result<Value, String>,
) -> Outcome {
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

pub fn arg<'a>(args: &'a Value, key: &str) -> &'a Value {
    args.get(key)
        .unwrap_or_else(|| panic!("missing argument {key}"))
}

pub fn arg_str<'a>(args: &'a Value, key: &str) -> &'a str {
    match arg(args, key) {
        Value::String(text) => text,
        other => panic!("{key} must be text, got {other}"),
    }
}

pub fn optional_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    match args.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text),
        Some(other) => panic!("{key} must be text or null, got {other}"),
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
        let bytes = if let Value::Object(map) = text {
            if let Some(Value::String(encoded)) = map.get("$bytes") {
                b64_decode(encoded)
            } else {
                bytes_of(text)
            }
        } else {
            bytes_of(text)
        };
        std::fs::write(&path, bytes).expect("write tree file");
    }
}

pub struct Report {
    pub total: usize,
    pub answers: usize,
    pub allowed: usize,
    pub skipped: usize,
    pub waits: Vec<(String, String)>,
    pub differences: Vec<String>,
}

impl Report {
    pub fn assert_clean(self, area: &str) {
        if self.answers != self.total {
            panic!("{area}: {} answers for {} cases", self.answers, self.total);
        }
        if !self.differences.is_empty() {
            let waits = if self.waits.is_empty() {
                String::new()
            } else {
                format!(
                    "\nwaits ({}): {}",
                    self.waits.len(),
                    self.waits
                        .iter()
                        .map(|(id, why)| format!("{id} ({why})"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            panic!(
                "{area}: {} cases, {} differences (allowed: {}, waits: {}){waits}:\n{}",
                self.total,
                self.differences.len(),
                self.allowed,
                self.waits.len(),
                self.differences.join("\n")
            );
        }
    }

    pub fn summary(&self, area: &str) -> String {
        let waits = if self.waits.is_empty() {
            String::new()
        } else {
            format!(
                ", {} waits: {}",
                self.waits.len(),
                self.waits
                    .iter()
                    .map(|(id, why)| format!("{id} ({why})"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let skipped = if self.skipped == 0 {
            String::new()
        } else {
            format!(", {} skipped", self.skipped)
        };
        format!(
            "{area}: {} cases, {} differences, {} allowed{skipped}{waits}",
            self.total,
            self.differences.len(),
            self.allowed
        )
    }
}

pub fn run_area(
    area: &str,
    allowed_ids: &[&str],
    dispatch: &dyn Fn(&str, &Value) -> Result<Value, String>,
    is_wait: &dyn Fn(&str, &Outcome) -> Option<String>,
) -> (Report, MutexGuard<'static, ()>) {
    run_area_with(area, allowed_ids, &[], dispatch, is_wait)
}

pub fn run_area_with(
    area: &str,
    allowed_ids: &[&str],
    overrides: &[(&str, Value)],
    dispatch: &dyn Fn(&str, &Value) -> Result<Value, String>,
    is_wait: &dyn Fn(&str, &Outcome) -> Option<String>,
) -> (Report, MutexGuard<'static, ()>) {
    run_area_with_skips(area, allowed_ids, overrides, &[], dispatch, is_wait)
}

pub fn run_area_with_skips(
    area: &str,
    allowed_ids: &[&str],
    overrides: &[(&str, Value)],
    skips: &[(&str, &str)],
    dispatch: &dyn Fn(&str, &Value) -> Result<Value, String>,
    is_wait: &dyn Fn(&str, &Outcome) -> Option<String>,
) -> (Report, MutexGuard<'static, ()>) {
    run_area_inner(area, allowed_ids, overrides, skips, dispatch, is_wait, true)
}

pub fn run_area_without_env(
    area: &str,
    dispatch: &dyn Fn(&str, &Value) -> Result<Value, String>,
    is_wait: &dyn Fn(&str, &Outcome) -> Option<String>,
) -> (Report, MutexGuard<'static, ()>) {
    run_area_inner(area, &[], &[], &[], dispatch, is_wait, false)
}

fn run_area_inner(
    area: &str,
    allowed_ids: &[&str],
    overrides: &[(&str, Value)],
    skips: &[(&str, &str)],
    dispatch: &dyn Fn(&str, &Value) -> Result<Value, String>,
    _is_wait: &dyn Fn(&str, &Outcome) -> Option<String>,
    isolate_env: bool,
) -> (Report, MutexGuard<'static, ()>) {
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
    let mut known_ids = std::collections::BTreeSet::new();
    for line in cases_text.lines() {
        let raw_case: Value = serde_json::from_str(line).expect("case is JSON");
        let id = raw_case
            .get("id")
            .and_then(Value::as_str)
            .expect("case has id");
        known_ids.insert(id.to_owned());
    }
    for (id, _) in overrides {
        assert!(
            known_ids.contains(*id),
            "override names a case that does not exist: {id}"
        );
    }
    for (id, _) in skips {
        assert!(
            known_ids.contains(*id),
            "skip names a case that does not exist: {id}"
        );
    }
    let lock = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let env_guard = isolate_env.then(EnvGuard::capture);
    let mut total = 0usize;
    let mut allowed = 0usize;
    let mut skipped = 0usize;
    let mut waits = Vec::new();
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
        if skips.iter().any(|(skip_id, _)| *skip_id == id) {
            skipped += 1;
            continue;
        }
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
        let mut file_texts = Vec::new();
        if let Some(root) = &root {
            args = swap_root(&args, root);
            env = swap_root(&env, root);
            if let Some(items) = &tree {
                tree = Some(swap_root(items, root));
            }
            if let Some(items) = &tree {
                collect_file_texts(items, &mut file_texts);
                plant_tree(Path::new(root), items);
            }
        }
        let answer = answers.get(&id).expect("answer for each case");
        let expected = decode_value(answer);
        let expected = match &root {
            Some(root) => swap_root(&expected, root),
            None => expected,
        };
        let override_value = overrides
            .iter()
            .find(|(override_id, _)| *override_id == id)
            .map(|(_, value)| {
                let decoded = decode_value(value);
                match &root {
                    Some(root) => swap_root(&decoded, root),
                    None => decoded,
                }
            });
        if let Some(guard) = &env_guard {
            guard.apply(env.as_object());
        }
        let outcome = run_call(call, &args, dispatch);
        if let Some(guard) = &env_guard {
            guard.restore();
        }
        drop(directory);
        let mut failure_note = None;
        let matches = if let Some(override_value) = &override_value {
            match (
                override_value.get("ok"),
                override_value.get("error"),
                &outcome,
            ) {
                (Some(expected_ok), _, Outcome::Ok(actual)) => values_match(expected_ok, actual),
                (_, Some(Value::String(expected_error)), Outcome::Err(actual)) => {
                    actual == expected_error
                }
                _ => false,
            }
        } else {
            match (&expected.get("ok"), expected.get("error"), &outcome) {
                (Some(expected_ok), _, Outcome::Ok(actual)) => values_match(expected_ok, actual),
                (_, Some(expected_error), Outcome::Err(actual)) => {
                    match error_matches(actual, expected_error, &file_texts) {
                        Ok(()) => true,
                        Err(reason) => {
                            failure_note = Some(reason);
                            false
                        }
                    }
                }
                _ => false,
            }
        };
        if matches {
            continue;
        }
        if let Some(reason) = failure_note {
            let shown = match &outcome {
                Outcome::Ok(value) => format!("ok {}", truncate(&value.to_string())),
                Outcome::Err(message) => {
                    format!("error {}", truncate(&format!("{message:?}")))
                }
                Outcome::Panic(message) => {
                    format!("PANIC {}", truncate(&format!("{message:?}")))
                }
            };
            differences.push(format!("{id}: {reason}; got {shown}"));
            continue;
        }
        if let Outcome::Err(message) = &outcome
            && let Some(reason) = message.strip_prefix(WAIT_PREFIX)
        {
            waits.push((id, reason.to_owned()));
            continue;
        }
        if allowed_ids.contains(&id.as_str()) {
            allowed += 1;
            continue;
        }
        let shown = match &outcome {
            Outcome::Ok(value) => format!("ok {}", truncate(&value.to_string())),
            Outcome::Err(message) => format!("error {}", truncate(&format!("{message:?}"))),
            Outcome::Panic(message) => format!("PANIC {}", truncate(&format!("{message:?}"))),
        };
        let wanted = if let Some(override_value) = &override_value {
            truncate(&override_value.to_string())
        } else if let Some(ok) = expected.get("ok") {
            format!("ok {}", truncate(&ok.to_string()))
        } else if let Some(error) = expected.get("error") {
            format!("error {}", truncate(&error.to_string()))
        } else {
            "?".to_owned()
        };
        differences.push(format!("{id}: expected {wanted}, got {shown}"));
    }
    let report = Report {
        total,
        answers: answers.len(),
        allowed,
        skipped,
        waits,
        differences,
    };
    (report, lock)
}

fn collect_file_texts(tree: &Value, out: &mut Vec<String>) {
    let Value::Array(entries) = tree else {
        return;
    };
    for entry in entries {
        let Value::Object(record) = entry else {
            continue;
        };
        let Some(text) = record.get("text") else {
            continue;
        };
        match text {
            Value::String(text) => out.push(text.clone()),
            other => out.push(String::from_utf8_lossy(&bytes_of(other)).into_owned()),
        }
    }
}

fn truncate(text: &str) -> String {
    if text.chars().count() <= 400 {
        text.to_owned()
    } else {
        format!("{}…", text.chars().take(400).collect::<String>())
    }
}
