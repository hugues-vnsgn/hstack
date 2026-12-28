//! What the tests of other modules need from the system, so that they stay free of its calls.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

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
