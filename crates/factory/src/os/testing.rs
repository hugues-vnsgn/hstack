//! What the tests of other modules need from the system, so that they stay free of its calls.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use serde_json::Value;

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
