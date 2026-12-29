use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use crate::git::GitError;
use crate::os::fs::FsError;
use crate::text::markdown::visible;

/// What a worker left in its clone that Git may not meet, because Git could run a program from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planted {
    /// Relative to the clone, without secrets and on one line, because a worker chose the name.
    pub path: String,
    pub why: String,
}

impl fmt::Display for Planted {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}: {}", self.path, self.why)
    }
}

/// Looks through a clone in which a worker was, before Git reads its files. It follows no link.
///
/// A commit can hold nothing with the name `.git`, and hStack fetches no submodule. So in a clean
/// clone only the one at the top has that name.
///
/// # Errors
///
/// [`GitError::Planted`] with the first thing that has the name `.git`, or the first folder that
/// does not open.
pub(super) fn refuse_planted(clone: &Path) -> Result<(), GitError> {
    let refused = |path: &Path, why: String| {
        let path = match path.strip_prefix(clone).unwrap_or(path) {
            top if top.as_os_str().is_empty() => ".".to_owned(),
            path => visible(&path.to_string_lossy()),
        };
        Err(GitError::Planted(Planted { path, why }))
    };
    let mut left = vec![clone.to_owned()];
    while let Some(folder) = left.pop() {
        match look_in(&folder, folder == clone, &mut left) {
            Ok(None) => {}
            Ok(Some(path)) => {
                let why = "nothing in the checkout may have the name .git, because Git could run \
                           a program from it";
                return refused(&path, why.to_owned());
            }
            Err(error) => {
                let reason = FsError::new(&folder, error).reason();
                let why = format!("hStack cannot open this folder to look for a .git ({reason})");
                return refused(&folder, why);
            }
        }
    }
    Ok(())
}

/// Gives what has the name `.git` in this folder, and adds the folders in it to `left`.
fn look_in(folder: &Path, is_top: bool, left: &mut Vec<PathBuf>) -> io::Result<Option<PathBuf>> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.eq_ignore_ascii_case(".git") {
            if is_top && name == ".git" {
                continue;
            }
            return Ok(Some(entry.path()));
        }
        if entry.file_type()?.is_dir() {
            left.push(entry.path());
        }
    }
    Ok(None)
}
