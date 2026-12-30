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
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// Whether this computer is the one named. A test outside `os` asks here.
pub(crate) fn on_linux() -> bool {
    cfg!(target_os = "linux")
}

pub(crate) fn on_macos() -> bool {
    cfg!(target_os = "macos")
}

/// A temporary folder for a test rig. On Linux it is below `/var/tmp`, so a cage that hides
/// paths outside its own folders is not confused by the test's own `/tmp`.
pub(crate) fn test_tempdir(prefix: &str) -> tempfile::TempDir {
    let builder = || tempfile::Builder::new().prefix(prefix).to_owned();
    if on_linux() {
        builder()
            .tempdir_in("/var/tmp")
            .expect("a temporary folder")
    } else {
        builder().tempdir().expect("a temporary folder")
    }
}

/// The process group on this computer that holds `marker` in its environment.
pub(crate) fn host_group_of_env(marker: &str) -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        let needle = marker.as_bytes();
        for entry in fs::read_dir("/proc").ok()? {
            let entry = entry.ok()?;
            if entry.file_name().to_string_lossy().parse::<u32>().is_err() {
                continue;
            }
            let Ok(environ) = fs::read(entry.path().join("environ")) else {
                continue;
            };
            if !environ.split(|byte| *byte == 0).any(|word| word == needle) {
                continue;
            }
            let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            let rest = stat.rsplit_once(')')?.1;
            let mut fields = rest.split_whitespace();
            let (_state, _ppid, pgrp) = (fields.next()?, fields.next()?, fields.next()?);
            return pgrp.parse().ok();
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = marker;
        None
    }
}

pub(crate) use rustix::process::Signal;
use rustix::process::{Pid, getuid, kill_process, kill_process_group, test_kill_process_group};
use serde_json::{Value, json};

use crate::os::unix::group_id;

/// A folder that a check can write to only if its repo allows it.
pub(crate) const SHARED_TMP: &str = "/private/tmp";

/// The answers of 0.3.1 to the questions of one test, in their order.
///
/// They lie in `tests/recorded`, one on each line. `HSTACK_BLESS=1` writes what the factory answers
/// now in their place. Read the diff then, because each change in it is one that users get.
pub(crate) struct Recorded {
    file: PathBuf,
    left: RefCell<VecDeque<Value>>,
    /// What replaces the file, if it is to be written again.
    new: Option<RefCell<Vec<Value>>>,
}

impl Recorded {
    pub(crate) fn of(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recorded");
        let usual = folder.join(format!("{name}.jsonl"));
        let linux = folder.join(format!("{name}.linux.jsonl"));
        let file = if cfg!(target_os = "linux") && linux.is_file() {
            linux
        } else {
            usual
        };
        let lines = fs::read_to_string(&file);
        let lines = lines.unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        let read = |line| serde_json::from_str(line).expect("a line is JSON");
        Self {
            file,
            left: RefCell::new(lines.lines().map(read).collect()),
            new: std::env::var_os("HSTACK_BLESS")
                .is_some_and(|value| value == "1")
                .then(RefCell::default),
        }
    }

    /// Drops the next answer, for a case of a test that runs only on another computer.
    pub(crate) fn skip_next(&self) {
        let _ = self.next();
    }

    /// The next answer, for a test that begins with something that 0.3.1 wrote.
    #[track_caller]
    pub(crate) fn next(&self) -> Value {
        let Some(answer) = self.left.borrow_mut().pop_front() else {
            panic!("no answer is left in {}", self.file.display());
        };
        if let Some(new) = &self.new {
            new.borrow_mut().push(answer.clone());
        }
        answer
    }

    /// Compares `ours` with the next answer.
    #[track_caller]
    pub(crate) fn check(&self, about: &str, ours: &Value) {
        if let Some(new) = &self.new {
            self.left.borrow_mut().pop_front();
            new.borrow_mut().push(ours.clone());
        } else {
            let expected = self.next();
            let (ours, expected) = if on_linux() {
                (with_linux_names(ours), with_linux_names(&expected))
            } else {
                (ours.clone(), expected)
            };
            if let Some(difference) = difference(&ours, &expected) {
                panic!("{about}: {difference}");
            }
        }
    }
}

impl Drop for Recorded {
    fn drop(&mut self) {
        if thread::panicking() {
            return;
        }
        if let Some(new) = &mut self.new {
            let answers = new.get_mut().iter();
            let lines: String = answers.map(|answer| format!("{answer}\n")).collect();
            fs::write(&self.file, lines).expect("the folder is there");
        } else {
            let left = self.left.get_mut().len();
            assert_eq!(left, 0, "answers left in {}", self.file.display());
        }
    }
}

/// A cage's rules file and the name of the program that leads its process group differ on Linux.
/// Linux stands in `<cage>`; the Mac compares its own words byte for byte.
fn with_linux_names(value: &Value) -> Value {
    match value {
        Value::Object(fields) => {
            let mut out = serde_json::Map::new();
            for (name, value) in fields {
                if name == "attempt/worker.sb" || name == "attempt/worker.bwrap" {
                    out.insert("attempt/worker.sb".into(), json!("<cage>"));
                } else if name == "cli"
                    && matches!(value.as_str(), Some("claude" | "agy" | "bwrap" | "<cage>"))
                {
                    out.insert(name.clone(), json!("<cage>"));
                } else {
                    out.insert(name.clone(), with_linux_names(value));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(with_linux_names).collect()),
        Value::String(text) => {
            let mut text = text.replace(
                "the home directory $ROOT/attempt/home",
                "the home directory $ROOT/home",
            );
            for driver in ["claude", "agy"] {
                text = text.replace(
                    &format!(
                        "sandbox-exec: execvp() of '$ROOT/broken toolchain/{driver}' failed: Operation not permitted"
                    ),
                    "<cage-start-error>",
                );
                text = text.replace(
                    &format!(
                        "hstack: cannot start $ROOT/broken toolchain/{driver}: No such file or directory (os error 2)"
                    ),
                    "<cage-start-error>",
                );
            }
            Value::String(text)
        }
        other => other.clone(),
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
/// number. With `must_list`, each folder above must be named by the profile's
/// `(allow file-read-metadata ...)` rule, and nowhere else.
pub(crate) fn portable(profile: &str, folders: &[&Path], must_list: bool) -> String {
    portable_checked(profile, folders, must_list).unwrap_or_else(|problem| panic!("{problem}"))
}

fn portable_checked(profile: &str, folders: &[&Path], must_list: bool) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    use crate::os::macos::SYSTEM_METADATA;
    #[cfg(not(target_os = "macos"))]
    const SYSTEM_METADATA: [&str; 0] = [];

    let mut above: Vec<String> = Vec::new();
    for folder in folders {
        for ancestor in folder.ancestors().skip(1).filter_map(Path::to_str) {
            if !SYSTEM_METADATA.contains(&ancestor) && !above.iter().any(|known| known == ancestor)
            {
                above.push(ancestor.to_owned());
            }
        }
    }
    let literal = |ancestor: &str| format!(" (literal \"{ancestor}\")");
    let is_metadata = |line: &str| line.starts_with("(allow file-read-metadata ");
    let mut lines: Vec<String> = profile.split_inclusive('\n').map(str::to_owned).collect();
    if must_list {
        for ancestor in &above {
            let wanted = literal(ancestor);
            if !lines
                .iter()
                .any(|line| is_metadata(line) && line.contains(&wanted))
            {
                return Err(format!(
                    "no file-read-metadata rule for ancestor {ancestor:?} in:\n{profile}"
                ));
            }
            if lines
                .iter()
                .any(|line| !is_metadata(line) && line.contains(&wanted))
            {
                return Err(format!(
                    "ancestor {ancestor:?} leaked outside file-read-metadata in:\n{profile}"
                ));
            }
        }
    }
    for line in &mut lines {
        if is_metadata(line) {
            for ancestor in &above {
                *line = line.replace(&literal(ancestor), "");
            }
        }
    }
    let mut text = lines.concat();
    let user = format!("messages/{}\"", getuid().as_raw());
    text = text.replace(&user, "messages/{user}\"");
    Ok(text)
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
        cage_not_run("this system has no cage yet");
    }
    crate::os::cage::IS_SUPPORTED
}

/// A check that needs a cage and cannot have one. The variable makes such a gap fail.
pub(crate) fn cage_not_run(reason: &str) {
    if std::env::var("HSTACK_CAGE_MUST_WORK").ok().as_deref() == Some("1") {
        panic!("HSTACK_CAGE_MUST_WORK=1: NOT RUN: {reason}");
    }
    not_run(reason);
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
///
/// The file is written aside and moved into place, so a process starting the old one never sees
/// it half written or held open for writing.
pub(crate) fn write_program(path: &Path, script: &str) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let temp = path.with_file_name(format!(
        ".{}.{}.{}.tmp",
        path.file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("program"),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&temp, script).expect("the folder takes a file");
    set_mode(&temp, 0o755);
    fs::rename(&temp, path).expect("the folder takes the program");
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
    fn portable_hides_ancestors_only_in_the_metadata_rule_that_must_list_them() {
        let folder = Path::new("/some/root/work");
        let metadata = "(allow file-read-metadata (literal \"/\") (literal \"/some\") (literal \"/some/root\"))\n";
        let rest = "(allow file-read* (literal \"/usr/bin/security\"))\n";
        let good = format!("{metadata}{rest}");
        let normalized = portable_checked(&good, &[folder], true).unwrap();
        assert!(!normalized.contains("(literal \"/some\")"));
        assert!(!normalized.contains("(literal \"/some/root\")"));
        assert!(normalized.contains(rest.trim_end()));

        let leaked = format!(
            "{metadata}(allow file-read* (literal \"/usr/bin/security\") (literal \"/some/root\"))\n"
        );
        let error = portable_checked(&leaked, &[folder], true).unwrap_err();
        assert!(error.contains("leaked"), "{error}");

        let missing = "(allow file-read-metadata (literal \"/some\"))\n";
        let error = portable_checked(missing, &[folder], true).unwrap_err();
        assert!(error.contains("no file-read-metadata rule"), "{error}");
    }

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
