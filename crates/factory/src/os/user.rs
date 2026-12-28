//! Who runs hStack and where that user's home folder is.

use std::io;
use std::path::{Path, PathBuf};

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
    let _ = path;
    todo!()
}
