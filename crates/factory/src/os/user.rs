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
    Current::home_of(None)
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

/// Puts the home folder in the place of a leading `~` or `~<user>`, as a shell does.
///
/// # Errors
///
/// If the system does not know that user.
pub fn expand_home(path: &Path) -> io::Result<PathBuf> {
    let mut parts = path.components();
    let first = match parts.next() {
        Some(Component::Normal(first)) => first.to_str().and_then(|name| name.strip_prefix('~')),
        _ => None,
    };
    let folder = match first {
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

    use serde_json::{Value, json};
    use tempfile::tempdir;

    use super::*;
    use crate::os::testing::{another_hstack, ask_python};

    /// Writes what this module says to a file, for the test below.
    #[test]
    #[ignore = "another test starts it as a process of its own"]
    fn says_who_runs_it() {
        if let Some(file) = std::env::var_os("HSTACK_TEST_FILE") {
            let expand = |path: &str| expand_home(Path::new(path)).unwrap();
            let own = format!("~{}/a", Current::user_name().unwrap());
            let said = json!([
                home().unwrap(),
                name().unwrap(),
                expand("~"),
                expand("~/a b/c"),
                expand(&own),
                expand("/a/~/b"),
                expand("a/~"),
            ]);
            fs::write(file, said.to_string()).unwrap();
        }
    }

    #[test]
    fn the_user_is_found_with_and_without_variables() {
        let known = "import json, os, pwd; me = pwd.getpwuid(os.getuid()); \
            print(json.dumps([me.pw_dir, me.pw_name]))";
        let known = ask_python(known, &json!(null));
        let (own_home, own_name) = (known[0].as_str().unwrap(), &known[1]);
        let folder = tempdir().unwrap();
        for (variables, home, name) in [
            (&[("HOME", "/h"), ("USER", "me")][..], "/h", &json!("me")),
            (&[("HOME", ""), ("USER", "")], own_home, own_name),
            (&[], own_home, own_name),
        ] {
            let file = folder.path().join("said");
            let status = another_hstack(module_path!(), "says_who_runs_it")
                .env_remove("HOME")
                .env_remove("USER")
                .envs(variables.iter().copied())
                .env("HSTACK_TEST_FILE", &file)
                .status();
            assert!(status.unwrap().success());
            let said: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            let expected = json!([
                home,
                name,
                home,
                format!("{home}/a b/c"),
                format!("{own_home}/a"),
                "/a/~/b",
                "a/~",
            ]);
            assert_eq!(said, expected);
        }
    }

    #[test]
    fn an_unknown_user_has_no_home() {
        let error = expand_home(Path::new("~no such user/a")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
