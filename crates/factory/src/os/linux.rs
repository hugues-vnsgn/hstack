//! The cage of Linux: a private view of the computer, made by `bubblewrap`.
//!
//! hStack starts `bwrap`, `bwrap` makes the view and starts hStack again as process 1 in it
//! (`inside.rs`), and that starts the program. Two pipes connect the two hStacks. One closes when the
//! outer one is gone, and then the kernel ends all in the cage. On the other one the inner hStack
//! says when the program starts and how it ended.

mod check;
mod door;
mod filter;
mod inside;
#[cfg(test)]
mod live_tests;
mod view;
#[cfg(test)]
mod view_tests;

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, BufRead, BufReader, PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use door::Door;
use inside::{Files, Word};
use view::{DOOR, OWN_PROGRAM, ThisComputer, View, view};

use crate::os::cage::{Cage, CageError};
use crate::os::fs::{FsError, remove_folder, resolve, write_atomic};
use crate::os::process::Command;
use crate::os::system::{Cages, Child, Confinement};
use crate::os::unix::{self, Session};
use crate::types::DoctorCheck;

/// The full path, so that no folder of a `PATH` can put something else in its place. Ubuntu's rules
/// for user namespaces name it so too.
const BWRAP: &str = "/usr/bin/bwrap";

pub(super) struct Bubblewrap;

impl Cages for Bubblewrap {
    /// The rules file has one argument on each line.
    const UNSAFE_IN_PATHS: &'static [char] = &['\n', '\0'];
    const IS_SUPPORTED: bool = true;
    const HIDDEN_SESSION: Option<&'static str> = Some("XDG_RUNTIME_DIR");

    /// Writes the arguments of `bwrap` to `rules_file` with the extension `bwrap`, one on each
    /// line.
    fn ready(cage: &Cage, rules_file: &Path) -> Result<Box<dyn Confinement>, CageError> {
        if !Path::new(BWRAP).is_file() {
            return Err(CageError::System(check::MISSING.to_owned()));
        }
        let door = match cage {
            Cage::Worker(_) => {
                let folder = rules_file.parent().unwrap_or(Path::new("."));
                Some(Door::open(folder).map_err(|source| FsError::new(folder, source))?)
            }
            Cage::Check(_) => None,
        };
        let view = view(cage, door.as_ref().map(Door::socket), &ThisComputer)?;
        let mut rules: Vec<&OsStr> = view.args.iter().map(OsString::as_os_str).collect();
        rules.extend(["--chdir".as_ref(), view.work.as_os_str()]);
        let rules = rules.join("\n".as_ref()).into_string();
        let rules = rules.expect("a checked path is text") + "\n";
        write_atomic(&rules_file.with_extension("bwrap"), rules.as_bytes())?;
        Ok(Box::new(Ready { view, door }))
    }

    /// The outer end of a door that hStack did not close.
    fn clear_leftover(folder: &Path) {
        remove_folder(&folder.join(door::FOLDER));
    }

    fn check() -> DoctorCheck {
        check::check()
    }

    fn run_if_inside() {
        inside::run_if_inside();
    }
}

/// A view to start programs in, with the outer end of its door.
struct Ready {
    view: View,
    door: Option<Door>,
}

impl Confinement for Ready {
    fn start(&self, command: &Command<'_>) -> Result<Box<dyn Child>, FsError> {
        let failed = |source| FsError::new(BWRAP, source);
        let own_program = own_program()?;
        let (filter, mut filter_in) = io::pipe().map_err(failed)?;
        // A pipe holds much more than the few lines of the filter.
        filter_in.write_all(&filter::program()).map_err(failed)?;
        drop(filter_in);
        let (life, alive) = io::pipe().map_err(failed)?;
        let (words, say) = io::pipe().map_err(failed)?;
        let (stdout, stdout_in) = io::pipe().map_err(failed)?;
        let (stderr, stderr_in) = io::pipe().map_err(failed)?;

        let inner = Files {
            life: life.as_raw_fd(),
            words: say.as_raw_fd(),
            stdout: stdout_in.as_raw_fd(),
            stderr: stderr_in.as_raw_fd(),
        };
        let cwd = command.cwd.map_or_else(|| self.view.work.clone(), resolve);
        let mut wrapper = vec![BWRAP.into()];
        wrapper.extend(put_there(&own_program, OWN_PROGRAM));
        wrapper.extend_from_slice(&self.view.args);
        wrapper.extend(["--chdir".into(), cwd.into()]);
        wrapper.extend(["--seccomp".into(), filter.as_raw_fd().to_string().into()]);
        wrapper.extend(["--".into(), OWN_PROGRAM.into()]);
        let door = self.door.as_ref().map(|_| DOOR);
        wrapper.extend(inside::arguments(&inner, command.until, door));
        let wrapper: Vec<&OsStr> = wrapper.iter().map(OsString::as_os_str).collect();
        let passed_on = [
            own_program.as_raw_fd(),
            filter.as_raw_fd(),
            inner.life,
            inner.words,
            inner.stdout,
            inner.stderr,
        ];
        let bwrap = unix::start_session(&wrapper, command, |start| pass_on(start, passed_on))?;
        Ok(Box::new(Caged {
            bwrap,
            alive: Some(alive),
            words: listen(words),
            stdout: Some(stdout),
            stderr: Some(stderr),
            has_started: false,
            ended: None,
        }))
    }
}

/// hStack itself, as it runs now. The name of its file can lead to another program by now, such as a
/// newer hStack.
fn own_program() -> Result<File, FsError> {
    #[cfg(debug_assertions)]
    if let Some(built) = built_beside_test() {
        return File::open(&built).map_err(|source| FsError::new(built, source));
    }
    let running = "/proc/self/exe";
    File::open(running).map_err(|source| FsError::new(running, source))
}

/// Puts the content of an open program into a cage, where nobody can change it, because `/` is
/// read-only there. `--ro-bind-fd` would not do: it looks for the file by its name, and on Ubuntu
/// 24.04 it does not compare what it found with the open one. Nor would `--ro-bind-data`: it shows a
/// file that is deleted already, and Ubuntu's rules for `bwrap` start no such file.
fn put_there(program: &File, path: &str) -> [OsString; 5] {
    let number = program.as_raw_fd().to_string();
    ["--perms", "0555", "--file", &number, path].map(OsString::from)
}

/// The hStack that Cargo built in a folder above this program, if this is a test. A test cannot be
/// process 1 of a cage, because it has no hidden command.
#[cfg(debug_assertions)]
fn built_beside_test() -> Option<std::path::PathBuf> {
    let own = std::env::current_exe().ok()?;
    if own.file_name()? == "hstack" {
        return None;
    }
    let mut built = own.ancestors().skip(1).map(|folder| folder.join("hstack"));
    built.find(|program| program.is_file())
}

/// Lets `bwrap` have these open files besides its input and output, and no others.
#[expect(unsafe_code, reason = "std closes all files or none")]
fn pass_on<const N: usize>(start: &mut std::process::Command, files: [RawFd; N]) {
    let only_these = move || {
        close_on_start()?;
        for file in files {
            // SAFETY: the call takes numbers. The files stay open in the outer hStack until the
            // program has started, and a wrong number would only fail.
            if unsafe { libc::fcntl(file, libc::F_SETFD, 0) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    };
    // SAFETY: between the fork and the start of `bwrap` it only makes system calls, which a forked
    // process may do. It takes no lock and no memory.
    unsafe { start.pre_exec(only_these) };
}

/// Marks every open file but the three standard ones, so that no program started from here gets it.
#[expect(unsafe_code, reason = "no safe crate here has this call")]
fn close_on_start() -> io::Result<()> {
    const CLOSE_RANGE_CLOEXEC: libc::c_uint = 4;
    let (first, last): (libc::c_uint, libc::c_uint) = (3, libc::c_uint::MAX);
    // SAFETY: the call takes numbers and changes only a mark of each open file.
    let done = unsafe { libc::syscall(libc::SYS_close_range, first, last, CLOSE_RANGE_CLOEXEC) };
    if done != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// `bwrap` or the inner hStack ended before the program started. So the program is not to blame.
#[derive(Debug, thiserror::Error)]
#[error("the cage did not start, and `hstack doctor` says what to do ({said})")]
struct NoCage {
    said: String,
}

/// Reads what the inner hStack says. The channel closes when the inner hStack is gone.
fn listen(words: PipeReader) -> Receiver<Word> {
    let (heard, all) = mpsc::channel();
    thread::spawn(move || {
        let lines = BufReader::new(words).lines().map_while(Result::ok);
        for word in lines.map_while(|line| Word::read(&line)) {
            if heard.send(word).is_err() {
                return;
            }
        }
    });
    all
}

/// How long a cage gets to end by itself before it is killed, and its last words to arrive.
const END_LIMIT: Duration = Duration::from_secs(2);

/// A program in its cage.
struct Caged {
    bwrap: Session,
    /// The inner hStack ends the cage as soon as this is closed.
    alive: Option<PipeWriter>,
    words: Receiver<Word>,
    stdout: Option<PipeReader>,
    stderr: Option<PipeReader>,
    has_started: bool,
    ended: Option<i32>,
}

impl Child for Caged {
    fn pid(&self) -> u32 {
        self.bwrap.pid()
    }

    fn leader(&self) -> Option<&'static str> {
        Some("bwrap")
    }

    fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        self.bwrap.take_stdin()
    }

    fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(self.stdout.take()?))
    }

    fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(self.stderr.take()?))
    }

    fn wait(&mut self, limit: Duration) -> io::Result<Option<i32>> {
        let started = Instant::now();
        while self.ended.is_none() {
            let left = limit.saturating_sub(started.elapsed());
            match self.words.recv_timeout(left) {
                Ok(Word::Started) => self.has_started = true,
                Ok(Word::Ended(code)) => self.ended = Some(code),
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                // The cage is gone, and the program had no end of its own.
                Err(RecvTimeoutError::Disconnected) => {
                    let left = limit.saturating_sub(started.elapsed());
                    let code = self.bwrap.wait(left)?;
                    // `bwrap` gives the signal that ended process 1 as a shell does.
                    let signal = |code| if code > 128 { 128 - code } else { code };
                    return Ok(code.map(signal));
                }
            }
        }
        Ok(self.ended)
    }

    /// All of the cage is gone, so both pipes end as soon as the threads that read them have their
    /// turn. The limit is for a program elsewhere that got hold of an end.
    fn why_not_started(&mut self) -> Option<FsError> {
        let deadline = Instant::now() + END_LIMIT;
        let left = || deadline.saturating_duration_since(Instant::now());
        while !self.has_started
            && let Ok(word) = self.words.recv_timeout(left())
        {
            self.has_started = word == Word::Started;
        }
        if self.has_started {
            return None;
        }
        let (sender, said) = mpsc::channel();
        if let Some(stderr) = self.bwrap.take_stderr() {
            thread::spawn(move || {
                let mut said = Vec::new();
                let _ = stderr.take(4096).read_to_end(&mut said);
                let _ = sender.send(said);
            });
        }
        let said = said.recv_timeout(left()).unwrap_or_default();
        let said = String::from_utf8_lossy(&said).trim().to_owned();
        Some(FsError::new(BWRAP, io::Error::other(NoCage { said })))
    }

    fn stop_all(&mut self) {
        // The inner hStack ends now. `bwrap` ends by itself only after it, and the kernel lets it go
        // only once nothing of the cage is left. A kill would give no such order.
        if self.alive.take().is_some() {
            let _ = self.bwrap.wait(END_LIMIT);
        }
        self.bwrap.stop_all();
    }
}

impl Drop for Caged {
    fn drop(&mut self) {
        self.stop_all();
    }
}
