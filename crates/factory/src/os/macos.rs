//! The cage of macOS: `sandbox-exec` with a profile that refuses all it does not name.
//!
//! The two profiles are those of 0.3.1, byte for byte. In a profile the last rule that matches
//! counts.

#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod profile_tests;
mod prove;

use std::ffi::OsStr;
use std::fs;
use std::iter;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::process::getuid;

use crate::os::cage::{
    Access, Cage, CageError, CheckCage, Login, LoginStore, Probe, ReadyCage, WorkerCage,
    check_path, refuse_home_inside,
};
use crate::os::fs::{FsError, resolve, temporary_folder, write_atomic};
use crate::os::process::{
    Command, Env, Exit, ProcessError, SystemTools, ask_system, run_caged, search_path,
};
use crate::os::system::{Cages, Child, Confinement};
use crate::os::unix;
use crate::types::{DoctorCheck, Ended, SandboxAllow};

/// The full path, so that no folder of a `PATH` can put something else in its place.
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

const SECURITY: &str = "/usr/bin/security";

pub(super) struct Seatbelt;

impl Cages for Seatbelt {
    const UNSAFE_IN_PATHS: &'static [char] = &['"', '\\', '\n', '\r', '\0'];
    const IS_SUPPORTED: bool = true;
    const CLAUDE_LOGIN: LoginStore = LoginStore::Passwords;

    /// Writes the profile to `rules_file` with the extension `sb`. The same rules give the same
    /// text as in 0.3.1.
    fn ready(cage: &Cage, rules_file: &Path) -> Result<Box<dyn Confinement>, CageError> {
        let rules = match cage {
            Cage::Worker(cage) => worker_profile(cage)?,
            Cage::Check(cage) => check_profile(cage, user_temporary_folder)?,
        };
        Ok(Box::new(Profile::write(&rules, rules_file)?))
    }

    fn check() -> DoctorCheck {
        let caged = |command: &Command<'_>, cage: &ReadyCage| run_caged(command, cage, None);
        let (passed, detail) = match check_cage(caged) {
            Ok(()) => (
                true,
                format!("{SANDBOX_EXEC} enforces default-deny profile"),
            ),
            Err(reason) => (false, reason),
        };
        DoctorCheck {
            name: "sandbox_exec".to_owned(),
            passed,
            detail,
        }
    }

    fn prove(allow: &[SandboxAllow], toolchain: &Path) -> Result<Vec<Probe>, CageError> {
        prove::prove(allow, toolchain)
    }
}

/// A file with a profile that `sandbox-exec` reads at each start.
struct Profile(PathBuf);

impl Profile {
    fn write(rules: &str, rules_file: &Path) -> Result<Self, FsError> {
        let file = rules_file.with_extension("sb");
        write_atomic(&file, rules.as_bytes())?;
        Ok(Self(file))
    }
}

impl Confinement for Profile {
    fn start(&self, command: &Command<'_>) -> Result<Box<dyn Child>, FsError> {
        let wrapper = [SANDBOX_EXEC, "-f"].map(OsStr::new);
        let [program, flag] = wrapper;
        unix::start(
            &[program, flag, self.0.as_os_str(), OsStr::new("--")],
            command,
        )
    }
}

/// A path as the text of a profile. It must not end its quotes.
fn quotable(path: &Path) -> Result<&str, CageError> {
    check_path(path)?;
    Ok(path.to_str().expect("a checked path is text"))
}

/// One filter for each path, such as `(literal "/a") (literal "/b")`, without a second one for the
/// same path. A rule without a filter would hold for every path, so an empty list is an error.
fn filters<'a>(kind: &str, paths: impl IntoIterator<Item = &'a Path>) -> Result<String, CageError> {
    let mut found: Vec<String> = Vec::new();
    for path in paths {
        let filter = format!("({kind} \"{}\")", quotable(path)?);
        if !found.contains(&filter) {
            found.push(filter);
        }
    }
    if found.is_empty() {
        return Err(CageError::NoPath);
    }
    Ok(found.join(" "))
}

/// The folders above a path, from the root down.
fn above(path: &Path) -> impl Iterator<Item = &Path> {
    let folders: Vec<&Path> = path.ancestors().skip(1).collect();
    folders.into_iter().rev()
}

const SYSTEM_READ: [&str; 7] = [
    "/System",
    "/usr",
    "/bin",
    "/sbin",
    "/private/etc",
    "/dev",
    "/opt/homebrew",
];
pub(super) const SYSTEM_METADATA: [&str; 10] = [
    "/",
    "/private",
    "/private/tmp",
    "/tmp",
    "/etc",
    "/var",
    "/private/var",
    "/opt",
    "/Library",
    "/Applications",
];
const KEYCHAIN_READ: [&str; 2] = ["/Library/Keychains", "/private/var/db/mds"];

fn worker_profile(cage: &WorkerCage) -> Result<String, CageError> {
    if cage.programs.is_empty() {
        return Err(CageError::NoProgram);
    }
    let given = [&cage.workspace, &cage.tmp, &cage.home];
    let elsewhere = [&cage.programs, &cage.read_files, &cage.read_dirs];
    for path in given.into_iter().chain(elsewhere.into_iter().flatten()) {
        check_path(path)?;
    }
    let [workspace, tmp, home] = given.map(|path| resolve(path));
    let read_dirs: Vec<PathBuf> = cage.read_dirs.iter().map(|path| resolve(path)).collect();
    refuse_home_inside(&home, [&workspace, &tmp].into_iter().chain(&read_dirs))?;

    let mut programs = Vec::new();
    for program in &cage.programs {
        let absolute = std::path::absolute(program);
        programs.push(absolute.map_err(|source| FsError::new(program, source))?);
        programs.push(resolve(program));
    }
    let mut files: Vec<PathBuf> = cage.read_files.iter().map(|path| resolve(path)).collect();
    let mut writable = match cage.workspace_access {
        Access::ReadOnly => vec![tmp.clone()],
        Access::ReadWrite => vec![workspace.clone(), tmp.clone()],
    };
    let mut keychains = Vec::new();
    let mut lock_files = Vec::new();
    match &cage.login {
        Login::OwnHome => writable.push(home.clone()),
        Login::UserHome { read, locks } => {
            let in_home = |path: &PathBuf| match path.strip_prefix(&cage.home) {
                Ok(below) => home.join(below),
                Err(_) => home.join(path),
            };
            programs.push(SECURITY.into());
            files.extend(read.iter().map(in_home));
            files.push(home.join(".CFUserTextEncoding"));
            keychains.push(home.join("Library").join("Keychains"));
            lock_files.extend(locks.iter().map(in_home));
        }
    }
    let targets = [
        std::slice::from_ref(&workspace),
        &writable,
        &programs,
        &files,
        &keychains,
        &lock_files,
        &read_dirs,
    ];
    let folders_above = targets.into_iter().flatten().flat_map(|path| above(path));
    let metadata = SYSTEM_METADATA.map(Path::new).into_iter();

    let mut lines = vec![
        "(version 1)".to_owned(),
        "(deny default)".to_owned(),
        r#"(import "system.sb")"#.to_owned(),
        format!("(allow process-exec {})", literals(&programs)?),
        "(allow process-fork)".to_owned(),
        "(allow signal (target self))".to_owned(),
        "(allow signal (target same-sandbox))".to_owned(),
        "(allow sysctl-read)".to_owned(),
        "(allow ipc-posix-shm*)".to_owned(),
        "(allow system-socket)".to_owned(),
        "(allow system-info)".to_owned(),
        format!(
            "(allow file-read* {})",
            filters("subpath", SYSTEM_READ.map(Path::new))?
        ),
        r#"(allow file-read* (literal "/Library/Preferences/com.apple.networkd.plist"))"#
            .to_owned(),
        format!(
            "(allow file-read-metadata {})",
            filters("literal", metadata.chain(folders_above))?
        ),
        format!(
            "(allow file-read* {})",
            literals(programs.iter().chain(&files))?
        ),
        format!("(allow file-read* file-write* {})", subpaths(&writable)?),
        WRITE_DEVICES.to_owned(),
        CONTROL_DEVICES.to_owned(),
        r#"(allow network-outbound (remote tcp "*:443"))"#.to_owned(),
        concat!(
            "(allow network-outbound (remote unix-socket",
            r#" (path-literal "/private/var/run/mDNSResponder")))"#
        )
        .to_owned(),
    ];
    if cage.workspace_access == Access::ReadOnly {
        lines.push(format!("(allow file-read* {})", subpaths([&workspace])?));
    }
    if !read_dirs.is_empty() {
        lines.push(format!("(allow file-read* {})", subpaths(&read_dirs)?));
    }
    match &cage.login {
        Login::OwnHome => lines.extend(
            [
                r#"(deny mach-lookup (global-name "com.apple.SecurityServer"))"#,
                r#"(allow network-bind (local ip "localhost:*"))"#,
                r#"(allow network-inbound (local ip "localhost:*"))"#,
            ]
            .map(str::to_owned),
        ),
        Login::UserHome { .. } => {
            let tmp = quotable(&tmp)?;
            let keychains = KEYCHAIN_READ
                .map(Path::new)
                .into_iter()
                .chain(keychains.iter().map(PathBuf::as_path));
            lines.extend([
                concat!(
                    r#"(allow mach-lookup (global-name "com.apple.SecurityServer")"#,
                    r#" (global-name "com.apple.securityd.xpc"))"#
                )
                .to_owned(),
                "(allow user-preference-read)".to_owned(),
                format!(
                    "(allow file-read* {} \
                     (literal \"/private/var/run/systemkeychaincheck.done\"))",
                    filters("subpath", keychains)?
                ),
                r#"(allow file-read-metadata (literal "/Library/Application Support"))"#.to_owned(),
            ]);
            if !lock_files.is_empty() {
                lines.push(format!(
                    "(allow file-read* file-write* {})",
                    literals(&lock_files)?
                ));
            }
            lines.extend([
                format!(
                    "(allow file-write* (subpath \"/private/var/db/mds/messages/{}\"))",
                    getuid().as_raw()
                ),
                concat!(
                    "(allow network-outbound (remote unix-socket",
                    r#" (path-literal "/private/var/run/systemkeychaincheck.socket")))"#
                )
                .to_owned(),
                format!(
                    "(allow network-bind network-inbound (local unix-socket (subpath \"{tmp}\")))"
                ),
                format!("(allow network-outbound (remote unix-socket (subpath \"{tmp}\")))"),
            ]);
        }
    }
    // hStack runs Git in the clone afterwards, outside the cage. A filter or a hook in a Git folder
    // that a worker made, changed or brought there would run with it. So no worker writes to a
    // `.git`, moves its clone away or copies a whole folder in one call, for which macOS does not
    // check what is inside.
    lines.extend([
        r#"(deny file-write* (regex #"/[.]git(/|$)"))"#.to_owned(),
        format!("(deny file-write* {})", literals([&workspace])?),
        "(deny file-clone)".to_owned(),
    ]);
    Ok(lines.join("\n") + "\n")
}

const WRITE_DEVICES: &str = concat!(
    r#"(allow file-write* (literal "/dev/null") (literal "/dev/zero") (literal "/dev/tty")"#,
    r#" (literal "/dev/dtracehelper"))"#
);
const CONTROL_DEVICES: &str =
    r##"(allow file-ioctl (literal "/dev/tty") (literal "/dev/null") (regex #"^/dev/ttys"))"##;

fn literals<'a>(paths: impl IntoIterator<Item = &'a PathBuf>) -> Result<String, CageError> {
    filters("literal", paths.into_iter().map(PathBuf::as_path))
}

fn subpaths<'a>(paths: impl IntoIterator<Item = &'a PathBuf>) -> Result<String, CageError> {
    filters("subpath", paths.into_iter().map(PathBuf::as_path))
}

/// `user_temporary` is asked only for [`SandboxAllow::SqliteJdbcNativeLib`].
fn check_profile(
    cage: &CheckCage,
    user_temporary: impl Fn() -> Result<PathBuf, CageError>,
) -> Result<String, CageError> {
    let folders = [&cage.checkout, &cage.tmp].map(|path| resolve(path));
    let home = resolve(&cage.hidden_home);
    // What lies outside the home folder needs no rule, because the command reads all of that.
    let (read_dirs, outside): (Vec<PathBuf>, Vec<PathBuf>) = cage
        .read_dirs
        .iter()
        .map(|path| resolve(path))
        .partition(|path| path.starts_with(&home));
    for path in folders.iter().chain(&read_dirs).chain([&home]) {
        check_path(path)?;
    }
    refuse_home_inside(&home, folders.iter().chain(&read_dirs).chain(&outside))?;
    let in_home = |path: &&Path| path.starts_with(&home);
    let mut above_folders: Vec<&Path> = Vec::new();
    let visible = folders.iter().chain(&read_dirs);
    for folder in visible.filter(|folder| folder.starts_with(&home)) {
        for path in above(folder).filter(in_home) {
            if !above_folders.contains(&path) {
                above_folders.push(path);
            }
        }
    }
    let [checkout, tmp] = [quotable(&folders[0])?, quotable(&folders[1])?];
    let own = format!("(subpath \"{checkout}\") (subpath \"{tmp}\")");
    let mut lines = vec![
        "(version 1)".to_owned(),
        "(deny default)".to_owned(),
        r#"(import "system.sb")"#.to_owned(),
        "(allow process-exec)".to_owned(),
        "(allow process-fork)".to_owned(),
        "(allow signal (target self))".to_owned(),
        "(allow signal (target same-sandbox))".to_owned(),
        "(allow sysctl-read)".to_owned(),
        r#"(deny mach-lookup (global-name "com.apple.SecurityServer"))"#.to_owned(),
        "(allow ipc-posix-shm*)".to_owned(),
        "(allow file-read*)".to_owned(),
        format!("(deny file-read* {})", subpaths([&home])?),
    ];
    for path in above_folders {
        let folder = filters("literal", iter::once(path))?;
        lines.push(format!("(allow file-read-metadata {folder})"));
    }
    lines.push(format!("(allow file-read* {own})"));
    if !read_dirs.is_empty() {
        lines.push(format!("(allow file-read* {})", subpaths(&read_dirs)?));
    }
    lines.extend([
        format!("(allow file-write* {own})"),
        WRITE_DEVICES.to_owned(),
        CONTROL_DEVICES.to_owned(),
    ]);
    let is_allowed = |wanted| cage.allow.contains(&wanted);
    if is_allowed(SandboxAllow::Localhost) {
        lines.extend(
            [
                r#"(allow network-bind (local ip "localhost:*"))"#,
                r#"(allow network-inbound (local ip "localhost:*"))"#,
                r#"(allow network-outbound (remote ip "localhost:*"))"#,
            ]
            .map(str::to_owned),
        );
    }
    if is_allowed(SandboxAllow::TmpdirUnixSockets) {
        for (action, end) in [
            ("network-bind", "local"),
            ("network-inbound", "local"),
            ("network-outbound", "remote"),
        ] {
            lines.push(format!(
                "(allow {action} ({end} unix-socket (subpath \"{tmp}\")))"
            ));
        }
    }
    if is_allowed(SandboxAllow::PrivateTmpWrite) {
        lines.push(r#"(allow file-write* (subpath "/private/tmp"))"#.to_owned());
    }
    if is_allowed(SandboxAllow::BinPsNoSandbox) {
        lines.push(r#"(allow process-exec (literal "/bin/ps") (with no-sandbox))"#.to_owned());
    }
    if is_allowed(SandboxAllow::SysvIpc) {
        lines.push("(allow ipc-sysv-shm)".to_owned());
        lines.push("(allow ipc-sysv-sem)".to_owned());
    }
    if is_allowed(SandboxAllow::SqliteJdbcNativeLib) {
        let folder = resolve(&user_temporary()?);
        if folder.starts_with(&home) || home.starts_with(&folder) {
            return Err(CageError::System(format!(
                "darwin temp dir {} would expose the home directory {}",
                folder.display(),
                home.display()
            )));
        }
        let folder = escape_for_regex(quotable(&folder)?);
        lines.push(format!(
            "(allow file-write* (regex #\"^{folder}{SQLITE_LIBRARY}\"))"
        ));
    }
    Ok(lines.join("\n") + "\n")
}

/// The names that the SQLite driver of Java gives to the library that it unpacks.
const SQLITE_LIBRARY: &str = r"/sqlite-[0-9.]+-[0-9a-f-]+-libsqlitejdbc\.dylib(\.lck)?$";

fn escape_for_regex(text: &str) -> String {
    let mut escaped = String::new();
    for ch in text.chars() {
        if r"\.^$*+?()[]{}|".contains(ch) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

/// The folder that macOS gives each user for temporary files, whatever `TMPDIR` says.
fn user_temporary_folder() -> Result<PathBuf, CageError> {
    let unknown = |reason| CageError::System(format!("cannot read DARWIN_USER_TEMP_DIR: {reason}"));
    let answer = ask_system("getconf", &["DARWIN_USER_TEMP_DIR"])
        .map_err(|error| unknown(error.to_string()))?;
    let folder = answer.trim();
    if folder.starts_with('/') {
        Ok(folder.into())
    } else {
        Err(unknown(crate::pystr::repr(folder)))
    }
}

/// Lets one program run in a cage and keeps another out of a home folder made for this.
///
/// `start` runs a program in a cage. A test takes one that leaves the cage out.
fn check_cage(
    start: impl Fn(&Command<'_>, &ReadyCage) -> Result<Exit, ProcessError>,
) -> Result<(), String> {
    let shown = |error: &dyn std::error::Error| error.to_string();
    let system = temporary_folder().ok_or("no usable temporary folder")?;
    let folder = tempfile::Builder::new()
        .prefix("hstack-doctor-sb-")
        .tempdir_in(system)
        .map_err(|error| shown(&error))?;
    let root = resolve(folder.path());
    let [home, checkout, tmp] = ["home", "tier1", "tmp"].map(|name| root.join(name));
    let secret = home.join(".ssh").join("probe");
    for folder in [&home.join(".ssh"), &checkout, &tmp.join("home")] {
        fs::create_dir_all(folder).map_err(|error| shown(&error))?;
    }
    fs::write(&secret, "secret\n").map_err(|error| shown(&error))?;
    let env = check_env(Path::new("/usr/bin"), &tmp, &tmp.join("home"))?;
    let cage = Cage::Check(CheckCage {
        checkout: checkout.clone(),
        tmp,
        hidden_home: home,
        read_dirs: Vec::new(),
        home_links: Vec::new(),
        allow: Vec::new(),
    });
    let cage = cage
        .ready(&root.join("profile"))
        .map_err(|error| shown(&error))?;
    let run = |program: &str, args: &[&Path]| {
        let command = Command::new(program, &env, Duration::from_secs(15))
            .args(args)
            .cwd(&checkout);
        start(&command, &cage).map_err(|error| shown(&error))
    };
    let allowed = run("/usr/bin/true", &[])?;
    match allowed.end {
        Ended::Exited(0) => {}
        Ended::Exited(code) => {
            return Err(format!("sandbox-exec failed /usr/bin/true (exit={code})"));
        }
        Ended::TimedOut => return Err("sandbox-exec failed /usr/bin/true (exit=None)".to_owned()),
    }
    let refused = run("/bin/cat", &[&secret])?;
    match refused.end {
        Ended::Exited(code) if code != 0 && refused.stdout.is_empty() => Ok(()),
        _ => Err("sandbox-exec did not block reading ~/.ssh sentinel".to_owned()),
    }
}

/// The variables that a small program needs to run in a [`CheckCage`].
fn check_env(toolchain: &Path, tmp: &Path, home: &Path) -> Result<Env, String> {
    let path = search_path(&[toolchain], SystemTools::Base).map_err(|error| error.to_string())?;
    Ok(Env::from([
        ("PATH".to_owned(), path),
        ("HOME".to_owned(), home.into()),
        ("TMPDIR".to_owned(), tmp.into()),
        ("LC_ALL".to_owned(), "C".into()),
    ]))
}
