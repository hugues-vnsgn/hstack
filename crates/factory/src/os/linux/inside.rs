//! Process 1 of every cage: hStack itself, as the hidden command `__cage`.
//!
//! It starts the program and ends with it, or as soon as the hStack outside is gone. The kernel
//! ends all other processes of the cage with it. Nothing in the cage can stop or read it.

use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::os::fd::{FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{self, Command};
use std::thread;

use rustix::io::Errno;
use rustix::process::{WaitOptions, setsid, wait};
use signal_hook::low_level::exit;

use super::door;
use crate::os::process::Until;

/// The hidden command. Only the hStack outside starts it.
const COMMAND: &str = "__cage";
/// What stands in the place of the door if there is none.
const NO_DOOR: &str = "-";
/// The exit code of a program that could not start, as `sandbox-exec` gives it on macOS.
const NOT_STARTED: i32 = 71;

/// What the inner hStack tells the outer one, a line each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Word {
    /// The cage stands, and the program starts now.
    Started,
    /// The program has ended with this code. A signal is its number below zero.
    Ended(i32),
}

impl Word {
    pub(super) fn read(line: &str) -> Option<Self> {
        match line.split_once(' ') {
            None => (line == "started").then_some(Self::Started),
            Some(("ended", code)) => code.parse().ok().map(Self::Ended),
            Some(_) => None,
        }
    }

    fn say(self, mut to: impl Write) -> io::Result<()> {
        match self {
            Self::Started => to.write_all(b"started\n"),
            Self::Ended(code) => to.write_all(format!("ended {code}\n").as_bytes()),
        }
    }
}

/// The open files that the inner hStack gets besides the input of the program.
pub(super) struct Files<T> {
    /// Closed as soon as the outer hStack is gone.
    pub(super) life: T,
    /// Takes each [`Word`].
    pub(super) words: T,
    /// The output of the program.
    pub(super) stdout: T,
    pub(super) stderr: T,
}

/// The arguments of the inner hStack, up to the program with its own.
pub(super) fn arguments(files: &Files<RawFd>, until: Until, door: Option<&str>) -> Vec<OsString> {
    let until = match until {
        Until::Exit => "exit",
        Until::OutputEnds => "output",
    };
    let Files {
        life,
        words,
        stdout,
        stderr,
    } = files;
    let files = [life, words, stdout, stderr].map(|file| file.to_string().into());
    let mut all = vec![COMMAND.into()];
    all.extend(files);
    all.extend([until, door.unwrap_or(NO_DOOR)].map(OsString::from));
    all
}

/// Does the work of process 1 and never returns, if this is one.
pub(super) fn run_if_inside() {
    let mut args = env::args_os().skip(1);
    if process::id() == 1 && args.next().is_some_and(|word| word == COMMAND) {
        let ended = run(args).unwrap_or_else(|error| {
            // `bwrap` passed its own stderr on, so the outer hStack shows this.
            let _ = writeln!(io::stderr(), "hstack: {error}");
            1
        });
        exit(ended);
    }
}

fn run(mut args: impl Iterator<Item = OsString>) -> io::Result<i32> {
    let mut next = || args.next().ok_or(io::ErrorKind::InvalidInput);
    let files = Files {
        life: next()?,
        words: next()?,
        stdout: next()?,
        stderr: next()?,
    };
    let (until, door, program) = (next()?, next()?, next()?);
    hide()?;
    super::close_on_start()?;
    let life = io::PipeReader::from(open_file(&files.life)?);
    let words = io::PipeWriter::from(open_file(&files.words)?);
    let (stdout, stderr) = (open_file(&files.stdout)?, open_file(&files.stderr)?);
    end_with_outer_hstack(life);

    let mut complaints = io::PipeWriter::from(stderr.try_clone()?);
    let mut command = Command::new(&program);
    command.args(args).stdout(stdout).stderr(stderr);
    // `bwrap` adds it.
    command.env_remove("PWD");
    if door != NO_DOOR {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = format!("http://{}", listener.local_addr()?);
        door::serve_inside(listener, Path::new(&door))?;
        for name in ["HTTPS_PROXY", "HTTP_PROXY"] {
            command.env(name, &address);
            command.env(name.to_lowercase(), &address);
        }
        for name in ["NO_PROXY", "no_proxy"] {
            command.env(name, "localhost,127.0.0.1");
        }
    }
    own_session(&mut command);

    // If nobody reads this any more, the outer hStack is gone and nothing may start.
    Word::Started.say(&words)?;
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let program = Path::new(&program).display();
            let _ = writeln!(complaints, "hstack: cannot start {program}: {error}");
            Word::Ended(NOT_STARTED).say(&words)?;
            return Ok(NOT_STARTED);
        }
    };
    // The output of the program must end when the last program that has it ends.
    drop((command, complaints));

    let mut code = 1;
    loop {
        let (pid, status) = match wait(WaitOptions::empty()) {
            Ok(Some(ended)) => ended,
            Ok(None) | Err(Errno::INTR) => continue,
            // Nothing is left that could write output.
            Err(Errno::CHILD) => return Ok(code),
            Err(error) => return Err(error.into()),
        };
        if pid.as_raw_nonzero().get().unsigned_abs() != child.id() {
            continue;
        }
        let signal = status.terminating_signal();
        let ended = signal.map_or_else(|| status.exit_status().unwrap_or(1), |signal| -signal);
        Word::Ended(ended).say(&words)?;
        code = signal.map_or(ended, |signal| 128 + signal);
        if until != "output" {
            return Ok(code);
        }
    }
}

/// Ends this process, and with it the cage, once nobody holds the other end of the pipe.
fn end_with_outer_hstack(mut life: io::PipeReader) {
    thread::spawn(move || {
        // Nobody ever writes to it.
        let _ = life.read(&mut [0]);
        exit(1);
    });
}

/// The program is a process of the same user. It must not look into this one, which has the door
/// and the pipes open.
#[expect(unsafe_code, reason = "no safe crate here has this call")]
fn hide() -> io::Result<()> {
    // SAFETY: the call takes numbers and changes only a mark of this process.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[expect(
    unsafe_code,
    reason = "the outer hStack names its open files by their numbers"
)]
fn open_file(number: &OsStr) -> io::Result<OwnedFd> {
    let number: RawFd = number
        .to_str()
        .and_then(|text| text.parse().ok())
        .filter(|number| *number > 2)
        .ok_or(io::ErrorKind::InvalidInput)?;
    // SAFETY: the outer hStack opened it for this process alone, each number is taken once, and
    // nothing in this process has opened a file yet that could have it.
    Ok(unsafe { OwnedFd::from_raw_fd(number) })
}

/// Gives the program a session of its own, as it has without a cage. A signal to its own group then
/// does not reach `bwrap`.
#[expect(unsafe_code, reason = "std has no stable call that starts a session")]
fn own_session(command: &mut Command) {
    // SAFETY: between the fork and the start of the program it makes one system call, which a
    // forked process may do. It takes no lock and no memory.
    unsafe { command.pre_exec(|| Ok(setsid().map(drop)?)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_word_is_read_as_it_was_said() {
        for word in [Word::Started, Word::Ended(0), Word::Ended(-15)] {
            let mut line = Vec::new();
            word.say(&mut line).unwrap();
            let line = String::from_utf8(line).unwrap();
            assert_eq!(Word::read(line.strip_suffix('\n').unwrap()), Some(word));
        }
        for line in ["", "ended", "ended x", "started 1", "said 1"] {
            assert_eq!(Word::read(line), None, "{line}");
        }
    }
}
