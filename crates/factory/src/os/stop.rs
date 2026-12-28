//! Ending hStack in the middle of its work without leaving anything behind.
//!
//! In 0.3.1 a signal raises an exception, and every `with` block cleans up on its way out. Here a
//! signal is only noted. [`super::process`] looks for it while it waits, stops the program it waits
//! for and returns [`Stopped`]. That error travels up through each `?`, and each value that is
//! dropped on the way releases its lock or deletes its folder.
//!
//! So whoever turns an error into a state of a run must first ask [`Stopped::cause_of`] and let the
//! error through if hStack must end.

use std::thread;
use std::time::{Duration, Instant};

use crate::os::Current;
use crate::os::system::System;

/// How often a wait looks for a signal.
pub(super) const CHECK_EVERY: Duration = Duration::from_millis(20);

/// How someone asked hStack to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopSignal {
    /// Ctrl-C.
    Interrupt,
    /// A polite request to end, such as the one that `kill` sends.
    Terminate,
    /// The terminal is gone.
    Hangup,
}

impl StopSignal {
    /// The exit code that a shell expects of a program that such a signal ended.
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Hangup => 129,
            Self::Interrupt => 130,
            Self::Terminate => 143,
        }
    }
}

/// hStack must end. This is no failure of a run, so no run changes its state because of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("stopped by a signal")]
pub struct Stopped(pub StopSignal);

impl Stopped {
    /// The stop that lies in an error, however deep.
    ///
    /// It follows `source`. So an error that holds another one shows it with `#[error("{0}")]` and
    /// not with `transparent`, which would hide it from here.
    pub fn cause_of(error: &(dyn std::error::Error + 'static)) -> Option<Self> {
        let mut at = Some(error);
        while let Some(error) = at {
            if let Some(stopped) = error.downcast_ref() {
                return Some(*stopped);
            }
            at = error.source();
        }
        None
    }
}

/// Notes the signals of [`StopSignal`] from now on, instead of ending at once.
///
/// Only the first one counts. A closed terminal can send two, and the second must not cut off the
/// clean-up. A signal that hStack was told to ignore at its start, as `nohup` does, stays ignored.
///
/// Only for a command that has something to clean up. While it waits for its input, or for someone
/// to read its output, nobody looks for the signal. The others call [`end_at_once`].
///
/// # Errors
///
/// If the system takes no handler.
pub fn listen() -> std::io::Result<()> {
    Current::listen_for_stop()
}

/// Lets a signal of [`StopSignal`] end hStack at once from now on, also while it reads or writes.
///
/// Ctrl-C ends it with the exit code `ctrl_c`, which is 0 for a command that runs until then. One
/// that was ignored at the start stays ignored, as with [`listen`].
///
/// # Errors
///
/// If the system takes no handler.
pub fn end_at_once(ctrl_c: u8) -> std::io::Result<()> {
    Current::end_at_once(ctrl_c)
}

/// The first signal since [`listen`], if there was one.
pub fn signal() -> Option<StopSignal> {
    Current::stop_signal()
}

/// Waits, and ends early if a signal comes.
///
/// # Errors
///
/// [`Stopped`] if a signal came, also before the call.
pub fn sleep(time: Duration) -> Result<(), Stopped> {
    let started = Instant::now();
    loop {
        if let Some(signal) = signal() {
            return Err(Stopped(signal));
        }
        let left = time.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Ok(());
        }
        thread::sleep(left.min(CHECK_EVERY));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_is_found_below_other_errors() {
        let stopped = Stopped(StopSignal::Hangup);
        let process = crate::os::process::ProcessError::from(stopped);
        assert_eq!(Stopped::cause_of(&process), Some(stopped));
        assert_eq!(Stopped::cause_of(&stopped), Some(stopped));
        assert_eq!(Stopped::cause_of(&std::io::Error::other("no")), None);
    }

    #[test]
    fn a_wait_without_a_signal_takes_its_time() {
        let started = Instant::now();
        let time = Duration::from_millis(50);
        assert_eq!(sleep(time), Ok(()));
        assert!(started.elapsed() >= time);
        assert_eq!(signal(), None);
    }

    #[test]
    fn a_stopped_hstack_ends_with_the_code_that_a_shell_expects() {
        let signals = [
            StopSignal::Hangup,
            StopSignal::Interrupt,
            StopSignal::Terminate,
        ];
        assert_eq!(signals.map(StopSignal::exit_code), [129, 130, 143]);
    }
}
