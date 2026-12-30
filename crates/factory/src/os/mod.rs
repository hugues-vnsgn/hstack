//! Everything that differs between macOS, Linux and Windows, and nothing else.
//!
//! The rest of the crate calls the functions of `process`, `cage`, `fs`, `lock`, `user` and `stop`,
//! which are the same everywhere. `scripts/check_os_rule.py` keeps per-system code out of the
//! other modules.
//!
//! What a system must do is written down in `system.rs`, as two traits:
//!
//! | System | `System`: programs, files, locks, user | `Cages`: confining a program |
//! |---|---|---|
//! | macOS | `unix.rs` | `macos.rs`, with `sandbox-exec` |
//! | Linux | `unix.rs` | `linux.rs`, with `bwrap` |
//! | Windows | `other.rs`, so nothing works there yet | `other.rs` |
//!
//! A call that `other.rs` gets answers with [`Unsupported`]. To add a system, write a file with its
//! `impl` and name it in the `use` lines below.

pub mod cage;
pub mod fs;
pub mod lock;
pub mod process;
pub mod stop;
pub mod user;

mod system;

/// It has no code for one system, so its tests run on the Mac too.
#[cfg(all(test, target_os = "macos"))]
#[path = "linux/door.rs"]
mod door;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(test, not(any(target_os = "linux", target_os = "macos"))))]
mod other;
#[cfg(all(test, unix))]
pub(crate) mod testing;
#[cfg(unix)]
mod unix;

#[cfg(not(unix))]
use other::Other as Current;
#[cfg(unix)]
use unix::Unix as Current;

#[cfg(target_os = "linux")]
use linux::Bubblewrap as CurrentCages;
#[cfg(target_os = "macos")]
use macos::Seatbelt as CurrentCages;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use other::Other as CurrentCages;

/// This system has no code for a call yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{what} is not supported on {} yet", std::env::consts::OS)]
pub struct Unsupported {
    pub what: &'static str,
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::other::Other;
    use super::system::{Cages, System};
    use super::*;

    fn says_not_supported<T>(answer: std::io::Result<T>, what: &str) {
        let refused = answer.err().expect("this system has no code for it");
        assert_eq!(refused.kind(), std::io::ErrorKind::Unsupported);
        let system = std::env::consts::OS;
        assert_eq!(
            refused.to_string(),
            format!("{what} is not supported on {system} yet")
        );
    }

    fn cage_is_supported<S: Cages>() -> bool {
        S::IS_SUPPORTED
    }

    #[test]
    fn a_system_without_code_says_so() {
        let path = Path::new("a");
        let env = process::Env::new();
        let command = process::Command::new("a", &env, std::time::Duration::ZERO);
        let started = Other::start(&command).map_err(|error| error.source);
        says_not_supported(started, "starting a program");
        says_not_supported(Other::open_lock(path, true), "a file lock");
        says_not_supported(Other::copy_folder(path, path), "copying a folder");
        says_not_supported(Other::home_of(None), "finding the home folder");
        says_not_supported(Other::listen_for_stop(), "a clean stop");
        says_not_supported(Other::end_at_once(0), "a stop with an exit code");
    }

    #[test]
    fn a_system_without_a_cage_refuses_to_start_a_check() {
        let rules = cage::Cage::Check(cage::CheckCage {
            checkout: "a".into(),
            tmp: "b".into(),
            hidden_home: "c".into(),
            read_dirs: Vec::new(),
            home_links: Vec::new(),
            allow: vec![],
        });
        let text = format!(
            "a cage for workers and checks is not supported on {} yet",
            std::env::consts::OS
        );
        let refused = Other::ready(&rules, Path::new("rules"))
            .err()
            .expect("there is no cage");
        assert!(matches!(refused, cage::CageError::Unsupported(_)));
        assert_eq!(refused.to_string(), text);
        let check = Other::check();
        assert_eq!((check.passed, check.detail), (false, text));
        assert!(!cage_is_supported::<Other>());
    }
}
