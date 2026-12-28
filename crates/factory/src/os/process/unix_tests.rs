use std::cell::{Cell, RefCell};
use std::os::unix::process::ExitStatusExt;
use std::process::Command as StdCommand;

use serde_json::json;
use tempfile::{TempDir, tempdir};

use super::*;
use crate::os::testing::{
    EndsGroup, Signal, another_hstack as start_another_hstack, group_runs, make_link, number_in,
    python, send, soon, write_program,
};
use crate::types::Ended::{Exited, TimedOut};

const LONG: Duration = Duration::from_secs(60);
/// A time limit that a script reaches only after it has said and started everything, also on a busy
/// computer.
const SHORT: Duration = Duration::from_secs(4);

fn env() -> Env {
    Env::from([("PATH".to_owned(), "/usr/bin:/bin".into())])
}

/// A shell that runs `script` with `args` as `$1` and so on.
fn shell<'a>(env: &'a Env, script: &str, args: &[&Path]) -> Command<'a> {
    let command = Command::new("sh", env, LONG).args(["-c", script, "sh"]);
    command.args(args.iter().map(|arg| arg.as_os_str()))
}

fn dies(pid: u32) -> bool {
    soon(|| !is_running(pid))
}

/// A folder with its real path, and names for files in it.
struct Folder(TempDir);

impl Folder {
    fn new() -> Self {
        Self(tempdir().unwrap())
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }
}

const PULSE: Pulse = Pulse {
    heartbeat: Duration::from_millis(50),
    stop: || None,
};

fn run_with(
    command: &Command<'_>,
    watch: Option<&mut dyn Watch>,
    pulse: &Pulse,
) -> Result<Exit, ProcessError> {
    supervise(|| Current::start(command), command, watch, pulse)
}

/// A program that runs, but whose end the system does not tell.
struct NoEnd;

impl Child for NoEnd {
    fn pid(&self) -> u32 {
        0
    }

    fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        None
    }

    fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
        None
    }

    fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>> {
        None
    }

    fn wait(&mut self, _: Duration) -> io::Result<Option<i32>> {
        Err(io::ErrorKind::Other.into())
    }

    fn stop_all(&mut self) {}
}

#[test]
fn a_program_whose_end_is_unknown_is_not_one_that_never_started() {
    let env = env();
    let command = shell(&env, "", &[]);
    let lost = supervise(|| Ok(Box::new(NoEnd)), &command, None, &PULSE);
    assert!(matches!(lost, Err(ProcessError::Lost(_))));
}

#[test]
fn a_program_gives_its_code_and_both_outputs() {
    let env = env();
    for until in [Until::Exit, Until::OutputEnds] {
        let script = "printf out; printf err >&2; exit 3";
        let done = run(&shell(&env, script, &[]).until(until)).unwrap();
        assert_eq!(done.end, Exited(3));
        assert_eq!(
            (&done.stdout[..], &done.stderr[..]),
            (&b"out"[..], &b"err"[..])
        );
        assert!(done.duration < LONG);
        let killed = run(&shell(&env, "kill -TERM $$", &[]).until(until)).unwrap();
        assert_eq!(killed.end, Exited(-15));
        let odd = run(&shell(&env, "printf '\\377ok'", &[]).until(until)).unwrap();
        assert_eq!(odd.stdout, b"\xffok");
    }
}

#[test]
fn a_program_gets_only_the_given_variables() {
    let mut env = env();
    env.insert("CI".to_owned(), "1".into());
    let done = run(&Command::new("env", &env, LONG)).unwrap();
    let text = String::from_utf8(done.stdout).unwrap();
    // macOS adds the last one itself.
    let given: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with("__CF_USER_TEXT_ENCODING="))
        .collect();
    assert_eq!(given, ["CI=1", "PATH=/usr/bin:/bin"]);
}

#[test]
fn a_program_starts_in_its_folder_with_its_input() {
    let (env, folder) = (env(), Folder::new());
    let input = vec![b'x'; 1 << 20];
    let real = crate::os::fs::resolve(folder.0.path());
    let command = shell(&env, "pwd -P >&2; cat", &[]).cwd(&real).stdin(&input);
    let done = run(&command).unwrap();
    assert_eq!(done.stdout, input);
    assert_eq!(done.stderr, format!("{}\n", real.display()).as_bytes());

    let ignores_it = run(&shell(&env, "exit 0", &[]).stdin(&input)).unwrap();
    assert_eq!(ignores_it.end, Exited(0));
    let no_input = run(&Command::new("cat", &env, LONG)).unwrap();
    assert_eq!((no_input.end, no_input.stdout.len()), (Exited(0), 0));
}

#[test]
fn a_program_leads_its_own_session_and_has_no_terminal() {
    let env = env();
    let script = "(: < /dev/tty) 2> /dev/null && echo terminal; echo $$; ps -o pgid= -p $$";
    let done = run(&shell(&env, script, &[])).unwrap();
    let text = String::from_utf8(done.stdout).unwrap();
    let words: Vec<&str> = text.split_whitespace().collect();
    assert_eq!(words.len(), 2, "{text}");
    assert_eq!(words[0], words[1]);
}

#[test]
fn a_start_that_fails_names_what_is_missing() {
    let (mut env, folder) = (env(), Folder::new());
    let gone = folder.at("gone");
    let start = |command: &Command<'_>| match run(command) {
        Err(ProcessError::Start(error)) => (error.path.clone(), error.to_string()),
        other => panic!("{other:?}"),
    };
    let missing = "[Errno 2] No such file or directory: 'no-such-tool'".to_owned();
    let command = Command::new("no-such-tool", &env, LONG);
    assert_eq!(start(&command), ("no-such-tool".into(), missing));
    assert_eq!(start(&Command::new(&gone, &env, LONG)).0, gone);
    assert_eq!(start(&Command::new("sh", &env, LONG).cwd(&gone)).0, gone);
    let bad = PathBuf::from("a\0b");
    assert!(run(&Command::new("sh", &env, LONG).cwd(&bad)).is_err());
    env.clear();
    assert_eq!(start(&Command::new("sh", &env, LONG)).0, Path::new("sh"));
}

/// Leaves a child of the group in the background, whose number is in `$1`.
const WITH_CHILD: &str = "sleep 60 & echo $! > \"$1\"";
/// The same with a child that holds no output open.
const WITH_SILENT_CHILD: &str = "sleep 60 > /dev/null 2>&1 & echo $! > \"$1\"";
/// The same with a child that leaves the group for a session of its own.
const WITH_ESCAPED_CHILD: &str = "perl -e 'use POSIX; POSIX::setsid(); open(F, \">\", $ARGV[0]); \
    print F $$; close F; exec \"sleep\", \"60\"' \"$1\" & \
    while ! [ -s \"$1\" ]; do sleep 0.01; done";

#[test]
fn nothing_of_a_program_outlives_a_normal_end() {
    let (env, folder) = (env(), Folder::new());
    for (number, (script, until)) in [
        (WITH_CHILD, Until::Exit),
        (WITH_SILENT_CHILD, Until::Exit),
        (WITH_SILENT_CHILD, Until::OutputEnds),
    ]
    .into_iter()
    .enumerate()
    {
        let child = folder.at(&number.to_string());
        let script = format!("echo said; {script}");
        let done = run(&shell(&env, &script, &[&child]).until(until)).unwrap();
        assert_eq!((done.end, &done.stdout[..]), (Exited(0), &b"said\n"[..]));
        assert!(done.duration < Duration::from_secs(20), "{until:?}");
        assert!(dies(number_in(&child)));
    }
}

#[test]
fn nothing_of_a_program_outlives_its_time_limit() {
    let (env, folder) = (env(), Folder::new());
    for until in [Until::Exit, Until::OutputEnds] {
        let (child, record) = (folder.at("child"), folder.at("record"));
        let script = format!("echo said; {WITH_CHILD}; wait");
        let mut command = shell(&env, &script, &[&child]).until(until);
        command.timeout = SHORT;
        let command = command.record(ChildRecord {
            path: &record,
            name: "sh",
        });
        let done = run(&command).unwrap();
        assert_eq!((done.end, &done.stdout[..]), (TimedOut, &b"said\n"[..]));
        assert!(done.duration >= SHORT);
        assert!(done.duration < Duration::from_secs(20));
        assert!(dies(number_in(&child)));
        assert!(!record.exists());
        fs::remove_file(child).unwrap();
    }
}

#[test]
fn open_output_of_a_background_child_counts_only_with_output_ends() {
    let (env, folder) = (env(), Folder::new());
    let child = folder.at("child");
    let mut command = shell(&env, WITH_CHILD, &[&child]).until(Until::OutputEnds);
    command.timeout = SHORT;
    assert_eq!(run(&command).unwrap().end, TimedOut);
    assert!(dies(number_in(&child)));
    assert_eq!(run(&command.until(Until::Exit)).unwrap().end, Exited(0));
}

/// What 0.3.1 does too: a kill reaches the group, and this child is no part of it any more.
#[test]
fn a_child_in_a_session_of_its_own_goes_on() {
    let (env, folder) = (env(), Folder::new());
    let child = folder.at("child");
    let script = format!("echo said; {WITH_ESCAPED_CHILD}");
    let done = run(&shell(&env, &script, &[&child])).unwrap();
    let escaped = number_in(&child);
    let ends = EndsGroup(escaped);
    assert!(is_running(escaped));
    assert_eq!((done.end, &done.stdout[..]), (Exited(0), &b"said\n"[..]));
    assert!(done.duration >= DRAIN);
    drop(ends);
    assert!(dies(escaped));

    fs::remove_file(&child).unwrap();
    let mut command = shell(&env, &script, &[&child]).until(Until::OutputEnds);
    command.timeout = SHORT;
    let done = run(&command).unwrap();
    let escaped = number_in(&child);
    let _ends = EndsGroup(escaped);
    assert!(is_running(escaped));
    assert_eq!((done.end, done.stdout.len()), (TimedOut, 0));
    assert!(done.duration >= DRAIN_AFTER_TIMEOUT);
}

#[test]
fn a_group_that_starts_a_process_during_the_kill_ends_as_a_whole() {
    let (env, folder) = (env(), Folder::new());
    let mut groups = Vec::new();
    for turn in 0..60 {
        let ready = folder.at(&turn.to_string());
        let command = shell(&env, ": > \"$1\"; sleep 60; :", &[&ready]);
        let mut child = Current::start(&command).unwrap();
        groups.push(EndsGroup(child.pid()));
        while !ready.exists() {
            thread::yield_now();
        }
        thread::sleep(Duration::from_micros(turn % 20 * 100));
        child.stop_all();
    }
    let left = groups.iter().filter(|group| group_runs(group.0));
    assert_eq!(left.count(), 0);
}

#[test]
fn a_dropped_child_is_stopped() {
    let (env, folder) = (env(), Folder::new());
    let number = folder.at("child");
    let command = shell(&env, &format!("{WITH_CHILD}; wait"), &[&number]);
    let child = Current::start(&command).unwrap();
    let (leader, grandchild) = (child.pid(), number_in(&number));
    assert!(is_running(leader) && is_running(grandchild));
    drop(child);
    assert!(dies(leader) && dies(grandchild));
}

#[test]
fn a_running_program_is_on_record() {
    let (env, folder) = (env(), Folder::new());
    let record = folder.at("runs/run-1/command.child");
    let script = "while ! [ -e \"$1\" ]; do sleep 0.01; done; echo $$; cat \"$1\"";
    let before = seconds(SystemTime::now());
    let command = shell(&env, script, &[&record]).record(ChildRecord {
        path: &record,
        name: "claude",
    });
    let done = run(&command).unwrap();
    let text = String::from_utf8(done.stdout).unwrap();
    let (pid, found) = text.split_once('\n').unwrap();
    let found: Value = serde_json::from_str(found).unwrap();
    assert_eq!(found.as_object().unwrap().len(), 3);
    assert_eq!(found["pid"].to_string(), pid);
    assert_eq!(found["cli"], "claude");
    let started = found["started"].as_f64().unwrap();
    assert!((before..=seconds(SystemTime::now())).contains(&started));
    assert!(!record.exists());
}

#[test]
fn a_program_stops_if_its_record_cannot_be_written() {
    let (env, folder) = (env(), Folder::new());
    let (child, file) = (folder.at("child"), folder.at("file"));
    fs::write(&file, "x").unwrap();
    let record = file.join("record");
    let script = format!("{WITH_CHILD}; wait");
    let command = shell(&env, &script, &[&child]).record(ChildRecord {
        path: &record,
        name: "sh",
    });
    assert!(matches!(run(&command), Err(ProcessError::Start(_))));
    if child.exists() {
        assert!(dies(number_in(&child)));
    }
}

#[test]
fn a_program_outlives_many_beats_and_its_lost_record_but_not_its_time_limit() {
    let (env, folder) = (env(), Folder::new());
    let record = folder.at("command.child");
    let script = "while ! rm \"$1\"; do sleep 0.01; done 2> /dev/null; sleep 0.5; echo done";
    for until in [Until::Exit, Until::OutputEnds] {
        let on_record = ChildRecord {
            path: &record,
            name: "sh",
        };
        let command = shell(&env, script, &[&record]).until(until);
        let done = run_with(&command.record(on_record), None, &PULSE).unwrap();
        assert_eq!((done.end, &done.stdout[..]), (Exited(0), &b"done\n"[..]));
        let mut late = shell(&env, "sleep 60", &[]).until(until).record(on_record);
        late.timeout = Duration::from_millis(500);
        let late = run_with(&late, None, &PULSE).unwrap();
        assert_eq!(late.end, TimedOut);
        assert!(late.duration < Duration::from_secs(15));
    }
}

#[derive(Default)]
struct Beats {
    pids: Vec<u32>,
    output: Vec<u8>,
    record: PathBuf,
    record_times: Vec<SystemTime>,
}

impl Watch for Beats {
    fn beat(&mut self, pid: u32, output: &[u8]) {
        self.pids.push(pid);
        self.output.extend(output);
        let known = fs::metadata(&self.record).and_then(|known| known.modified());
        self.record_times.extend(known);
    }
}

#[test]
fn each_beat_brings_the_new_output_and_a_sign_of_life() {
    let (env, folder) = (env(), Folder::new());
    let mut beats = Beats {
        record: folder.at("record"),
        ..Beats::default()
    };
    let record = beats.record.clone();
    let script = "echo $$; sleep 0.3; echo second; sleep 0.3; echo err >&2";
    let command = shell(&env, script, &[]).record(ChildRecord {
        path: &record,
        name: "sh",
    });
    let done = run_with(&command, Some(&mut beats), &PULSE).unwrap();
    assert!(beats.pids.len() > 5, "{:?}", beats.pids);
    assert_eq!(beats.output, done.stdout);
    let expected = format!("{}\nsecond\n", beats.pids[0]);
    assert_eq!(done.stdout, expected.as_bytes());
    assert!(beats.pids.iter().all(|pid| *pid == beats.pids[0]));
    assert!(beats.record_times.is_sorted_by(|one, next| one < next));
}

#[test]
fn the_first_beat_comes_at_the_start() {
    let env = env();
    let mut beats = Beats::default();
    let command = shell(&env, "sleep 0.2", &[]);
    supervise(
        || Current::start(&command),
        &command,
        Some(&mut beats),
        &WITH_STOP,
    )
    .unwrap();
    assert_eq!((beats.pids.len(), beats.output.len()), (1, 0));
}

thread_local! {
    /// The signal comes once this file has a whole line.
    static STOPS_WITH: RefCell<PathBuf> = RefCell::default();
}

const STOPS: Pulse = Pulse {
    heartbeat: HEARTBEAT,
    stop: || {
        let is_time =
            STOPS_WITH.with_borrow(|file| fs::read(file).is_ok_and(|text| text.ends_with(b"\n")));
        is_time.then_some(StopSignal::Hangup)
    },
};

#[test]
fn a_stop_ends_the_program_and_its_children() {
    let (env, folder) = (env(), Folder::new());
    for until in [Until::Exit, Until::OutputEnds] {
        let (child, record) = (folder.at("child"), folder.at("record"));
        let script = format!("{WITH_CHILD}; wait");
        let command = shell(&env, &script, &[&child]).until(until);
        let command = command.record(ChildRecord {
            path: &record,
            name: "sh",
        });
        STOPS_WITH.set(child.clone());
        let stopped = run_with(&command, None, &STOPS).unwrap_err();
        assert_eq!(
            Stopped::cause_of(&stopped),
            Some(Stopped(StopSignal::Hangup))
        );
        assert!(dies(number_in(&child)));
        assert!(!record.exists());

        // Nothing starts after a stop.
        fs::write(&child, "\n").unwrap();
        assert!(run_with(&command, None, &STOPS).is_err());
        thread::sleep(Duration::from_millis(100));
        assert_eq!(fs::read(&child).unwrap(), b"\n");
        fs::remove_file(&child).unwrap();
    }
}

/// Stands in for an hStack that runs a program, for the tests below.
#[test]
#[ignore = "other tests start it as a process of its own"]
fn another_hstack() {
    let Some(folder) = std::env::var_os("HSTACK_TEST_FOLDER") else {
        return;
    };
    let (env, folder) = (env(), PathBuf::from(folder));
    stop::listen().unwrap();
    let script = fs::read_to_string(folder.join("script")).unwrap();
    let (child, record) = (folder.join("child"), folder.join("record"));
    let command = shell(&env, &script, &[&child]).record(ChildRecord {
        path: &record,
        name: "sh",
    });
    let pulse = Pulse {
        stop: stop::signal,
        ..PULSE
    };
    let code = match run_with(&command, None, &pulse) {
        Err(error) => Stopped::cause_of(&error).map_or(99, |stopped| stopped.0.exit_code()),
        Ok(_) => 98,
    };
    if folder.join("slow").exists() {
        assert!(stop::sleep(LONG).is_err(), "a wait ends at once too");
        fs::write(folder.join("cleaning"), "").unwrap();
        thread::sleep(Duration::from_millis(500));
        let first = stop::signal().map(StopSignal::exit_code);
        assert_eq!(first, Some(code), "only the first signal counts");
    }
    std::process::exit(code.into());
}

fn hstack_that_runs(folder: &Folder, script: &str) -> StdCommand {
    fs::write(folder.at("script"), script).unwrap();
    let mut command = start_another_hstack(module_path!(), "another_hstack");
    command.env("HSTACK_TEST_FOLDER", folder.0.path());
    command
}

#[test]
fn a_real_signal_ends_hstack_with_all_that_it_started() {
    for (signal, code) in [(Signal::HUP, 129), (Signal::INT, 130), (Signal::TERM, 143)] {
        let folder = Folder::new();
        fs::write(folder.at("slow"), "").unwrap();
        let mut hstack = hstack_that_runs(&folder, &format!("{WITH_CHILD}; wait"))
            .spawn()
            .unwrap();
        let child = number_in(&folder.at("child"));
        send(signal, &hstack);
        // A closed terminal sends two, and the second must not cut off the clean-up.
        assert!(soon(|| folder.at("cleaning").exists()));
        send(Signal::HUP, &hstack);
        send(Signal::TERM, &hstack);
        assert_eq!(hstack.wait().unwrap().code(), Some(code));
        assert!(dies(child));
        assert!(!folder.at("record").exists());
    }
}

#[test]
fn hstack_under_nohup_survives_a_closed_terminal() {
    let folder = Folder::new();
    let plain = hstack_that_runs(&folder, &format!("{WITH_CHILD}; wait"));
    let mut command = StdCommand::new("nohup");
    command.arg(plain.get_program()).args(plain.get_args());
    command
        .env("HSTACK_TEST_FOLDER", folder.0.path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null());
    let mut hstack = command.spawn().unwrap();
    let child = number_in(&folder.at("child"));
    send(Signal::HUP, &hstack);
    thread::sleep(Duration::from_millis(500));
    assert!(hstack.try_wait().unwrap().is_none());
    assert!(is_running(child));
    send(Signal::TERM, &hstack);
    assert_eq!(hstack.wait().unwrap().code(), Some(143));
    assert!(dies(child));
}

/// What a killed hStack left: a group that still runs, and the record of it.
struct Killed {
    folder: Folder,
    group: EndsGroup,
}

impl Killed {
    fn after(mut hstack: std::process::Child, folder: Folder) -> Self {
        for name in ["child", "record"] {
            assert!(soon(|| folder.at(name).exists()), "there is no {name}");
        }
        hstack.kill().unwrap();
        let ended = hstack.wait().unwrap();
        assert_eq!(ended.signal(), Some(9));
        let record: Value =
            serde_json::from_slice(&fs::read(folder.at("record")).unwrap()).unwrap();
        let group = EndsGroup(record["pid"].as_u64().unwrap().try_into().unwrap());
        assert!(group_runs(group.0));
        Self { folder, group }
    }

    fn assert_gone(&self) {
        assert!(soon(|| !group_runs(self.group.0)));
        assert!(dies(number_in(&self.folder.at("child"))));
        assert!(!self.folder.at("record").exists());
    }
}

#[test]
fn the_next_hstack_stops_what_a_killed_one_left() {
    for name in [NameCheck::MustMatch, NameCheck::Ignore] {
        let folder = Folder::new();
        let hstack = hstack_that_runs(&folder, &format!("{WITH_CHILD}; wait"));
        let killed = Killed::after({ hstack }.spawn().unwrap(), folder);
        let record = killed.folder.at("record");
        assert!(matches!(stop_leftover(&record, name), Leftover::Stopped));
        killed.assert_gone();
        assert!(matches!(stop_leftover(&record, name), Leftover::NoRecord));
    }
}

/// The last process starts later than the slack allows, so only the sign of life tells whose it is.
const LATE_CHILD: &str =
    "sleep 3; sleep 60 & echo $! > \"$1.part\"; mv \"$1.part\" \"$1\"; sleep 0.3";

#[test]
fn a_child_that_started_long_after_its_ended_leader_is_still_stopped() {
    let folder = Folder::new();
    let hstack = hstack_that_runs(&folder, LATE_CHILD).spawn().unwrap();
    let killed = Killed::after(hstack, folder);
    assert!(dies(killed.group.0), "the leader ends by itself");
    let record = killed.folder.at("record");
    let left = stop_recorded(
        &record,
        NameCheck::MustMatch,
        PULSE.heartbeat,
        Current::stop_group,
    );
    assert!(matches!(left, Leftover::Stopped));
    killed.assert_gone();
}

/// `ps` shows a program that is just ending under another name, and then nobody knows it.
fn wait_for_its_end(leader: u32, script: &str) {
    if script == LATE_CHILD {
        assert!(dies(leader));
    }
}

const PYTHON_HSTACK: &str = "import sys
from pathlib import Path
from factory import drivers
drivers.HEARTBEAT_S = 0.05
folder = Path(sys.argv[1])
script = (folder / 'script').read_text()
drivers._run_process(['/bin/sh', '-c', script, 'sh', str(folder / 'child')], cwd=folder,
    env={'PATH': '/usr/bin:/bin'}, timeout_s=60, record=(folder / 'record', 'sh'),
    on_beat=lambda beat: None)";

#[test]
fn hstack_stops_what_a_killed_0_3_1_left() {
    for script in [&format!("{WITH_CHILD}; wait"), LATE_CHILD] {
        let folder = Folder::new();
        fs::write(folder.at("script"), script).unwrap();
        let hstack = python(PYTHON_HSTACK).arg(folder.0.path()).spawn().unwrap();
        let killed = Killed::after(hstack, folder);
        wait_for_its_end(killed.group.0, script);
        let left = stop_leftover(&killed.folder.at("record"), NameCheck::MustMatch);
        assert!(matches!(left, Leftover::Stopped));
        killed.assert_gone();
    }
}

#[test]
fn python_0_3_1_stops_what_a_killed_hstack_left() {
    for script in [&format!("{WITH_CHILD}; wait"), LATE_CHILD] {
        let folder = Folder::new();
        let hstack = hstack_that_runs(&folder, script).spawn().unwrap();
        let killed = Killed::after(hstack, folder);
        wait_for_its_end(killed.group.0, script);
        let reap = "import sys; from pathlib import Path; \
            from factory.drivers import reap_orphan_child; \
            print(reap_orphan_child(Path(sys.argv[1])))";
        let done = python(reap)
            .arg(killed.folder.at("record"))
            .output()
            .unwrap();
        let said = String::from_utf8(done.stdout).unwrap();
        assert!(said.starts_with("stopped its leftover sh (pid "), "{said}");
        killed.assert_gone();
    }
}

/// A `sleep` in a group of its own, and a record that names it.
fn sleeper(folder: &Folder, change: impl Fn(&mut Value)) -> (Box<dyn Child>, PathBuf) {
    let env = env();
    let child = Current::start(&Command::new("sleep", &env, LONG).args(["60"])).unwrap();
    let mut record =
        json!({"pid": child.pid(), "cli": "sleep", "started": seconds(SystemTime::now())});
    change(&mut record);
    let path = folder.at("claude.child");
    fs::write(&path, record.to_string()).unwrap();
    (child, path)
}

#[test]
fn a_leftover_must_fit_its_record() {
    let folder = Folder::new();
    let now = seconds(SystemTime::now());
    let old = |record: &mut Value| record["started"] = json!(now - 600.0);
    let other_name = |record: &mut Value| record["cli"] = json!("claude");
    let as_is = |_: &mut Value| ();
    type Change<'a> = &'a dyn Fn(&mut Value);
    let cases: [(Change<'_>, NameCheck, bool); 6] = [
        (&as_is, NameCheck::MustMatch, true),
        (&as_is, NameCheck::Ignore, true),
        (&other_name, NameCheck::Ignore, true),
        (&other_name, NameCheck::MustMatch, false),
        (&old, NameCheck::MustMatch, false),
        (&old, NameCheck::Ignore, false),
    ];
    for (number, (change, name, is_stopped)) in cases.into_iter().enumerate() {
        let (mut child, record) = sleeper(&folder, change);
        let left = stop_leftover(&record, name);
        assert_eq!(matches!(left, Leftover::Stopped), is_stopped, "{number}");
        assert_eq!(matches!(left, Leftover::Ended), !is_stopped, "{number}");
        let limit = Duration::from_millis(if is_stopped { 5000 } else { 100 });
        let expected = is_stopped.then_some(-9);
        assert_eq!(child.wait(limit).unwrap(), expected, "{number}");
        assert!(!record.exists());
    }
}

/// So it is in a container whose first process takes no exit codes.
#[test]
fn what_a_dead_leader_left_is_stopped_while_the_leader_is_still_listed() {
    let (folder, env) = (Folder::new(), env());
    let script = "sleep 60 & echo $! > \"$1.part\"; mv \"$1.part\" \"$1\"";
    let mut leader = Current::start(&shell(&env, script, &[&folder.at("child")])).unwrap();
    let group = EndsGroup(leader.pid());
    assert!(soon(|| folder.at("child").exists()));
    let is_dead = || {
        let state = StdCommand::new("ps")
            .args(["-o", "stat=", "-p", &leader.pid().to_string()])
            .output();
        state.unwrap().stdout.starts_with(b"Z")
    };
    assert!(soon(is_dead));
    let record = folder.at("sh.child");
    let started = seconds(SystemTime::now());
    let known = json!({"pid": leader.pid(), "cli": "sh", "started": started});
    fs::write(&record, known.to_string()).unwrap();

    assert!(matches!(
        stop_leftover(&record, NameCheck::MustMatch),
        Leftover::Stopped
    ));
    assert!(dies(number_in(&folder.at("child"))));
    assert_eq!(leader.wait(Duration::from_secs(5)).unwrap(), Some(0));
    drop(group);
}

#[test]
fn a_leftover_that_did_not_stop_can_be_stopped_later() {
    let folder = Folder::new();
    let (mut child, record) = sleeper(&folder, |_| ());
    let fails = |_| Err(io::ErrorKind::TimedOut.into());
    let left = stop_recorded(&record, NameCheck::MustMatch, HEARTBEAT, fails);
    assert!(matches!(left, Leftover::StillRuns(_)));
    let left = stop_leftover(&record, NameCheck::MustMatch);
    assert!(matches!(left, Leftover::Stopped));
    assert_eq!(child.wait(Duration::from_secs(5)).unwrap(), Some(-9));
    assert!(!record.exists());
}

#[test]
fn a_record_that_no_hstack_wrote_stops_nothing() {
    let folder = Folder::new();
    for (key, value) in [
        ("pid", json!(0)),
        ("pid", json!(-1)),
        ("pid", json!(true)),
        ("pid", json!(1.5)),
        ("pid", json!("1")),
        ("cli", json!("")),
        ("cli", json!(3)),
        ("started", json!(true)),
        ("started", json!("now")),
        ("started", json!(null)),
    ] {
        let (mut child, record) = sleeper(&folder, |record| record[key] = value.clone());
        let left = stop_leftover(&record, NameCheck::Ignore);
        assert!(matches!(left, Leftover::NoRecord), "{key} {value}");
        assert!(record.exists());
        assert_eq!(child.wait(Duration::ZERO).unwrap(), None);
    }
    let record = folder.at("claude.child");
    for text in [
        "{broken",
        "[1, 2]",
        "",
        "{\"pid\": 1, \"cli\": \"a\", \"started\": NaN}",
    ] {
        fs::write(&record, text).unwrap();
        let left = stop_leftover(&record, NameCheck::Ignore);
        assert!(matches!(left, Leftover::NoRecord), "{text}");
        assert!(record.exists());
    }
    let missing = stop_leftover(&folder.at("missing"), NameCheck::Ignore);
    assert!(matches!(missing, Leftover::NoRecord));
}

/// Keeps what this thread logs.
struct Log;

thread_local! {
    static LOGGED: Cell<Vec<String>> = const { Cell::new(Vec::new()) };
}

impl log::Log for Log {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let mut all = LOGGED.take();
        all.push(record.args().to_string());
        LOGGED.set(all);
    }

    fn flush(&self) {}
}

#[test]
fn another_group_with_the_same_number_stays() {
    let _ = log::set_logger(&Log);
    log::set_max_level(log::LevelFilter::Warn);
    let (env, folder) = (env(), Folder::new());
    let number = folder.at("child");
    // The leader ends at once, and its group goes on.
    let mut leader = Current::start(&shell(&env, WITH_SILENT_CHILD, &[&number])).unwrap();
    assert_eq!(leader.wait(LONG).unwrap(), Some(0));
    let (group, child) = (leader.pid(), number_in(&number));
    let record = folder.at("claude.child");
    for (hours, is_warned) in [(-1.0, true), (1.0, false)] {
        let then = seconds(SystemTime::now()) + hours * 3600.0;
        fs::write(
            &record,
            json!({"pid": group, "cli": "sh", "started": then}).to_string(),
        )
        .unwrap();
        let then = UNIX_EPOCH + Duration::from_secs_f64(then);
        File::open(&record).unwrap().set_modified(then).unwrap();
        LOGGED.take();
        let left = stop_leftover(&record, NameCheck::MustMatch);
        assert!(matches!(left, Leftover::Ended));
        assert!(is_running(child));
        assert!(!record.exists());
        // A group that is younger than the kill can still be the run's, so the owner has to look.
        let warning = LOGGED.take().concat();
        assert_eq!(warning.contains(&format!("kill -- -{group}")), is_warned);
    }
    drop(leader);
    assert!(dies(child));
}

#[test]
fn a_running_process_is_told_from_an_ended_one() {
    let env = env();
    assert!(is_running(std::process::id()));
    assert!(is_running(1), "it belongs to someone else");
    let mut child = Current::start(&Command::new("true", &env, LONG)).unwrap();
    child.wait(LONG).unwrap();
    assert!(!is_running(child.pid()));
    assert!(!is_running(u32::MAX));
}

#[test]
fn a_program_is_found_as_a_shell_finds_it() {
    let folder = Folder::new();
    let [first, second] = ["first", "second"].map(|name| folder.at(name));
    for place in [&first, &second] {
        fs::create_dir(place).unwrap();
    }
    fs::write(first.join("tool"), "not a program").unwrap();
    fs::create_dir(first.join("claude")).unwrap();
    for name in ["tool", "claude", "gh"] {
        write_program(&second.join(name), "#!/bin/sh\n");
    }
    write_program(&folder.at("real"), "#!/bin/sh\n");
    make_link(&folder.at("real"), &first.join("gh"));
    make_link(Path::new("gone"), &first.join("dangling"));
    let mut env = Env::new();
    assert_eq!(find_program("tool", &env), None);
    let path = search_path(&[&first, &second], SystemTools::Base).unwrap();
    env.insert("PATH".to_owned(), path);
    for (name, expected) in [
        ("tool", Some(second.join("tool"))),
        ("claude", Some(second.join("claude"))),
        ("gh", Some(first.join("gh"))),
        ("dangling", None),
        ("no-such-tool", None),
    ] {
        assert_eq!(find_program(name, &env), expected, "{name}");
    }
    let full = second.join("tool");
    assert_eq!(find_program(full.to_str().unwrap(), &env), Some(full));
    let plain = first.join("tool");
    assert_eq!(find_program(plain.to_str().unwrap(), &env), None);
}

#[test]
fn a_path_names_each_folder_once_and_refuses_its_separator() {
    let path = |first: &[&str], tools| {
        let first: Vec<&Path> = first.iter().map(Path::new).collect();
        search_path(&first, tools)
    };
    assert_eq!(
        path(&["/opt/homebrew/bin"], SystemTools::Base).unwrap(),
        "/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin"
    );
    assert_eq!(
        path(
            &["/t", "/opt/homebrew/bin", "/t"],
            SystemTools::WithPackages
        )
        .unwrap(),
        "/t:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
    );
    let refused = path(&["/a:/b"], SystemTools::Base).unwrap_err();
    assert_eq!(refused.to_string(), "/a:/b must not contain ':'");
}
