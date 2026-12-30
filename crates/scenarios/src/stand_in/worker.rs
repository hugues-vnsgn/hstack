//! `claude` and `agy`.
//!
//! The cage of a worker lets it read its login file, so the login file carries the plan of the
//! scenario. `attempts` maps the name of an attempt folder, such as `builder-2`, to one step. A
//! worker writes what it was started with to its own temporary folder, which stays on disk.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use factory_scenarios::claude_login::{self, Reader};
use serde_json::{Map, Value, json};

use crate::hold::hold;

const AGY_DIR: &str = ".gemini/antigravity-cli";
const AGY_LOGIN: &str = "antigravity-oauth-token";
const AGY_NEW_LOGIN: &str = "antigravity-oauth-token-unified";
const AGY_LOGIN_MARKER: &str = "antigravity-oauth-token-unified-session";
const QUOTA_GROUPS: [&str; 2] = ["Gemini Models", "Claude and GPT models"];

pub fn added_by_the_system(name: &str) -> bool {
    matches!(name, "PWD" | "OLDPWD" | "SHLVL" | "_")
        || name.starts_with("__CF")
        || (cfg!(target_os = "linux")
            && matches!(
                name,
                "HTTPS_PROXY"
                    | "HTTP_PROXY"
                    | "https_proxy"
                    | "http_proxy"
                    | "NO_PROXY"
                    | "no_proxy"
            ))
}

/// Checks that the cage gives a worker all six proxy variables in the right form. Once is enough.
fn check_linux_proxies() {
    if !cfg!(target_os = "linux") {
        return;
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let vars: BTreeMap<String, String> = std::env::vars().collect();
        let get = |name: &str| {
            vars.get(name)
                .unwrap_or_else(|| panic!("the worker has no {name}"))
        };
        let upper = get("HTTP_PROXY");
        assert_eq!(
            get("http_proxy"),
            upper,
            "http_proxy does not match HTTP_PROXY"
        );
        let https = get("HTTPS_PROXY");
        assert_eq!(
            get("https_proxy"),
            https,
            "https_proxy does not match HTTPS_PROXY"
        );
        for value in [upper, https] {
            let port = value
                .strip_prefix("http://127.0.0.1:")
                .unwrap_or_else(|| panic!("proxy has the wrong form: {value}"));
            assert!(
                !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()),
                "proxy has the wrong form: {value}"
            );
        }
        let no_proxy = get("NO_PROXY");
        assert_eq!(
            get("no_proxy"),
            no_proxy,
            "no_proxy does not match NO_PROXY"
        );
        assert!(
            no_proxy.split(',').any(|host| host == "localhost")
                && no_proxy.split(',').any(|host| host == "127.0.0.1"),
            "NO_PROXY has the wrong form: {no_proxy}"
        );
    });
}

fn env_path(name: &str) -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os(name).with_context(|| format!("{name} is not set"))?,
    ))
}

/// The login that `agy` looks for: the new one when the empty marker file is there, else the old.
///
/// On Linux a real `agy` that can reach the password store of the desktop does not look for the
/// marker. In a cage, which the proxy shows, it cannot.
fn agy_login(home: &Path) -> PathBuf {
    let folder = home.join(AGY_DIR);
    let is_set = |name| std::env::var_os(name).is_some();
    let sees_passwords =
        cfg!(target_os = "linux") && !is_set("HTTPS_PROXY") && !is_set("XDG_RUNTIME_DIR");
    if !sees_passwords && folder.join(AGY_LOGIN_MARKER).exists() {
        folder.join(AGY_NEW_LOGIN)
    } else {
        folder.join(AGY_LOGIN)
    }
}

/// The name of the attempt folder, which holds the temporary folder of a caged worker.
fn attempt() -> Result<String> {
    let tmp = env_path("TMPDIR")?;
    let folder = tmp.parent().and_then(Path::file_name).unwrap_or_default();
    Ok(folder.to_string_lossy().into_owned())
}

fn text(step: &Value, key: &str) -> Option<String> {
    step[key].as_str().map(str::to_owned)
}

fn exit_code(step: &Value) -> Result<u8> {
    Ok(u8::try_from(step["exit"].as_u64().unwrap_or(0))?)
}

fn merge(mut base: Value, extra: &Value) -> Value {
    if let (Some(base), Some(extra)) = (base.as_object_mut(), extra.as_object()) {
        base.extend(extra.clone());
    }
    base
}

fn call(args: &[String], stdin: &str) -> Result<Value> {
    let env: BTreeMap<String, String> = std::env::vars()
        .filter(|(name, _)| !added_by_the_system(name))
        .collect();
    let mut entries: Vec<String> = fs::read_dir(".")?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_>>()?;
    entries.sort();
    let cwd = std::env::current_dir()?;
    Ok(json!({"args": args, "cwd": cwd, "cwd_entries": entries, "env": env, "stdin": stdin}))
}

fn record(args: &[String], stdin: &str) -> Result<()> {
    check_linux_proxies();
    let path = env_path("TMPDIR")?.join("call.json");
    fs::write(path, serde_json::to_vec_pretty(&call(args, stdin)?)?)?;
    Ok(())
}

fn edit(edits: &Map<String, Value>) -> Result<()> {
    for (path, content) in edits {
        let path = Path::new(path);
        if content.is_null() {
            fs::remove_file(path)?;
            continue;
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(path, content.as_str().context("an edit is a text or null")?)?;
    }
    Ok(())
}

fn try_one(probe: &Value) -> Result<bool> {
    let place = |key: &str| probe[key].as_str().map(PathBuf::from);
    if let Some(path) = place("read") {
        return Ok(if path.is_dir() {
            fs::read_dir(path).is_ok()
        } else {
            fs::read(path).is_ok()
        });
    }
    if let Some(path) = place("write") {
        let opened = fs::OpenOptions::new().append(true).create(true).open(path);
        return Ok(opened.and_then(|mut file| file.write_all(b"\n")).is_ok());
    }
    if let Some(path) = place("run") {
        return Ok(Command::new(path).output().is_ok());
    }
    if let (Some(from), Some(to)) = (place("move"), place("to")) {
        return Ok(fs::rename(from, to).is_ok());
    }
    if let Some(port) = probe["connect"].as_u64() {
        let address = ("127.0.0.1", u16::try_from(port)?);
        return Ok(std::net::TcpStream::connect(address).is_ok());
    }
    bail!("unknown probe {probe}")
}

/// Do what every worker does in the same way: edits, probes of the cage, and waiting.
fn work(step: &Value) -> Result<()> {
    if let Some(edits) = step["edits"].as_object() {
        edit(edits)?;
    }
    if let Some(folder) = step["closes"].as_str() {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o000))?;
    }
    if let Some(probes) = step["probes"].as_object() {
        let mut found = Map::new();
        for (name, probe) in probes {
            let answer = if try_one(probe)? { "allowed" } else { "denied" };
            found.insert(name.clone(), json!(answer));
        }
        fs::write(
            env_path("TMPDIR")?.join("probes.json"),
            serde_json::to_vec(&found)?,
        )?;
    }
    std::io::stdout().flush()?;
    if step["hold"] == true {
        if step["keeps_login"] == true {
            let login = agy_login(&env_path("HOME")?);
            std::thread::spawn(move || {
                loop {
                    // The folder can go away between the two calls.
                    let _ = login.parent().map(fs::create_dir_all);
                    let _ = fs::write(&login, "{}");
                }
            });
        }
        hold(&env_path("TMPDIR")?, None)?;
    }
    Ok(())
}

pub fn claude(args: &[String]) -> Result<u8> {
    let home = env_path("HOME")?;
    let is_worker = args.iter().any(|arg| arg == "--output-format");
    let reader = if is_worker {
        Reader::Worker
    } else {
        Reader::User
    };
    let mut state = claude_login::read(&home, reader)?;
    if args.first().is_some_and(|arg| arg == "--version") {
        println!("2.1.400 (Claude Code)");
        return exit_code(&state["version"]);
    }
    let mut stdin = String::new();
    std::io::stdin().read_to_string(&mut stdin)?;
    if !is_worker {
        return renew(args, &stdin, &home, &mut state);
    }
    record(args, &stdin)?;
    let name = attempt()?;
    let step = &state["attempts"][name.as_str()];
    if let Some(tool) = text(step, "tool") {
        let input = json!({"file_path": std::env::current_dir()?.join("src/app.txt")});
        let block = json!({"type": "tool_use", "name": tool, "input": input});
        println!(
            "{}",
            json!({"type": "assistant", "message": {"content": [block]}})
        );
    }
    let review = args.iter().any(|arg| arg == "--restricted");
    let design = is_design(&name);
    let test_step = is_test(&name);
    let read_only = review || design;
    work(&if read_only || test_step {
        step.clone()
    } else {
        merge(usual_edit(), step)
    })?;
    if let Some(raw) = text(step, "stdout") {
        print!("{raw}");
        eprint!("{}", text(step, "stderr").unwrap_or_default());
        return exit_code(step);
    }
    let mut answer = json!({
        "type": "result", "subtype": "success", "is_error": false, "result": "done",
        "total_cost_usd": 0.25, "num_turns": 4, "session_id": "claude-session",
        "permission_denials": [], "api_error_status": null,
    });
    if design {
        let said = design_answer(step);
        answer["result"] = json!(serde_json::to_string(&said)?);
        answer["structured_output"] = said;
    } else if review {
        answer["structured_output"] = verdict(step);
    }
    if state["login"] == "ended" || step["login"] == "ended" {
        let refused = json!({"is_error": true, "result": "Failed to authenticate.",
            "api_error": "no_credential"});
        println!("{}", merge(answer, &refused));
        return Ok(1);
    }
    println!("{}", merge(answer, &step["result"]));
    eprint!("{}", text(step, "stderr").unwrap_or_default());
    exit_code(step)
}

fn usual_edit() -> Value {
    json!({"edits": {"src/app.txt": "hello world\n"}})
}

fn is_design(name: &str) -> bool {
    name.starts_with("design")
}

fn is_test(name: &str) -> bool {
    name.starts_with("test")
}

fn is_build(name: &str) -> bool {
    name.starts_with("builder") || name.starts_with("build")
}

fn default_design() -> Value {
    json!({
        "files": [{
            "path": "src/design.txt",
            "change": "add",
            "why": "Add the planned behavior."
        }],
        "data": "No new types, tables or messages.",
        "tests": [{
            "path": "tests/design.test.txt",
            "proves": "Checks the planned behavior."
        }],
        "risks": "none"
    })
}

fn design_answer(step: &Value) -> Value {
    match step.get("design") {
        Some(value) if !value.is_null() => value.clone(),
        _ => default_design(),
    }
}

fn verdict(step: &Value) -> Value {
    merge(
        json!({"verdict": "PASS", "findings": [], "unchecked": []}),
        &step["verdict"],
    )
}

/// The one `claude` that runs outside the cage. Only it can save a new login.
fn renew(args: &[String], stdin: &str, home: &Path, state: &mut Value) -> Result<u8> {
    let log = home.join("renewals.jsonl");
    let mut log = fs::OpenOptions::new().append(true).create(true).open(log)?;
    writeln!(log, "{}", call(args, stdin)?)?;
    if state["renewal"] == "waits" {
        hold(home, None)?;
    }
    if state["renewal"] == "fails" {
        println!("Not logged in. Please run /login");
        return Ok(1);
    }
    state["login"] = json!("ok");
    claude_login::write(home, state)?;
    println!("ok");
    Ok(0)
}

pub fn agy(args: &[String]) -> Result<u8> {
    let home = env_path("HOME")?;
    let login = agy_login(&home);
    let bytes = match fs::read(&login) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("Not logged in. Please log in to agy.");
            return Ok(1);
        }
        Err(error) => return Err(error.into()),
    };
    let state: Value = serde_json::from_slice(&bytes)
        .with_context(|| format!("cannot read {}", login.display()))?;
    match args.first().map(String::as_str) {
        Some("--version") => {
            println!("agy 1.7.0");
            return exit_code(&state["version"]);
        }
        Some("usage") => return usage(&state),
        Some("-p") => {}
        _ => bail!("unknown arguments {args:?}"),
    }
    record(args, "")?;
    let name = attempt()?;
    let step = &state["attempts"][name.as_str()];
    let design = is_design(&name);
    let builder = is_build(&name);
    let test_step = is_test(&name);
    let builds = builder || test_step;
    if !builds {
        let plan = json!({"expanded_commands": [{"name": "plan", "type": "system"}]});
        let init = if step["init"].is_null() {
            &plan
        } else {
            &step["init"]
        };
        println!("{}", json!({"event": "init", "init": init}));
    }
    work(&if builder {
        merge(usual_edit(), step)
    } else {
        step.clone()
    })?;
    if step["refresh_login"] == true {
        let mut fresh = state.clone();
        fresh["refreshed"] = json!(true);
        fs::write(&login, serde_json::to_vec(&fresh)?)?;
    }
    if let Some(raw) = text(step, "stdout") {
        print!("{raw}");
        eprint!("{}", text(step, "stderr").unwrap_or_default());
        return exit_code(step);
    }
    let mut answer = json!({"status": "SUCCESS", "num_turns": 3, "denied_actions": []});
    if design {
        answer["structured_output"] = design_answer(step);
    } else if !builds {
        answer["structured_output"] = verdict(step);
    }
    let answer = merge(answer, &step["result"]);
    println!(
        "{}",
        json!({"event": "result", "conversation_id": "agy-session", "result": answer})
    );
    eprint!("{}", text(step, "stderr").unwrap_or_default());
    exit_code(step)
}

fn usage(state: &Value) -> Result<u8> {
    let step = &state["attempts"][attempt()?.as_str()]["quota"];
    let left = step
        .as_f64()
        .or_else(|| state["quota"].as_f64())
        .unwrap_or(1.0);
    if left < 0.0 {
        println!("usage is not available");
        return Ok(1);
    }
    let groups: Vec<Value> = QUOTA_GROUPS
        .iter()
        .map(|name| {
            let bucket = json!({"id": "weekly", "remaining_fraction": left, "reset_time": "soon"});
            json!({"name": name, "buckets": [bucket]})
        })
        .collect();
    println!("{}", json!({"command": {"data": {"groups": groups}}}));
    Ok(0)
}
