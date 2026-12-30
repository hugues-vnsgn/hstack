//! Starts both tools as a run does, in the real cage, with a stand-in for `claude` and `agy`.
//!
//! What a tool can answer is asked in `tests/drivers_parity.rs`. Here it counts what a tool gets,
//! what it leaves on the disk and what becomes of the login.

mod answers;
mod claude_login;
mod design;
mod login;
mod requests;
#[allow(dead_code, reason = "it is a program of its own")]
mod stand_in;
mod whole_requests;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::sync::OnceLock;
use std::{env, fs};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::*;
use crate::os::cage::CLAUDE_LOGIN;
use crate::os::testing::{Recorded, has_cage, make_link, set_mode, soon, with_names};
use crate::text::json;

const LOGIN: &str = ".gemini/antigravity-cli/antigravity-oauth-token";
const OLD_LOGIN: &str = r#"{"access_token": "old"}"#;
const NEW_LOGIN: &str = r#"{"access_token": "new", "expires_at": 1}"#;
/// It has the form of a token of GitHub, so it must never show.
const SECRET: &str = concat!("ghp", "_abcdefghijklmnopqrstuvwxyz0123456789");

/// The program that `stand_in.rs` becomes. It is built once for each content of that file.
pub(crate) fn stand_in() -> &'static Path {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    PROGRAM.get_or_init(|| {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/drivers/tests/stand_in.rs");
        let hash = Sha256::digest(include_str!("stand_in.rs"));
        let own = env::current_exe().unwrap();
        let folder = own.ancestors().nth(3).expect("cargo has a target folder");
        let program = folder.join(format!(
            "stand-in-{:x}",
            u64::from_be_bytes(hash[..8].try_into().unwrap())
        ));
        if !program.exists() {
            let scratch = tempfile::tempdir_in(folder).unwrap();
            let built = scratch.path().join("stand-in");
            let mut rustc = StdCommand::new("rustc");
            rustc.args([
                "--edition",
                "2024",
                "--crate-name",
                "stand_in",
                "-A",
                "warnings",
                "-o",
            ]);
            let done = rustc
                .arg(&built)
                .arg(&source)
                .output()
                .expect("rustc starts");
            assert!(
                done.status.success(),
                "{}",
                String::from_utf8_lossy(&done.stderr)
            );
            fs::rename(built, &program).unwrap();
        }
        program
    })
}

/// What a test asks of a worker.
#[derive(Clone)]
struct Task {
    role: &'static str,
    driver: DriverName,
    vendor: Vendor,
    model: String,
    effort: &'static str,
    brief: String,
    max_turns: u64,
    max_budget_usd: f64,
    timeout_s: u64,
    read_only_dirs: Vec<PathBuf>,
    cwd: PathBuf,
    toolchain: PathBuf,
    home: PathBuf,
    claude_login: LoginStore,
    attempt: PathBuf,
}

/// The folders of one worker, with an owner who is logged in to both tools.
struct Rig {
    _folder: Option<TempDir>,
    root: PathBuf,
    /// What [`whole_requests::compare`] compares with.
    recorded: Option<Recorded>,
}

impl Rig {
    fn new() -> Self {
        let folder = crate::os::testing::test_tempdir("rig-");
        let root = resolve(folder.path());
        let rig = Self {
            _folder: Some(folder),
            root,
            recorded: None,
        };
        fs::create_dir(rig.at("toolchain")).unwrap();
        set_mode(&rig.at("toolchain"), 0o755);
        for name in ["claude", "agy"] {
            make_link(stand_in(), &rig.at("toolchain").join(name));
        }
        rig.reset();
        rig
    }

    /// With the answers of 0.3.1 to the questions of this test.
    fn recorded(test: &str) -> Self {
        let recorded = Some(Recorded::of(&format!("drivers/{test}")));
        Self {
            recorded,
            ..Self::new()
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// The value as it is on each computer.
    fn plain(&self, value: &Value) -> Value {
        let names = [
            (stand_in(), "$STAND_IN"),
            (&self.root, "$ROOT"),
            (Path::new(SECRET), "$SECRET"),
        ];
        with_names(value, &names.map(|(from, to)| (from.to_str().unwrap(), to)))
    }

    /// Takes away what an earlier worker changed.
    fn reset(&self) {
        for name in ["home", "clone", "attempt"] {
            let _ = fs::remove_dir_all(self.at(name));
        }
        self.write("home/.claude.json", "{}");
        self.write(&format!("home/{LOGIN}"), OLD_LOGIN);
        self.write("clone/a.txt", "a\n");
        self.make_dirs(&self.at("attempt/tmp/stage"));
        self.stage("usage.stdout", &usage(0.5, 0.5));
    }

    fn make_dirs(&self, path: &Path) {
        fs::create_dir_all(path).unwrap();
        let mut current = Some(path);
        while let Some(dir) = current {
            if dir.starts_with(&self.root) && !dir.is_symlink() {
                set_mode(dir, 0o755);
            }
            if dir == self.root {
                break;
            }
            current = dir.parent();
        }
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.at(name);
        self.make_dirs(path.parent().unwrap());
        fs::write(&path, text).unwrap();
        set_mode(&path, 0o644);
    }

    fn read_rules(&self, stem: &str) -> String {
        for extension in ["sb", "bwrap"] {
            let name = format!("attempt/{stem}.{extension}");
            if self.at(&name).is_file() {
                return self.read(&name);
            }
        }
        panic!("no rules file for {stem}");
    }

    fn child_pid(&self, driver: DriverName) -> u32 {
        let name = format!("attempt/{}.child", driver.as_str());
        let path = self.at(&name);
        assert!(soon(|| path.is_file()), "no child record {name}");
        let text = fs::read_to_string(&path).unwrap();
        let record: Value = serde_json::from_str(&text).unwrap();
        u32::try_from(record["pid"].as_u64().unwrap()).unwrap()
    }

    fn read(&self, name: &str) -> String {
        let path = self.at(name);
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }

    /// Gives the stand-in an order. See `stand_in.rs`.
    fn stage(&self, name: &str, text: &str) {
        self.write(&format!("attempt/tmp/stage/{name}"), text);
    }

    /// What the stand-in wrote down.
    fn seen(&self, name: &str) -> String {
        self.read(&format!("attempt/tmp/stage/{name}"))
    }

    fn has_started(&self, act: &str) -> bool {
        self.at(&format!("attempt/tmp/stage/{act}.pid")).exists()
    }

    fn tools(&self) -> WorkerTools {
        WorkerTools {
            toolchain: self.at("toolchain"),
            user_home: self.at("home"),
            claude_login: CLAUDE_LOGIN,
        }
    }

    fn task(&self, role: &'static str, driver: DriverName, vendor: Vendor) -> Task {
        let model = match vendor {
            Vendor::Anthropic => "claude-opus-5-5",
            Vendor::Google => "gemini-4-neon",
        };
        Task {
            role,
            driver,
            vendor,
            model: model.to_owned(),
            effort: "high",
            brief: "---\nname: unit\n---\nfix the bug\n".to_owned(),
            max_turns: 12,
            max_budget_usd: 1.5,
            timeout_s: 60,
            read_only_dirs: Vec::new(),
            cwd: self.at("clone"),
            toolchain: self.at("toolchain"),
            home: self.at("home"),
            claude_login: CLAUDE_LOGIN,
            attempt: self.at("attempt"),
        }
    }

    fn builder(&self, driver: DriverName) -> Task {
        self.task("builder", driver, Vendor::Anthropic)
    }

    fn verifier(&self, driver: DriverName) -> Task {
        let vendor = match driver {
            DriverName::Claude => Vendor::Anthropic,
            DriverName::Agy => Vendor::Google,
        };
        self.task("verifier", driver, vendor)
    }
}

/// A result of any role as JSON.
type Answer = Result<Value, DriverError>;

impl Task {
    fn run(&self, on_beat: OnBeat<'_>) -> Answer {
        let model: ModelName = self.model.parse().unwrap();
        let effort: EffortLevel = self.effort.parse().unwrap();
        let tools = WorkerTools {
            toolchain: self.toolchain.clone(),
            user_home: self.home.clone(),
            claude_login: self.claude_login,
        };
        let timeout = Duration::from_secs(self.timeout_s);
        let request = BuilderRequest {
            brief: &self.brief,
            cwd: &self.cwd,
            model: &model,
            effort,
            max_turns: self.max_turns.try_into().unwrap(),
            max_budget_usd: self.max_budget_usd,
            timeout,
            artifact_dir: &self.attempt,
            on_beat: Some(on_beat),
            read_only_dirs: &self.read_only_dirs,
        };
        let result = if self.role == "builder" {
            let driver = make_builder_driver(self.driver, self.vendor, tools)?;
            serde_json::to_value(driver.run_builder(&request)?)
        } else if self.role == "designer" {
            let driver = make_builder_driver(self.driver, self.vendor, tools)?;
            serde_json::to_value(driver.run_design(&request)?)
        } else {
            let driver = make_verifier_driver(self.driver, self.vendor, tools)?;
            serde_json::to_value(driver.run_verifier(&VerifierRequest {
                brief: &self.brief,
                cwd: &self.cwd,
                model: &model,
                effort,
                timeout,
                artifact_dir: &self.attempt,
                on_beat: Some(on_beat),
                read_only_dirs: &self.read_only_dirs,
            })?)
        };
        Ok(result.unwrap())
    }

    /// Runs the worker, and calls `act` once while it runs.
    fn run_while(&self, act: impl Fn()) -> Value {
        let is_new = RefCell::new(true);
        let result = self.run(&|_| {
            if is_new.replace(false) {
                act();
            }
        });
        result.unwrap()
    }

    fn finish(&self) -> Value {
        self.run(&|_| ()).unwrap()
    }
}

/// What `agy usage` writes if so much is left for the models of both vendors.
pub(crate) fn usage(google: f64, anthropic: f64) -> String {
    let bucket = |id: &str, left: f64| json!([{"id": id, "remaining_fraction": left, "reset_time": "2026-12-19T00:00:00Z"}]);
    let groups = json!([
        {"name": "Claude and GPT models", "buckets": bucket("claude-5h", anthropic)},
        {"name": "Gemini Models", "buckets": bucket("gemini-5h", google)},
    ]);
    json!({"command": {"data": {"groups": groups}}}).to_string()
}

fn pass() -> Value {
    json!({"verdict": "PASS", "findings": [], "unchecked": []})
}

/// The last event of a `claude` that did its work, with other fields.
fn claude_result(more: Value) -> String {
    let mut event = json!({
        "type": "result", "subtype": "success", "is_error": false, "result": "done",
        "total_cost_usd": 0.42, "num_turns": 7, "session_id": "sess-1", "permission_denials": [],
    });
    let Value::Object(more) = more else {
        panic!("the fields are an object");
    };
    event.as_object_mut().unwrap().extend(more);
    format!("{event}\n")
}

/// The events of an `agy` in plan mode that did its work.
fn agy_result(answer: &Value) -> String {
    let init = json!({"expanded_commands": [{"name": "plan", "type": "system"}]});
    let result = json!({"status": "SUCCESS", "structured_output": answer, "denied_actions": [],
        "num_turns": 3});
    let events = [
        json!({"event": "init", "conversation_id": "conv-9", "init": init}),
        json!({"event": "result", "result": result}),
    ];
    events.map(|event| format!("{event}\n")).concat()
}
