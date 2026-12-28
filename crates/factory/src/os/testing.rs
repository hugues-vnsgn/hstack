//! What the tests of other modules need from the system, so that they stay free of its calls.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

pub(crate) use rustix::process::Signal;

/// A folder that a check can write to only if its repo allows it.
pub(crate) const SHARED_TMP: &str = "/private/tmp";
use rustix::process::{Pid, kill_process, kill_process_group, test_kill_process_group};
use serde_json::Value;

use crate::os::unix::group_id;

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
    use super::*;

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
