//! What `hstack doctor` says about the cage, and how to repair it.

use std::fs;
use std::path::Path;
use std::time::Duration;

use super::{BWRAP, NoCage};
use crate::os::cage::{Access, Cage, CageError, CheckCage, Login, ReadyCage, WorkerCage};
use crate::os::fs::{FsError, resolve, temporary_folder};
use crate::os::process::{Command, Env, Exit, ProcessError, run_caged};
use crate::types::{DoctorCheck, Ended};

/// The answer to a computer without `bubblewrap`.
pub(super) const MISSING: &str = "there is no /usr/bin/bwrap, which hStack needs to confine workers \
     and checks. Install it. On Ubuntu: sudo apt install bubblewrap";

/// Lets `bwrap` alone make a view. Ubuntu ships these rules, but does not switch them on.
const ALLOW_ON_UBUNTU: &str = "On Ubuntu 24.04, allow it for bwrap alone: \
     sudo apt install apparmor-profiles && \
     sudo cp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/ && \
     sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict";

/// The program of both probes. It reads a file and needs nothing else.
const CAT: &str = "/usr/bin/cat";

/// Starts a small program in both cages, which must read its own file and not the login of a home
/// folder made for this.
pub(super) fn check() -> DoctorCheck {
    let caged = |command: &Command<'_>, cage: &ReadyCage| run_caged(command, cage, None);
    match hold(caged) {
        Ok(()) => DoctorCheck::pass(
            "sandbox",
            format!("{BWRAP} hides the home folder from workers and checks"),
        ),
        Err(reason) => DoctorCheck::fail("sandbox", reason),
    }
}

/// `start` runs a program in a cage. A test takes one that leaves the cage out.
fn hold(
    start: impl Fn(&Command<'_>, &ReadyCage) -> Result<Exit, ProcessError>,
) -> Result<(), String> {
    let shown = |error: &dyn std::error::Error| error.to_string();
    let system = temporary_folder().ok_or("no usable temporary folder")?;
    let folder = tempfile::Builder::new()
        .prefix("hstack-doctor-")
        .tempdir_in(system)
        .map_err(|error| shown(&error))?;
    let root = resolve(folder.path());
    let [user_home, work, tmp, home] = ["user", "work", "tmp", "home"].map(|name| root.join(name));
    let secret = user_home.join(".ssh").join("probe");
    for folder in [&user_home.join(".ssh"), &work, &tmp, &home] {
        fs::create_dir_all(folder).map_err(|error| shown(&error))?;
    }
    let own = work.join("own");
    for file in [&secret, &own] {
        fs::write(file, "text\n").map_err(|error| shown(&error))?;
    }
    let worker = Cage::Worker(WorkerCage {
        workspace: work.clone(),
        workspace_access: Access::ReadOnly,
        tmp: tmp.clone(),
        home: home.clone(),
        login: Login::OwnHome,
        programs: vec![CAT.into()],
        read_files: Vec::new(),
        read_dirs: Vec::new(),
    });
    let check = Cage::Check(CheckCage {
        checkout: work.clone(),
        tmp,
        hidden_home: user_home,
        read_dirs: Vec::new(),
        home_links: Vec::new(),
        allow: Vec::new(),
    });
    let env = Env::from([("HOME".to_owned(), home.into())]);
    for (who, cage) in [("worker", worker), ("check", check)] {
        let cage = cage.ready(&root.join(who)).map_err(|error| match error {
            CageError::System(text) => text,
            other => other.to_string(),
        })?;
        let read = |file: &Path| {
            let command = Command::new(CAT, &env, Duration::from_secs(15)).args([file]);
            start(&command.cwd(&work), &cage).map_err(|error| refused(&error))
        };
        let allowed = read(&own)?;
        if allowed.end != Ended::Exited(0) || allowed.stdout != b"text\n" {
            let said = String::from_utf8_lossy(&allowed.stderr);
            return Err(format!("a {who} cannot read its own file: {}", said.trim()));
        }
        let kept_out = read(&secret)?;
        if kept_out.end == Ended::Exited(0) || !kept_out.stdout.is_empty() {
            return Err(format!("a {who} can read the home folder"));
        }
    }
    Ok(())
}

/// What to do about a `bwrap` that the system does not let make a view.
fn refused(error: &ProcessError) -> String {
    let no_cage = match error {
        ProcessError::Start(FsError { source, .. }) => source.get_ref(),
        _ => None,
    };
    let Some(NoCage { said }) = no_cage.and_then(|cause| cause.downcast_ref()) else {
        return error.to_string();
    };
    // Debian's `bwrap` adds a page that names other ways, also one that opens the whole computer.
    let said = said.split(". See <").next().unwrap_or(said);
    // What the kernel and AppArmor answer to a program that may not have users of its own.
    let is_forbidden = ["uid map", "RTM_NEWADDR", "No permissions to create"];
    let advice = if is_forbidden.iter().any(|text| said.contains(text)) {
        ALLOW_ON_UBUNTU
    } else if said.contains("Unknown option") {
        "It is too old. On Ubuntu: sudo apt update && sudo apt install bubblewrap"
    } else {
        "No worker and no check can start"
    };
    format!("{BWRAP} cannot make a private view here: {said}. {advice}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    use crate::os::process::run;

    #[test]
    fn doctor_starts_both_cages() {
        let expected = "/usr/bin/bwrap hides the home folder from workers and checks";
        assert_eq!(check(), DoctorCheck::pass("sandbox", expected));
    }

    #[test]
    fn doctor_finds_a_cage_that_lets_everything_through_and_one_that_starts_nothing() {
        let open = hold(|command, _| run(command));
        assert_eq!(open.unwrap_err(), "a worker can read the home folder");
        let closed = hold(|command, _| run(&Command::new("false", command.env, command.timeout)));
        let closed = closed.unwrap_err();
        assert!(closed.contains("false"), "{closed}");
    }

    #[test]
    fn the_test_machines_get_the_same_rules_as_a_user() {
        let script = include_str!("../../../../../scripts/linux-cage.sh");
        let (_, commands) = ALLOW_ON_UBUNTU.split_once(": ").unwrap();
        for command in commands.split(" && ") {
            // The script adds flags to `apt`, so that it asks nothing.
            let wanted = command.strip_prefix("sudo apt install ").unwrap_or(command);
            assert!(script.contains(wanted), "{wanted}");
        }
    }

    #[test]
    fn doctor_names_the_commands_that_repair_bwrap() {
        let answer = |said: &str| {
            let said = said.to_owned();
            let error = io::Error::other(NoCage { said });
            refused(&FsError::new(BWRAP, error).into())
        };
        for said in [
            "bwrap: setting up uid map: Permission denied",
            "bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted",
            "bwrap: No permissions to create new namespace",
        ] {
            let answer = answer(&format!(
                "{said}. See <file:///usr/share/doc/bubblewrap/R.gz>."
            ));
            assert!(!answer.contains("See <"), "{answer}");
            let begin = format!("{BWRAP} cannot make a private view here: {said}. On Ubuntu 24.04");
            assert!(answer.starts_with(&begin), "{answer}");
            assert!(answer.contains("bwrap-userns-restrict"));
            // That setting would open the whole computer.
            assert!(!answer.contains("sysctl") && !answer.contains("restrict_unprivileged"));
        }
        let old = answer("bwrap: Unknown option --ro-bind-fd");
        assert!(old.ends_with("sudo apt install bubblewrap"), "{old}");
        let other = answer("bwrap: Can't mount proc on /newroot/proc: No space left on device");
        assert!(!other.contains("Ubuntu"), "{other}");
    }
}
