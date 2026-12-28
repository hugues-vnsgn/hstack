//! Hiding the paths of this computer, before a text goes to GitHub.
//!
//! From `factory/private_paths.py`. A path below a home folder, a temporary folder or the hStack
//! home becomes `[path]`. A pattern such as `src/**/*.ts`, a web address and a path inside a repo
//! stay.

use std::path::{Path, PathBuf};

use crate::types::HstackHome;

/// Knows the folders of the user who runs hStack, and hides what lies in them.
#[derive(Debug, Clone)]
pub struct PathHider {
    /// The home of the user and that of hStack, each as given and without links.
    homes: Vec<PathBuf>,
    /// The folder of `TMPDIR`, in the same two forms. Those that every system has are known.
    temporary: Vec<PathBuf>,
}

impl PathHider {
    /// For the user who runs hStack. An unknown user home or a relative `TMPDIR` counts as none.
    pub fn new(hstack_home: &HstackHome) -> Self {
        let _ = hstack_home;
        todo!("with os::user::home, TMPDIR and os::fs::resolve")
    }

    /// For the given folders, so that a test does not depend on the computer it runs on.
    pub fn for_folders(user_home: &Path, hstack_home: &Path, temporary: Option<&Path>) -> Self {
        let _ = (user_home, hstack_home, temporary);
        todo!()
    }

    /// The text with `[path]` in the place of each private path. A path that shows only without the
    /// U+FFFD characters of its line takes the whole line away.
    pub fn hide(&self, text: &str) -> String {
        let _ = (&self.homes, &self.temporary, text);
        todo!("with os::fs::TEMPORARY_FOLDERS and redact::lines_that_show")
    }

    /// Whether the text shows no private path.
    pub fn is_clean(&self, text: &str) -> bool {
        self.hide(text) == text
    }
}
