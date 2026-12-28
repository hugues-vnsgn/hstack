//! What the tests of other modules need from the system, so that they stay free of its calls.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

pub(crate) use rustix::process::Signal;
use rustix::process::{Pid, getuid, kill_process, kill_process_group, test_kill_process_group};
use serde_json::Value;

use crate::os::unix::group_id;

/// A folder that a check can write to only if its repo allows it.
pub(crate) const SHARED_TMP: &str = "/private/tmp";

/// A call of Python with the `factory` package of 0.3.1, which is the reference of this crate.
///
/// `script` finds the further arguments in `sys.argv[1:]`.
pub(crate) fn python(script: &str) -> Command {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    let program = PROGRAM.get_or_init(|| {
        let own = std::env::current_exe().expect("a test has a program");
        // An environment of its own, because `check-all.sh` keeps the tools for Python in another.
        let environment = own.ancestors().nth(3).expect("cargo has a target folder");
        let done = Command::new("uv")
            .args(["run", "--locked", "--no-dev", "python", "-c"])
            .arg("import factory, sys; print(sys.executable)")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env("UV_PROJECT_ENVIRONMENT", environment.join("python-0.3.1"))
            .output()
            .expect("uv starts");
        let complaint = String::from_utf8_lossy(&done.stderr);
        assert!(done.status.success(), "{complaint}");
        String::from_utf8_lossy(&done.stdout).trim().into()
    });
    let mut command = Command::new(program);
    command.args(["-B", "-c", script]);
    command
}

/// What a script for [`python`] prints as JSON when it gets `given` as JSON.
pub(crate) fn ask_python(script: &str, given: &Value) -> Value {
    let done = python(script)
        .arg(given.to_string())
        .output()
        .expect("Python starts");
    let complaint = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{complaint}");
    serde_json::from_slice(&done.stdout).expect("the script prints JSON")
}

/// The answers of 0.3.1 to the questions of one test, in their order.
///
/// They lie in `tests/recorded`, one on each line. `HSTACK_RECORD=1` asks 0.3.1 again.
pub(crate) struct Recorded {
    file: PathBuf,
    pub(crate) is_new: bool,
    answers: RefCell<VecDeque<Value>>,
}

impl Recorded {
    pub(crate) fn of(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recorded");
        let file = folder.join(format!("{name}.jsonl"));
        let is_new = std::env::var_os("HSTACK_RECORD").is_some();
        let lines = if is_new {
            String::new()
        } else {
            fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()))
        };
        let read = |line| serde_json::from_str(line).expect("a line is JSON");
        let answers = RefCell::new(lines.lines().map(read).collect());
        Self {
            file,
            is_new,
            answers,
        }
    }

    /// The next answer. `ask` gets it from 0.3.1.
    pub(crate) fn next(&self, ask: impl FnOnce() -> Value) -> Value {
        if self.is_new {
            let answer = ask();
            self.answers.borrow_mut().push_back(answer.clone());
            return answer;
        }
        let next = self.answers.borrow_mut().pop_front();
        next.unwrap_or_else(|| panic!("no answer is left in {}", self.file.display()))
    }

    /// Compares `ours` with the next answer.
    pub(crate) fn check(&self, about: &str, ours: &Value, ask: impl FnOnce() -> Value) {
        if let Some(difference) = difference(ours, &self.next(ask)) {
            panic!("{about}: {difference}");
        }
    }
}

impl Drop for Recorded {
    fn drop(&mut self) {
        if thread::panicking() {
            return;
        }
        let answers = self.answers.get_mut();
        if self.is_new {
            let lines: String = answers.iter().map(|answer| format!("{answer}\n")).collect();
            fs::write(&self.file, lines).expect("the folder is there");
        } else {
            let left = answers.len();
            assert_eq!(left, 0, "answers left in {}", self.file.display());
        }
    }
}

/// Where two values begin to differ.
fn difference(ours: &Value, expected: &Value) -> Option<String> {
    let inside = |at: String, pair: (Option<&Value>, Option<&Value>)| match pair {
        (Some(ours), Some(expected)) => {
            difference(ours, expected).map(|found| format!("{at} {found}"))
        }
        (ours, expected) => Some(format!("{at}\n    ours {ours:?}\n recorded {expected:?}")),
    };
    match (ours, expected) {
        _ if ours == expected => None,
        (Value::Object(one), Value::Object(other)) => {
            let mut names = one.keys().chain(other.keys());
            names.find_map(|name| inside(name.clone(), (one.get(name), other.get(name))))
        }
        (Value::Array(one), Value::Array(other)) => (0..one.len().max(other.len()))
            .find_map(|at| inside(format!("[{at}]"), (one.get(at), other.get(at)))),
        _ => Some(format!("\n    ours {ours}\n recorded {expected}")),
    }
}

/// The value with a name in the place of each text that differs between two runs or computers.
pub(crate) fn with_names(value: &Value, names: &[(&str, &str)]) -> Value {
    let named = |text: &str| {
        names
            .iter()
            .fold(text.to_owned(), |text, (from, to)| text.replace(from, to))
    };
    match value {
        Value::String(text) => named(text).into(),
        Value::Array(items) => items.iter().map(|item| with_names(item, names)).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (named(name), with_names(value, names)))
            .collect(),
        other => other.clone(),
    }
}

/// A profile without what differs on each computer: the folders above `folders`, and the user's
/// number.
pub(crate) fn portable(profile: &str, folders: &[&Path]) -> String {
    #[cfg(target_os = "macos")]
    use crate::os::macos::SYSTEM_METADATA;
    #[cfg(not(target_os = "macos"))]
    const SYSTEM_METADATA: [&str; 0] = [];

    let mut text = profile.to_owned();
    let above = folders.iter().flat_map(|folder| folder.ancestors().skip(1));
    for folder in above.filter_map(Path::to_str) {
        if !SYSTEM_METADATA.contains(&folder) {
            text = text.replace(&format!(" (literal \"{folder}\")"), "");
        }
    }
    let user = format!("messages/{}\"", getuid().as_raw());
    text.replace(&user, "messages/{user}\"")
}

/// `text` with a byte in the place of each `?` that is no UTF-8.
pub(crate) fn no_text(text: &str) -> OsString {
    let odd = |byte| if byte == b'?' { 0xff } else { byte };
    let bytes: Vec<u8> = text.bytes().map(odd).collect();
    OsStr::from_bytes(&bytes).to_owned()
}

/// Starts one test of this program as a process of its own, to stand in for an hStack that someone
/// stops or kills. The test is `#[ignore]`, and it finds its job in the variables that the caller
/// adds. `module` is what `module_path!()` gives there.
pub(crate) fn another_hstack(module: &str, test: &str) -> Command {
    let own = std::env::current_exe().expect("a test has a program");
    let (_, module) = module.split_once("::").expect("a module lies in a crate");
    let mut command = Command::new(own);
    command.args(["--exact", &format!("{module}::{test}"), "--ignored"]);
    command.args(["--nocapture", "--quiet"]);
    command.stdin(Stdio::null()).stdout(Stdio::null());
    command
}

/// Asks again until the answer is yes, for at most 20 seconds.
pub(crate) fn soon(mut is_so: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while !is_so() {
        if started.elapsed() > Duration::from_secs(20) {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    true
}

/// The number in a file that a started script writes, once it is there.
pub(crate) fn number_in(file: &Path) -> u32 {
    let read = || fs::read_to_string(file).ok()?.trim().parse().ok();
    assert!(soon(|| read().is_some()), "no number in {}", file.display());
    read().expect("it was there a moment ago")
}

/// Ends a process group that a test started, whatever becomes of the test.
pub(crate) struct EndsGroup(pub(crate) u32);

impl Drop for EndsGroup {
    fn drop(&mut self) {
        if let Some(group) = group_id(self.0) {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

pub(crate) fn group_runs(group: u32) -> bool {
    group_id(group).is_some_and(|group| test_kill_process_group(group).is_ok())
}

pub(crate) fn send(signal: Signal, to: &Child) {
    kill_process(Pid::from_child(to), signal).expect("it runs");
}

/// Whether hStack can confine a program here. A test that needs it ends early if not, and says so.
pub(crate) fn has_cage() -> bool {
    if !crate::os::cage::IS_SUPPORTED {
        not_run("this system has no cage yet");
    }
    crate::os::cage::IS_SUPPORTED
}

/// Says that a test did not run. `eprintln!` would not do, because `cargo test` hides its text when
/// the test passes.
pub(crate) fn not_run(reason: &str) {
    let test = thread::current();
    let test = test.name().unwrap_or("a test");
    let _ = writeln!(std::io::stderr(), "NOT RUN: {test}: {reason}");
}

/// Makes a link with the name `link` that leads to `target`, which need not exist.
pub(crate) fn make_link(target: &Path, link: &Path) {
    symlink(target, link).expect("the folder takes a link");
}

/// Writes a script that the system can start, to stand in for a tool such as `gh`.
pub(crate) fn write_program(path: &Path, script: &str) {
    fs::write(path, script).expect("the folder takes a file");
    set_mode(path, 0o755);
}

pub(crate) fn set_mode(path: &Path, mode: u32) {
    let rights = fs::Permissions::from_mode(mode);
    fs::set_permissions(path, rights).expect("the file is ours");
}

/// Who may do what with a file, such as `0o600`.
pub(crate) fn mode_of(path: &Path) -> u32 {
    let known = fs::symlink_metadata(path).expect("the file exists");
    known.permissions().mode() & 0o777
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_difference_names_its_place() {
        let one = json!({"a": [1, {"b": "x"}], "c": null});
        assert_eq!(difference(&one, &one.clone()), None);
        for (other, place) in [
            (json!({"a": [1, {"b": "y"}], "c": null}), "a [1] b"),
            (json!({"a": [1], "c": null}), "a [1]"),
            (json!({"a": [1, {"b": "x"}]}), "c"),
            (json!({"a": [1, {"b": "x"}], "c": null, "d": 1}), "d"),
        ] {
            for found in [difference(&one, &other), difference(&other, &one)] {
                assert!(found.unwrap().starts_with(place), "{place}");
            }
        }
    }

    #[test]
    fn a_test_can_link_and_start_what_it_writes() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("gh");
        write_program(&program, "#!/bin/sh\necho \"called with $1\"\n");
        assert_eq!(mode_of(&program), 0o755);
        let link = folder.path().join("link");
        make_link(&program, &link);
        assert!(link.is_symlink());
        let done = std::process::Command::new(&link)
            .arg("auth")
            .output()
            .unwrap();
        assert_eq!(done.stdout, b"called with auth\n");
    }
}
