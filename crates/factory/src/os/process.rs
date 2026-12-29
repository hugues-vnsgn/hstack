//! Starting programs, watching them, and ending them with everything they started.
//!
//! There are two ways to start one. [`run`] is for hStack's own tools, such as `git` and `gh`, and
//! for the install commands of a repo. [`run_caged`] is for every worker and every Tier 1, format
//! or hidden test command. Both stop the whole tree of processes when the program ends, when its
//! time is up and when hStack itself must end, so nothing that a program starts outlives it.
//!
//! One gap is as wide as in 0.3.1. On macOS and Linux the tree is a process group, and a process
//! that moves to a session of its own is no part of it. It goes on, in the cage that it started in.
//! A cage on Linux has no such gap, because the kernel ends all processes in it together.
//!
//! While a program runs, its [`ChildRecord`] names it on the disk. If hStack is killed, the next
//! hStack that works on the run gives that file to [`stop_leftover`]. The record is the JSON object
//! `{"pid": <number>, "cli": <name>, "started": <seconds since 1970>}`, and the file's time of
//! change is the last sign of life of the hStack that waited. 0.3.1 writes the same, so either
//! program can clean up after the other.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::os::Current;
use crate::os::cage::ReadyCage;
use crate::os::fs::{FsError, write_atomic_unsaved};
use crate::os::stop::{self, CHECK_EVERY, StopSignal, Stopped};
use crate::os::system::{Child, System};
use crate::types::Ended;

/// How often hStack says that it still waits for a program.
pub const HEARTBEAT: Duration = Duration::from_secs(10);

/// The file that swallows everything written to it and is always empty.
pub const NULL_DEVICE: &str = Current::NULL_DEVICE;

/// All variables that a program gets. It inherits none from hStack.
pub type Env = BTreeMap<String, OsString>;

/// A program to start, and how long it may run.
#[derive(Debug, Clone)]
pub struct Command<'a> {
    /// A path, or a name to look up in the `PATH` of `env`.
    pub program: OsString,
    pub args: Vec<OsString>,
    pub env: &'a Env,
    pub timeout: Duration,
    /// Where it starts, or the folder of hStack itself.
    pub cwd: Option<&'a Path>,
    /// What it can read, or `None` for nothing.
    pub stdin: Option<&'a [u8]>,
    pub until: Until,
    pub record: Option<ChildRecord<'a>>,
}

/// When a program counts as ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Until {
    /// When it has left. What it started is stopped, and its output so far counts. A program that
    /// it put into a session of its own goes on, and can hold up the result for 2 seconds.
    #[default]
    Exit,
    /// When it has left and nothing that it started can still write output. So a command that
    /// leaves a program in the background with its output open runs out of time. If that program
    /// is in a session of its own, it goes on, and the output of the command is lost.
    OutputEnds,
}

/// Where a running program is named, so that a later hStack can stop it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChildRecord<'a> {
    pub path: &'a Path,
    /// The name of the program file that will run, such as `claude`, without the cage around it. If
    /// a part of the cage leads the group, as `bwrap` does on Linux, the record names that instead.
    pub name: &'a str,
}

impl<'a> Command<'a> {
    pub fn new(program: impl Into<OsString>, env: &'a Env, timeout: Duration) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env,
            timeout,
            cwd: None,
            stdin: None,
            until: Until::default(),
            record: None,
        }
    }

    #[must_use]
    pub fn args(mut self, args: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    #[must_use]
    pub fn cwd(mut self, folder: &'a Path) -> Self {
        self.cwd = Some(folder);
        self
    }

    #[must_use]
    pub fn stdin(mut self, input: &'a [u8]) -> Self {
        self.stdin = Some(input);
        self
    }

    #[must_use]
    pub fn until(mut self, until: Until) -> Self {
        self.until = until;
        self
    }

    #[must_use]
    pub fn record(mut self, record: ChildRecord<'a>) -> Self {
        self.record = Some(record);
        self
    }
}

/// How a program ended and all that it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub end: Ended,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub duration: Duration,
}

/// Why there is no [`Exit`]. A program that fails or runs out of time is no error here.
#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    /// The program could not start, its cage did not stand, or its record could not be written.
    #[error("{0}")]
    Start(#[from] FsError),
    /// The program started, but the system does not say how it ended. It may have done its work.
    #[error("cannot tell how it ended: {0}")]
    Lost(FsError),
    /// hStack must end. The program and everything it started are gone already.
    #[error("{0}")]
    Stopped(#[from] Stopped),
}

/// Sees a program while it runs. [`run_caged`] calls it from the thread that waits.
pub trait Watch {
    /// Comes once right after the start and then every [`HEARTBEAT`]. `output` is what the program
    /// wrote to stdout since the last call, and it can end in the middle of a line.
    fn beat(&mut self, pid: u32, output: &[u8]);
}

/// Runs a program without a cage and waits for its end.
///
/// # Errors
///
/// If it cannot start, if its end stays unknown, and if hStack must end.
pub fn run(command: &Command<'_>) -> Result<Exit, ProcessError> {
    supervise(|| Current::start(command), command, None, &WITH_STOP)
}

/// Runs a program under the rules of a cage and waits for its end.
///
/// # Errors
///
/// If it cannot start, if its end stays unknown, and if hStack must end.
pub fn run_caged(
    command: &Command<'_>,
    cage: &ReadyCage,
    watch: Option<&mut dyn Watch>,
) -> Result<Exit, ProcessError> {
    supervise(|| cage.0.start(command), command, watch, &WITH_STOP)
}

/// What the caller's thread does besides waiting. A test takes a quicker pulse and its own signal.
struct Pulse {
    heartbeat: Duration,
    stop: fn() -> Option<StopSignal>,
}

const WITH_STOP: Pulse = Pulse {
    heartbeat: HEARTBEAT,
    stop: stop::signal,
};

/// How long the output of an ended program may take to arrive.
const DRAIN: Duration = Duration::from_secs(2);
const DRAIN_AFTER_TIMEOUT: Duration = Duration::from_secs(5);

fn supervise(
    start: impl FnOnce() -> Result<Box<dyn Child>, FsError>,
    command: &Command<'_>,
    watch: Option<&mut dyn Watch>,
    pulse: &Pulse,
) -> Result<Exit, ProcessError> {
    if let Some(signal) = (pulse.stop)() {
        return Err(Stopped(signal).into());
    }
    let started = Instant::now();
    let mut child = start()?;
    let output = Output::collect(child.as_mut());
    if let (Some(input), Some(mut pipe)) = (command.stdin, child.take_stdin()) {
        let input = input.to_vec();
        // The program may leave without reading all of it.
        thread::spawn(move || pipe.write_all(&input).is_ok());
    }
    let waited = wait(child.as_mut(), &output, command, watch, pulse, started);
    child.stop_all();
    if let Some(record) = command.record {
        let _ = fs::remove_file(record.path);
    }
    let end = waited?.map_or(Ended::TimedOut, Ended::Exited);
    if let Some(error) = child.why_not_started() {
        return Err(error.into());
    }
    let limit = match (command.until, end) {
        (Until::OutputEnds, Ended::TimedOut) => DRAIN_AFTER_TIMEOUT,
        _ => DRAIN,
    };
    let is_whole = output.has_ended(limit);
    let (stdout, stderr) = match command.until {
        Until::OutputEnds if !is_whole => Default::default(),
        _ => (take(&output.stdout), take(&output.stderr)),
    };
    Ok(Exit {
        end,
        stdout,
        stderr,
        duration: started.elapsed(),
    })
}

/// Gives the exit code, or `None` once the time is up.
fn wait(
    child: &mut dyn Child,
    output: &Output,
    command: &Command<'_>,
    mut watch: Option<&mut dyn Watch>,
    pulse: &Pulse,
    started: Instant,
) -> Result<Option<i32>, ProcessError> {
    if let Some(record) = command.record {
        record.write(child.pid(), child.leader().unwrap_or(record.name))?;
    }
    let mut next_beat = Duration::ZERO;
    let mut seen = 0;
    loop {
        if let Some(signal) = (pulse.stop)() {
            return Err(Stopped(signal).into());
        }
        let now = started.elapsed();
        if now >= command.timeout {
            return Ok(None);
        }
        if now >= next_beat {
            next_beat = now + pulse.heartbeat;
            if let Some(record) = command.record {
                record.touch();
            }
            if let Some(watch) = &mut watch {
                let new = lock(&output.stdout)[seen..].to_vec();
                seen += new.len();
                watch.beat(child.pid(), &new);
            }
        }
        let limit = (command.timeout - now).min(CHECK_EVERY);
        // The number of a program that has left can go to a new one as soon as `wait` has its exit
        // code. So with `OutputEnds` that comes last, right before the rest is stopped.
        let has_ended = output.has_ended(limit);
        if has_ended || command.until == Until::Exit {
            let limit = if has_ended { limit } else { Duration::ZERO };
            let code = child
                .wait(limit)
                .map_err(|source| ProcessError::Lost(FsError::new(&command.program, source)))?;
            if code.is_some() {
                return Ok(code);
            }
        }
    }
}

/// What a program has written so far. A thread for each pipe reads it, until the value is dropped.
struct Output {
    stdout: Arc<Mutex<Vec<u8>>>,
    stderr: Arc<Mutex<Vec<u8>>>,
    /// Closed as soon as both pipes are.
    open: Receiver<Infallible>,
}

impl Output {
    fn collect(child: &mut dyn Child) -> Self {
        let (open, closed) = mpsc::channel();
        Self {
            stdout: read_all(child.take_stdout(), open.clone()),
            stderr: read_all(child.take_stderr(), open),
            open: closed,
        }
    }

    /// Whether nobody can write any more. Waits at most `limit` for that.
    fn has_ended(&self, limit: Duration) -> bool {
        self.open.recv_timeout(limit) == Err(RecvTimeoutError::Disconnected)
    }
}

fn read_all(stream: Option<Box<dyn Read + Send>>, open: Sender<Infallible>) -> Arc<Mutex<Vec<u8>>> {
    let kept = Arc::new(Mutex::default());
    if let Some(mut stream) = stream {
        let into = Arc::downgrade(&kept);
        thread::spawn(move || {
            let _open = open;
            let mut chunk = vec![0; 1 << 16];
            loop {
                let count = match stream.read(&mut chunk) {
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Ok(0) | Err(_) => return,
                    Ok(count) => count,
                };
                let Some(kept) = into.upgrade() else { return };
                lock(&kept).extend_from_slice(&chunk[..count]);
            }
        });
    }
    kept
}

fn lock(kept: &Mutex<Vec<u8>>) -> MutexGuard<'_, Vec<u8>> {
    kept.lock().expect("no thread panics while it holds this")
}

fn take(kept: &Mutex<Vec<u8>>) -> Vec<u8> {
    mem::take(&mut *lock(kept))
}

impl ChildRecord<'_> {
    /// Until this is done, nobody can find the program of a killed hStack. So it is quick, and a
    /// power cut ends the program anyway.
    fn write(&self, pid: u32, name: &str) -> Result<(), FsError> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder).map_err(|source| FsError::new(folder, source))?;
        }
        let record = json!({"pid": pid, "cli": name, "started": seconds(SystemTime::now())});
        write_atomic_unsaved(self.path, format!("{record}\n").as_bytes())
    }

    /// Notes that hStack still waits. If the record is gone, the program goes on without it.
    fn touch(&self) {
        let _ = File::options()
            .append(true)
            .open(self.path)
            .and_then(|file| file.set_modified(SystemTime::now()));
    }
}

fn seconds(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// Asks a program of the system, in words that no language setting changes. It goes on when hStack
/// must end, because the answer can be about what to stop.
pub(super) fn ask_system(program: &str, args: &[&str]) -> io::Result<String> {
    let mut env = Env::from([("LANG", "C"), ("LC_ALL", "C")].map(|(k, v)| (k.into(), v.into())));
    let path = search_path(&[], SystemTools::Base).map_err(io::Error::other)?;
    env.insert("PATH".into(), path);
    let command = Command::new(program, &env, HEARTBEAT).args(args);
    let pulse = Pulse {
        stop: || None,
        ..WITH_STOP
    };
    let done =
        supervise(|| Current::start(&command), &command, None, &pulse).map_err(io::Error::other)?;
    if done.end.is_success() {
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    } else {
        let complaint = String::from_utf8_lossy(&done.stderr);
        Err(io::Error::other(format!("{program}: {complaint}")))
    }
}

/// Whether the name of a leftover program must fit its record too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameCheck {
    /// A worker keeps its name, and so does the cage that leads it on Linux.
    MustMatch,
    /// A command such as `sh -c "exec node"` changes its name, so its number and its start decide.
    Ignore,
}

/// What became of the program that a [`ChildRecord`] names.
#[derive(Debug)]
pub enum Leftover {
    /// There is no record, or none that can be read.
    NoRecord,
    /// It has ended, or a new program has its number.
    Ended,
    Stopped,
    /// It could not be stopped, or the system did not say whether it runs.
    StillRuns(io::Error),
}

/// Stops what a killed hStack left running, and deletes the record.
///
/// The record stays if the program may still run, so that the next hStack can try again.
///
/// A number is given to a new process once the old one is gone, so the start time must fit too. A
/// program that ended but left a child behind counts as running if that child started before the
/// last sign of life in the record. If every process of the group started later, nobody can tell
/// whose they are. Then this stops nothing and logs a warning that names the group.
pub fn stop_leftover(record: &Path, name: NameCheck) -> Leftover {
    stop_recorded(record, name, HEARTBEAT, Current::stop_group)
}

/// How far the start of a program can lie from the time in its record.
const START_SLACK: f64 = 2.0;

fn stop_recorded(
    record: &Path,
    name: NameCheck,
    heartbeat: Duration,
    stop: impl Fn(u32) -> io::Result<()>,
) -> Leftover {
    let Some(known) = Recorded::read(record) else {
        return Leftover::NoRecord;
    };
    let stopped = known.still_runs(name, heartbeat).and_then(|runs| {
        if runs {
            stop(known.pid)?;
            return Ok(Leftover::Stopped);
        }
        Ok(Leftover::Ended)
    });
    match stopped {
        Ok(left) => {
            let _ = fs::remove_file(record);
            left
        }
        Err(error) => Leftover::StillRuns(error),
    }
}

/// What a [`ChildRecord`] says. Times are in seconds since 1970.
struct Recorded {
    pid: u32,
    name: String,
    started: f64,
    last_seen: f64,
}

impl Recorded {
    fn read(path: &Path) -> Option<Self> {
        let record: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        let last_seen = fs::metadata(path).and_then(|known| known.modified()).ok()?;
        Some(Self {
            pid: u32::try_from(record.get("pid")?.as_u64()?)
                .ok()
                .filter(|pid| *pid > 0)?,
            name: record
                .get("cli")?
                .as_str()
                .filter(|name| !name.is_empty())?
                .to_owned(),
            started: record.get("started")?.as_f64()?,
            last_seen: seconds(last_seen),
        })
    }

    fn still_runs(&self, name: NameCheck, heartbeat: Duration) -> io::Result<bool> {
        let group = Current::group_of(self.pid)?;
        let now = seconds(SystemTime::now());
        let starts = || group.iter().map(|member| now - member.age.as_secs_f64());
        if let Some(at) = group.iter().position(|member| member.pid == self.pid) {
            let is_near = |start: f64| (start - self.started).abs() <= START_SLACK;
            let fits = name == NameCheck::Ignore || group[at].name == self.name;
            return Ok(fits && starts().nth(at).is_some_and(is_near));
        }
        // The number stays taken while anything of the group runs. So the group is still ours if
        // a part of it started while hStack was alive, and the record proves that up to a beat.
        let latest = self.last_seen + heartbeat.as_secs_f64() + START_SLACK;
        if starts().any(|start| (self.started - START_SLACK..=latest).contains(&start)) {
            return Ok(true);
        }
        if starts().any(|start| start > latest) {
            let group = self.pid;
            log::warn!(
                "process group {group} still runs. It is either left over from the killed run or \
                 another program's. See it with `pgrep -lfg {group}`, and stop it with \
                 `kill -- -{group}` if it is yours"
            );
        }
        Ok(false)
    }
}

/// Whether a process with this number runs, no matter whose it is. A system that cannot tell counts
/// it as running.
pub fn is_running(pid: u32) -> bool {
    Current::is_running(pid).unwrap_or(true)
}

/// Looks for a program in the `PATH` of `env`. A name with a folder in it is not looked up there,
/// only checked.
pub fn find_program(name: &str, env: &Env) -> Option<PathBuf> {
    Current::find_program(name.as_ref(), env.get("PATH")?)
        .ok()
        .flatten()
}

/// Which folders of the system a `PATH` ends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemTools {
    /// Only what the system ships. For Git, installs and Tier 1.
    Base,
    /// Also where package managers put programs. For workers and `gh`.
    WithPackages,
}

/// A folder that no `PATH` can hold, because the character between two folders is in its name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{} must not contain '{}'", folder.display(), Current::PATH_SEPARATOR)]
pub struct PathEntryError {
    pub folder: PathBuf,
}

/// Builds a `PATH`: the given folders in their order, then those of the system, each one once.
///
/// # Errors
///
/// Refuses a folder with a `:` in its name, or a `;` on Windows.
pub fn search_path(first: &[&Path], system_tools: SystemTools) -> Result<OsString, PathEntryError> {
    let own = Current::tool_folders(system_tools).iter().map(Path::new);
    let mut folders: Vec<&Path> = Vec::new();
    for folder in first.iter().copied().chain(own) {
        if folder.to_string_lossy().contains(Current::PATH_SEPARATOR) {
            let folder = folder.to_owned();
            return Err(PathEntryError { folder });
        }
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    let separator = Current::PATH_SEPARATOR.to_string();
    let folders: Vec<&OsStr> = folders.into_iter().map(Path::as_os_str).collect();
    Ok(folders.join(separator.as_ref()))
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod caged_tests;
#[cfg(test)]
#[cfg(unix)]
mod unix_tests;
