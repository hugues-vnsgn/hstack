//! What macOS and Linux share: process groups, `flock`, links and the user database.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::mem::{self, MaybeUninit};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{
    DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink,
};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};
use std::{env, iter, process, ptr, thread};

use rustix::fs::{Access, CWD, Mode, OFlags, access, mkfifoat, open, openat};
use rustix::io::Errno;
use rustix::process::{Pid, Signal, getuid, kill_process_group, setsid, test_kill_process};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use crate::os::fs::FsError;
use crate::os::process::{Command, SystemTools, ask_system};
use crate::os::stop::{CHECK_EVERY, StopSignal};
use crate::os::system::{Child, GroupMember, System};

pub(super) struct Unix;

/// How long a killed group gets to end.
const KILL_LIMIT: Duration = Duration::from_secs(2);

/// The first signal that [`Unix::listen_for_stop`] saw, or 0.
static FIRST_SIGNAL: AtomicI32 = AtomicI32::new(0);

/// Starts `wrapper` with the command behind it, or the command itself if `wrapper` is empty.
///
/// A cage that is a program of its own, such as `sandbox-exec`, is such a wrapper.
pub(super) fn start(wrapper: &[&OsStr], command: &Command<'_>) -> Result<Box<dyn Child>, FsError> {
    Ok(Box::new(start_session(wrapper, command, |_| ())?))
}

/// As [`start`]. `prepare` can change how the program starts, after it has its own session.
#[expect(unsafe_code, reason = "std has no stable call that starts a session")]
pub(super) fn start_session(
    wrapper: &[&OsStr],
    command: &Command<'_>,
    prepare: impl FnOnce(&mut process::Command),
) -> Result<Session, FsError> {
    let mut words = wrapper
        .iter()
        .copied()
        .chain(iter::once(command.program.as_os_str()))
        .chain(command.args.iter().map(OsString::as_os_str));
    let name = words.next().expect("a command has a program");
    let path = command.env.get("PATH").map_or(OsStr::new(""), |path| path);
    let failed = |source| {
        let missing = command.cwd.filter(|folder| !folder.is_dir());
        FsError::new(missing.unwrap_or(Path::new(name)), source)
    };
    let program = if name.as_bytes().contains(&b'/') {
        name.into()
    } else {
        Unix::find_program(name, path)
            .and_then(|found| found.ok_or(io::Error::from_raw_os_error(libc::ENOENT)))
            .map_err(failed)?
    };
    let output = process::Stdio::piped;
    let mut start = process::Command::new(program);
    start
        .arg0(name)
        .args(words)
        .env_clear()
        .envs(command.env)
        .stdin(
            command
                .stdin
                .map_or_else(process::Stdio::null, |_| output()),
        )
        .stdout(output())
        .stderr(output());
    if let Some(folder) = command.cwd {
        start.current_dir(folder);
    }
    // A session of its own is a process group of its own, which one signal reaches, and it has no
    // terminal to read from.
    let own_session = || Ok(setsid().map(drop)?);
    // SAFETY: between the fork and the start of the program it makes one system call, which a
    // forked process may do. It takes no lock and no memory.
    unsafe { start.pre_exec(own_session) };
    prepare(&mut start);
    // macOS cannot make a pipe that a program started by another thread at this moment does not get
    // too. That program would then hold the output of this one open.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let one = ONE_AT_A_TIME.lock();
    let child = start.spawn().map_err(failed)?;
    drop(one);
    Ok(Session {
        child,
        is_stopped: false,
    })
}

/// A program that leads a session of its own.
pub(super) struct Session {
    child: process::Child,
    is_stopped: bool,
}

impl Child for Session {
    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        Some(Box::new(self.child.stdin.take()?))
    }

    fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(self.child.stdout.take()?))
    }

    fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(self.child.stderr.take()?))
    }

    fn wait(&mut self, limit: Duration) -> io::Result<Option<i32>> {
        let started = Instant::now();
        let mut pause = Duration::from_micros(500);
        loop {
            if let Some(status) = self.child.try_wait()? {
                let signal = || status.signal().map_or(0, |signal| -signal);
                return Ok(Some(status.code().unwrap_or_else(signal)));
            }
            let left = limit.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Ok(None);
            }
            thread::sleep(pause.min(left));
            pause = (pause * 2).min(CHECK_EVERY);
        }
    }

    fn stop_all(&mut self) {
        // Its number can belong to someone else once all of it is gone, so do it only once.
        if mem::replace(&mut self.is_stopped, true) {
            return;
        }
        let leader = Pid::from_child(&self.child);
        let collect = || {
            let _ = self.child.try_wait();
        };
        match kill_group(leader, KILL_LIMIT, collect) {
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {
                log::warn!("process group {}: {error}", self.child.id());
            }
            Err(_) => {
                let _ = self.child.kill();
            }
            Ok(()) => {}
        }
        let _ = self.wait(KILL_LIMIT);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// Kills a process group, and fails if nothing of it runs or if some of it still runs at the limit.
///
/// macOS can miss a process that the group starts at that moment, so this sends the signal until
/// none is left. On Linux a dead leader counts as running until `collect` takes its exit code.
fn kill_group(leader: Pid, limit: Duration, mut collect: impl FnMut()) -> io::Result<()> {
    kill_process_group(leader, Signal::KILL)?;
    let started = Instant::now();
    while started.elapsed() < limit {
        thread::sleep(Duration::from_millis(5));
        collect();
        if kill_process_group(leader, Signal::KILL).is_err() {
            return Ok(());
        }
    }
    let complaint = "it still runs after it was killed";
    Err(io::Error::new(io::ErrorKind::TimedOut, complaint))
}

/// The number of a process as the system takes it. `None` if no process can have it.
fn process_id(number: u32) -> Option<Pid> {
    i32::try_from(number).ok().and_then(Pid::from_raw)
}

/// The number of a process group that hStack could have started.
///
/// It is never 1, because a signal to that group goes to every process of the user.
pub(super) fn group_id(number: u32) -> Option<Pid> {
    process_id(number).filter(|group| *group != Pid::INIT)
}

/// Reads `ps -o etime`, which is `[[days-]hours:]minutes:seconds`.
fn elapsed(text: &str) -> Option<Duration> {
    let (days, clock) = text.split_once('-').unwrap_or(("0", text));
    let mut seconds = 0;
    for part in clock.split(':') {
        seconds = seconds * 60 + part.parse::<u64>().ok()?;
    }
    Some(Duration::from_secs(
        days.parse::<u64>().ok()? * 86400 + seconds,
    ))
}

/// Reads a line of `ps -o pgid=,stat=,pid=,etime=,comm=` if it is about a process of the group that
/// is not dead. A dead one has lost its name, and would hide what it has left behind.
fn group_member(line: &str, leader: u32) -> Option<GroupMember> {
    let mut rest = line;
    let mut word = || {
        let (word, after) = rest.trim_start().split_once(char::is_whitespace)?;
        rest = after;
        Some(word)
    };
    let (group, state, pid, age) = (word()?, word()?, word()?, word()?);
    let program = Path::new(rest.trim());
    let name = program.file_name()?.to_str()?;
    // macOS shows a program that begins or ends at this moment as `(sh)`.
    let in_brackets = name
        .strip_prefix('(')
        .and_then(|name| name.strip_suffix(')'));
    (group.parse() == Ok(leader) && !state.starts_with('Z')).then_some(())?;
    Some(GroupMember {
        pid: pid.parse().ok()?,
        name: in_brackets.unwrap_or(name).to_owned(),
        age: elapsed(age)?,
    })
}

/// Whether a line of `ps -o pgid=,stat=` is about a process of the group that is not dead.
fn is_alive_in(line: &str, group: Pid) -> bool {
    let mut words = line.split_whitespace();
    words.next().and_then(|word| word.parse().ok()) == Some(group.as_raw_nonzero().get())
        && !words.next().is_some_and(|state| state.starts_with('Z'))
}

/// Reads a field of the entry in the user database, of a user or of the one who runs hStack.
#[expect(unsafe_code, reason = "no safe crate here reads the user database")]
fn user_entry(
    user: Option<&str>,
    field: fn(&libc::passwd) -> *const libc::c_char,
) -> io::Result<OsString> {
    let user = user.map(CString::new).transpose()?;
    let mut entry = MaybeUninit::<libc::passwd>::uninit();
    let mut texts = vec![0; 16 * 1024];
    let mut found = ptr::null_mut();
    let (at, text, length) = (entry.as_mut_ptr(), texts.as_mut_ptr(), texts.len());
    let code = match &user {
        // SAFETY: `user` ends with a NUL, and the entry, the texts with their length and `found`
        // are ours and live longer than the call.
        Some(user) => unsafe { libc::getpwnam_r(user.as_ptr(), at, text, length, &raw mut found) },
        // SAFETY: as above.
        None => unsafe { libc::getpwuid_r(getuid().as_raw(), at, text, length, &raw mut found) },
    };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code));
    }
    // SAFETY: after a call that worked, `found` is NULL or leads to `entry`, which is filled then.
    let Some(known) = (unsafe { found.as_ref() }) else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such user"));
    };
    // SAFETY: each text of a filled entry ends with a NUL and lies in `texts`, which still lives.
    let text = unsafe { CStr::from_ptr(field(known)) };
    Ok(OsStr::from_bytes(text.to_bytes()).to_owned())
}

/// Whether hStack was started with this signal switched off, as `nohup` does.
#[expect(unsafe_code, reason = "rustix has no call for signal handlers")]
fn is_ignored(signal: i32) -> io::Result<bool> {
    let mut known = MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: without a new action the call only writes the present one to `known`, which is ours.
    let code = unsafe { libc::sigaction(signal, ptr::null(), known.as_mut_ptr()) };
    if code != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call worked, so it has filled `known`.
    Ok(unsafe { known.assume_init() }.sa_sigaction == libc::SIG_IGN)
}

impl System for Unix {
    const NULL_DEVICE: &'static str = "/dev/null";
    const PATH_SEPARATOR: char = ':';
    const SHARED_TEMPORARY: &'static [&'static str] = &["/tmp", "/var/tmp", "/usr/tmp"];
    /// Linux takes the time of a change from a clock that stands still for up to 10 ms.
    #[cfg(target_os = "linux")]
    const CHANGE_STEP: Duration = Duration::from_millis(20);

    fn tool_folders(tools: SystemTools) -> &'static [&'static str] {
        match tools {
            SystemTools::Base => &["/usr/bin", "/bin", "/usr/sbin", "/sbin"],
            SystemTools::WithPackages => &[
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/usr/bin",
                "/bin",
                "/usr/sbin",
                "/sbin",
            ],
        }
    }

    fn start(command: &Command<'_>) -> Result<Box<dyn Child>, FsError> {
        start(&[], command)
    }

    fn find_program(name: &OsStr, path: &OsStr) -> io::Result<Option<PathBuf>> {
        let can_start = |file: &Path| access(file, Access::EXEC_OK).is_ok() && !file.is_dir();
        if name.as_bytes().contains(&b'/') {
            let file = PathBuf::from(name);
            return Ok(can_start(&file).then_some(file));
        }
        Ok(env::split_paths(path)
            .map(|folder| folder.join(name))
            .find(|file| can_start(file)))
    }

    fn is_running(pid: u32) -> io::Result<bool> {
        let Some(pid) = process_id(pid) else {
            return Ok(false);
        };
        match test_kill_process(pid) {
            Ok(()) | Err(Errno::PERM) => Ok(true),
            Err(Errno::SRCH) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    fn group_of(leader: u32) -> io::Result<Vec<GroupMember>> {
        let listed = ask_system("ps", &["-A", "-o", "pgid=,stat=,pid=,etime=,comm="])?;
        let members = listed.lines().filter_map(|line| group_member(line, leader));
        Ok(members.collect())
    }

    fn stop_group(leader: u32) -> io::Result<()> {
        let leader = group_id(leader).ok_or(io::ErrorKind::InvalidInput)?;
        match kill_group(leader, KILL_LIMIT, || ()) {
            // It has ended by itself in the meantime.
            Err(error) if error.raw_os_error() == Some(libc::ESRCH) => Ok(()),
            // On Linux a dead process stays in the list until its parent takes its exit code. In
            // a container that can be never.
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {
                let listed = ask_system("ps", &["-A", "-o", "pgid=,stat="])?;
                if listed.lines().any(|line| is_alive_in(line, leader)) {
                    Err(error)
                } else {
                    Ok(())
                }
            }
            stopped => stopped,
        }
    }

    fn create_private_folder(path: &Path) -> io::Result<()> {
        DirBuilder::new().mode(0o700).create(path)
    }

    fn create_file(path: &Path, for_everyone: bool) -> io::Result<File> {
        let mode = if for_everyone { 0o644 } else { 0o600 };
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(path)
    }

    fn open_beneath(root: &Path, path: &Path) -> io::Result<File> {
        let no_link = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut folder = open(root, no_link | OFlags::DIRECTORY, Mode::empty())?;
        let mut parts = path.components().peekable();
        while let Some(Component::Normal(name)) = parts.next() {
            if parts.peek().is_some() {
                folder = openat(&folder, name, no_link | OFlags::DIRECTORY, Mode::empty())?;
                continue;
            }
            // A pipe that nobody writes to would block the call without NONBLOCK.
            let file = openat(&folder, name, no_link | OFlags::NONBLOCK, Mode::empty())?;
            let file = File::from(file);
            let known = file.metadata()?;
            if known.is_file() && known.nlink() == 1 {
                return Ok(file);
            }
            break;
        }
        Err(io::ErrorKind::InvalidInput.into())
    }

    fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
        Self::create_private_folder(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let (old, new) = (entry.path(), to.join(entry.file_name()));
            let kind = entry.file_type()?;
            if kind.is_dir() {
                Self::copy_folder(&old, &new)?;
            } else if kind.is_symlink() {
                symlink(fs::read_link(&old)?, &new)?;
            } else if kind.is_fifo() {
                // Opening it, as a copy does, would wait for someone who writes to it.
                mkfifoat(CWD, &new, Mode::RUSR | Mode::WUSR)?;
                fs::set_permissions(&new, entry.metadata()?.permissions())?;
            } else {
                // On macOS this makes a clone, which shares its data with the old file.
                fs::copy(&old, &new)?;
            }
        }
        fs::set_permissions(to, fs::metadata(from)?.permissions())
    }

    fn link_new(from: &Path, to: &Path) -> io::Result<()> {
        fs::hard_link(from, to)
    }

    fn make_link(target: &Path, link: &Path) -> io::Result<()> {
        symlink(target, link)
    }

    fn sync_folder(path: &Path) -> io::Result<()> {
        File::open(path)?.sync_all()
    }

    fn make_writable(folder: &Path) -> io::Result<()> {
        fs::set_permissions(folder, Permissions::from_mode(0o700))?;
        for entry in fs::read_dir(folder)?.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                // One folder that stays closed must not keep the others closed.
                let _ = Self::make_writable(&entry.path());
            }
        }
        Ok(())
    }

    fn change_marks(path: &Path) -> io::Result<[u64; 4]> {
        let known = fs::symlink_metadata(path)?;
        let nanoseconds =
            |seconds: i64, rest: i64| (seconds * 1_000_000_000 + rest).cast_unsigned();
        Ok([
            known.mode().into(),
            known.size(),
            nanoseconds(known.mtime(), known.mtime_nsec()),
            nanoseconds(known.ctime(), known.ctime_nsec()),
        ])
    }

    fn is_same_file(one: &Path, other: &Path) -> io::Result<bool> {
        let (one, other) = (fs::metadata(one)?, fs::metadata(other)?);
        Ok((one.dev(), one.ino()) == (other.dev(), other.ino()))
    }

    fn open_lock(path: &Path, create: bool) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(create)
            .create(create)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        if create {
            file.set_permissions(Permissions::from_mode(0o600))?;
        }
        Ok(file)
    }

    fn home_of(user: Option<&str>) -> io::Result<PathBuf> {
        match env::var_os("HOME") {
            Some(home) if user.is_none() && !home.is_empty() => Ok(home.into()),
            _ => user_entry(user, |entry| entry.pw_dir).map(PathBuf::from),
        }
    }

    fn user_name() -> io::Result<String> {
        let name = user_entry(None, |entry| entry.pw_name)?;
        name.into_string()
            .map_err(|_| io::ErrorKind::InvalidData.into())
    }

    #[expect(unsafe_code, reason = "a signal handler must keep to a few calls")]
    fn listen_for_stop() -> io::Result<()> {
        for signal in [SIGINT, SIGTERM, SIGHUP] {
            if is_ignored(signal)? {
                continue;
            }
            let note = move || {
                let _ =
                    FIRST_SIGNAL.compare_exchange(0, signal, Ordering::SeqCst, Ordering::SeqCst);
            };
            // SAFETY: the handler only changes an atomic number, which a handler may do.
            unsafe { signal_hook::low_level::register(signal, note) }?;
        }
        Ok(())
    }

    #[expect(unsafe_code, reason = "a signal handler must keep to a few calls")]
    fn end_at_once(ctrl_c: u8) -> io::Result<()> {
        for (signal, code) in [
            (SIGINT, ctrl_c),
            (SIGTERM, StopSignal::Terminate.exit_code()),
            (SIGHUP, StopSignal::Hangup.exit_code()),
        ] {
            if is_ignored(signal)? {
                continue;
            }
            let end = move || signal_hook::low_level::exit(code.into());
            // SAFETY: the handler only calls `_exit`, which a handler may do.
            unsafe { signal_hook::low_level::register(signal, end) }?;
        }
        Ok(())
    }

    fn stop_signal() -> Option<StopSignal> {
        match FIRST_SIGNAL.load(Ordering::SeqCst) {
            SIGINT => Some(StopSignal::Interrupt),
            SIGTERM => Some(StopSignal::Terminate),
            SIGHUP => Some(StopSignal::Hangup),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_that_is_everybody_gets_no_signal() {
        assert_eq!(Pid::INIT.as_raw_nonzero().get(), 1);
        for number in [0, 1, u32::MAX] {
            assert_eq!(group_id(number), None);
        }
        assert_eq!(group_id(2), Pid::from_raw(2));
    }

    #[test]
    fn a_group_that_outlives_the_limit_is_not_called_stopped() {
        let mut child = process::Command::new("/bin/sleep")
            .arg("60")
            .process_group(0)
            .spawn()
            .unwrap();
        // Without any time left, nobody has seen it end.
        let error = kill_group(Pid::from_child(&child), Duration::ZERO, || ()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn an_age_is_read_in_each_form() {
        for (text, seconds) in [
            ("00:07", Some(7)),
            ("02:03", Some(123)),
            ("01:00:00", Some(3600)),
            ("12-01:02:03", Some(12 * 86400 + 3723)),
            ("-", None),
            ("", None),
        ] {
            assert_eq!(elapsed(text), seconds.map(Duration::from_secs), "{text}");
        }
    }

    #[test]
    fn a_line_of_ps_gives_a_member_of_its_group() {
        let line = "  500 S+    501 01:02 /Applications/A b.app/Contents/A b  ";
        let member = group_member(line, 500).unwrap();
        assert_eq!((member.pid, member.name.as_str()), (501, "A b"));
        assert_eq!(member.age, Duration::from_secs(62));
        assert!(group_member(line, 501).is_none());
        let ending = group_member("500 Ss 500 00:01 (sh)", 500).unwrap();
        assert_eq!((ending.pid, ending.name.as_str()), (500, "sh"));
        for broken in [
            "",
            "500",
            "500 S 501 00:01",
            "500 S x 00:01 sh",
            "500 S 501 now sh",
            "500 Z 501 00:01 <defunct>",
        ] {
            assert!(group_member(broken, 500).is_none(), "{broken}");
        }
    }
}
