//! Who runs hStack and where that user's home folder is.

use std::io;
use std::path::{Component, Path, PathBuf};

use crate::os::Current;
use crate::os::system::System;

/// The home folder: `HOME`, or what the system knows if that is not set.
///
/// # Errors
///
/// If the system does not know the user.
pub fn home() -> io::Result<PathBuf> {
    // Without a slash at its end, because `text::private_paths` looks for the folder as text.
    Ok(Current::home_of(None)?.components().collect())
}

/// The login name: `USER`, or what the system knows if that is not set.
///
/// # Errors
///
/// If the system does not know the user.
pub fn name() -> io::Result<String> {
    match std::env::var("USER") {
        Ok(name) if !name.is_empty() => Ok(name),
        _ => Current::user_name(),
    }
}

/// Puts the home folder in the place of a leading `~` or `~<user>`, as `Path.expanduser` of Python
/// does. So it also does that after a leading `./`.
///
/// # Errors
///
/// If the system does not know that user.
pub fn expand_home(path: &Path) -> io::Result<PathBuf> {
    let mut parts = path.components().filter(|part| *part != Component::CurDir);
    let first = match parts.next() {
        Some(Component::Normal(first)) => first.to_string_lossy(),
        _ => return Ok(path.to_owned()),
    };
    let folder = match first.strip_prefix('~') {
        None => return Ok(path.to_owned()),
        Some("") => home()?,
        Some(user) => Current::home_of(Some(user))?,
    };
    Ok(folder.components().chain(parts).collect())
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::fs;
    use std::process::Command;

    use serde_json::{Value, json};
    use tempfile::tempdir;

    use super::*;
    use crate::os::testing::{Recorded, another_hstack, ask_python, with_names};

    /// Writes what this module says to a file, for the test below.
    #[test]
    #[ignore = "another test starts it as a process of its own"]
    fn says_who_runs_it() {
        if let Some(file) = std::env::var_os("HSTACK_TEST_FILE") {
            let paths = fs::read(&file).unwrap();
            let paths: Vec<PathBuf> = serde_json::from_slice(&paths).unwrap();
            let expanded = paths.iter().map(|path| expand_home(path).ok());
            let said = json!([
                name().unwrap(),
                home().unwrap(),
                expanded.collect::<Vec<_>>()
            ]);
            fs::write(file, said.to_string()).unwrap();
        }
    }

    const PYTHON: &str = "
import json, os, pwd, sys
from pathlib import Path
home, paths = json.loads(sys.argv[1])
os.environ.pop('HOME', None)
if home is not None:
    os.environ['HOME'] = home
def expanded(path):
    try:
        return str(Path(path).expanduser())
    except RuntimeError:
        return None
print(json.dumps([str(Path.home()), [expanded(path) for path in paths]]))";

    #[test]
    fn the_user_is_found_with_and_without_variables() {
        // The system says who runs this, and where the folders of two users are.
        let system = |script: &str| {
            let said = Command::new("sh").args(["-c", script]).output().unwrap();
            String::from_utf8(said.stdout).unwrap().trim().to_owned()
        };
        let own_name = system("id -un");
        let own_home = system(&format!("echo ~{own_name}"));
        let root_home = system("echo ~root");
        let own = format!("~{own_name}/a");
        let paths = json!([
            "~",
            "~/",
            "~/a b//c/",
            "~/../a",
            "~/~",
            "./~/a",
            ".//./~",
            own,
            "~root",
            "~root/a",
            "~no such user",
            "~no such user/a",
            "/a/~/b",
            "/~",
            "a/~",
            "../~/a",
        ]);
        let folder = tempdir().unwrap();
        let file = folder.path().join("said");
        let recorded = Recorded::of("home_folders");
        // 0.3.1 takes `/` for the home folder if `HOME` is empty. Then it would not protect the
        // folder of the user.
        for (home, as_in_python) in [
            (Some("/h"), Some("/h")),
            (Some("/h/"), Some("/h/")),
            (Some("/h//x/./y/.."), Some("/h//x/./y/..")),
            (Some("h"), Some("h")),
            (Some(""), None),
            (None, None),
        ] {
            fs::write(&file, paths.to_string()).unwrap();
            let mut hstack = another_hstack(module_path!(), "says_who_runs_it");
            hstack.env("HSTACK_TEST_FILE", &file).env_remove("HOME");
            let status = hstack.envs(home.map(|home| ("HOME", home))).status();
            assert!(status.unwrap().success());
            let said: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            let names = [(&*root_home, "$ROOT_HOME"), (&*own_home, "$OWN_HOME")];
            let plain = |said: Value| with_names(&said, &names);
            let ask = || plain(ask_python(PYTHON, &json!([as_in_python, paths])));
            recorded.check(&format!("{home:?}"), &plain(json!([said[1], said[2]])), ask);
        }

        for (user, expected) in [(Some("me"), "me"), (Some(""), &own_name), (None, &own_name)] {
            fs::write(&file, "[]").unwrap();
            let mut hstack = another_hstack(module_path!(), "says_who_runs_it");
            hstack.env("HSTACK_TEST_FILE", &file).env_remove("USER");
            let status = hstack.envs(user.map(|user| ("USER", user))).status();
            assert!(status.unwrap().success());
            let said: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            assert_eq!(said[0], *expected);
        }
    }

    #[test]
    fn an_unknown_user_has_no_home() {
        let error = expand_home(Path::new("~no such user/a")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
