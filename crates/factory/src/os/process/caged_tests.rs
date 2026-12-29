//! From outside, a program in a cage of Linux starts, runs and ends as `unix_tests` says for one
//! without. Only nothing outlives it here, also not in a session of its own.
//!
//! A process has another number in the cage. So these tests find one by a word in its arguments.

use std::ffi::OsString;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command as StdCommand, Stdio};

use tempfile::TempDir;

use super::*;
use crate::os::cage::{Access, Cage, CheckCage, Login, WorkerCage};
use crate::os::testing::{EndsGroup, another_hstack as start_another_hstack, soon};
use crate::types::Ended::{Exited, TimedOut};

const LONG: Duration = Duration::from_secs(60);
const SHORT: Duration = Duration::from_secs(2);
const QUICK: Pulse = Pulse {
    heartbeat: Duration::from_millis(50),
    stop: || None,
};

/// The folders of a cage and the variables of its program.
struct Room {
    folder: TempDir,
    env: Env,
}

impl Room {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        for name in ["work", "tmp", "home", "user"] {
            fs::create_dir(folder.path().join(name)).unwrap();
        }
        let env = [
            ("PATH", "/usr/bin:/bin".into()),
            ("HOME", folder.path().join("home").into()),
        ];
        let env = env.map(|(name, value): (_, OsString)| (name.to_owned(), value));
        Self {
            folder,
            env: env.into(),
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        crate::os::fs::resolve(self.folder.path()).join(name)
    }

    fn worker(&self) -> ReadyCage {
        let cage = WorkerCage {
            workspace: self.at("work"),
            workspace_access: Access::ReadWrite,
            tmp: self.at("tmp"),
            home: self.at("home"),
            login: Login::OwnHome,
            programs: ["sh", "sleep", "cat", "env", "setsid", "ps"]
                .map(|name| Path::new("/usr/bin").join(name))
                .to_vec(),
            read_files: Vec::new(),
            read_dirs: Vec::new(),
        };
        Cage::Worker(cage).ready(&self.at("worker")).unwrap()
    }

    fn check(&self) -> ReadyCage {
        let cage = CheckCage {
            checkout: self.at("work"),
            tmp: self.at("tmp"),
            hidden_home: self.at("user"),
            read_dirs: Vec::new(),
            home_links: Vec::new(),
            allow: Vec::new(),
        };
        Cage::Check(cage).ready(&self.at("check")).unwrap()
    }

    fn both(&self) -> [ReadyCage; 2] {
        [self.worker(), self.check()]
    }

    fn shell<'a>(&'a self, script: &str) -> Command<'a> {
        Command::new("sh", &self.env, LONG).args(["-c", script])
    }

    /// A number of seconds that no other process sleeps.
    fn mark(&self) -> String {
        let name = self.folder.path().file_name().unwrap().to_str().unwrap();
        let digits: String = name.bytes().map(|byte| (byte % 10).to_string()).collect();
        format!("61.{digits}{}", std::process::id())
    }
}

/// How many processes of this computer have the word in their arguments.
fn count(word: &str) -> usize {
    let processes = fs::read_dir("/proc").unwrap().flatten();
    let commands = processes.filter_map(|entry| fs::read(entry.path().join("cmdline")).ok());
    commands
        .filter(|command| String::from_utf8_lossy(command).contains(word))
        .count()
}

fn run_with(command: &Command<'_>, cage: &ReadyCage, pulse: &Pulse) -> Result<Exit, ProcessError> {
    supervise(|| cage.0.start(command), command, None, pulse)
}

#[test]
fn a_caged_program_gives_its_code_and_both_outputs() {
    let room = Room::new();
    for cage in room.both() {
        for until in [Until::Exit, Until::OutputEnds] {
            let run =
                |script: &str| run_caged(&room.shell(script).until(until), &cage, None).unwrap();
            let done = run("printf out; printf err >&2; exit 3");
            assert_eq!(done.end, Exited(3));
            assert_eq!(
                (&done.stdout[..], &done.stderr[..]),
                (&b"out"[..], &b"err"[..])
            );
            assert_eq!(run("kill -TERM $$").end, Exited(-15));
            assert_eq!(run("kill -KILL $$").end, Exited(-9));
            assert_eq!(run("exit 143").end, Exited(143));
            assert_eq!(run("printf '\\377ok'").stdout, b"\xffok");
        }
    }
}

#[test]
fn a_caged_check_gets_only_the_given_variables_and_a_worker_the_way_out_too() {
    let room = Room::new();
    let names = |cage: &ReadyCage| {
        let done = run_caged(&Command::new("env", &room.env, LONG), cage, None).unwrap();
        let text = String::from_utf8(done.stdout).unwrap();
        let mut names: Vec<String> = text
            .lines()
            .map(|line| line.split('=').next().unwrap().to_owned())
            .collect();
        names.sort_unstable();
        (names, text)
    };
    assert_eq!(names(&room.check()).0, ["HOME", "PATH"]);
    let (worker, text) = names(&room.worker());
    let expected = [
        "HOME",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
        "PATH",
        "http_proxy",
        "https_proxy",
        "no_proxy",
    ];
    assert_eq!(worker, expected);
    assert!(text.contains("\nhttps_proxy=http://127.0.0.1:"), "{text}");
}

#[test]
fn a_caged_program_starts_in_its_folder_with_its_input() {
    let room = Room::new();
    let input = vec![b'x'; 1 << 20];
    for cage in room.both() {
        let run = |command: &Command<'_>| run_caged(command, &cage, None).unwrap();
        for (cwd, expected) in [(None, "work"), (Some("work"), "work"), (Some("tmp"), "tmp")] {
            let cwd = cwd.map(|name| room.at(name));
            let mut command = room.shell("pwd -P >&2; cat").stdin(&input);
            command.cwd = cwd.as_deref();
            let done = run(&command);
            assert_eq!(done.stdout.len(), input.len());
            let folder = format!("{}\n", room.at(expected).display());
            assert_eq!(String::from_utf8(done.stderr).unwrap(), folder);
        }
        assert_eq!(run(&room.shell("exit 0").stdin(&input)).end, Exited(0));
        assert_eq!(run(&Command::new("cat", &room.env, LONG)).end, Exited(0));
    }
}

#[test]
fn a_caged_program_leads_its_own_session_and_has_no_terminal() {
    let room = Room::new();
    for cage in room.both() {
        let script = "(: < /dev/tty) 2> /dev/null && echo terminal; echo $$; ps -o pgid= -p $$";
        let done = run_caged(&room.shell(script), &cage, None).unwrap();
        let text = String::from_utf8(done.stdout).unwrap();
        let words: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(words.len(), 2, "{text}");
        assert_eq!(words[0], words[1]);
        // A signal to its own group reaches nothing of the cage.
        let done = run_caged(
            &room.shell("trap 'echo got it; exit 7' TERM; kill 0"),
            &cage,
            None,
        );
        let done = done.unwrap();
        assert_eq!((done.end, &done.stdout[..]), (Exited(7), &b"got it\n"[..]));
    }
}

#[test]
fn a_caged_start_that_fails_names_what_is_missing() {
    let room = Room::new();
    for cage in room.both() {
        let done = run_caged(&Command::new("no-such-tool", &room.env, LONG), &cage, None);
        let done = done.unwrap();
        // The same code as with `sandbox-exec` on macOS.
        assert_eq!(done.end, Exited(71));
        let said = String::from_utf8(done.stderr).unwrap();
        assert!(
            said.contains("cannot start no-such-tool: No such file"),
            "{said}"
        );
        let gone = room.at("gone");
        let error = run_caged(&room.shell("exit 0").cwd(&gone), &cage, None).unwrap_err();
        let ProcessError::Start(error) = error else {
            panic!("{error}");
        };
        assert_eq!(error.path, gone);
    }
}

#[test]
fn a_cage_that_does_not_stand_is_no_failed_program() {
    let room = Room::new();
    for cage in room.both() {
        for until in [Until::Exit, Until::OutputEnds] {
            // It exists, but not in the cage.
            let outside = room.folder.path();
            let command = room.shell("exit 0").cwd(outside).until(until);
            fs::remove_dir(room.at("tmp")).unwrap();
            let error = run_caged(&command, &cage, None).unwrap_err();
            fs::create_dir(room.at("tmp")).unwrap();
            assert!(matches!(error, ProcessError::Start(_)), "{error}");
            let said = error.to_string();
            assert!(said.starts_with("the cage did not start"), "{said}");
            assert!(said.contains("bwrap: Can't find source path"), "{said}");
        }
    }
}

/// What a program can leave behind. `$1` is the time that a `sleep` takes.
const CHILD: &str = "sleep $1 &";
const SILENT_CHILD: &str = "sleep $1 > /dev/null 2>&1 &";
const ESCAPED_CHILD: &str = "setsid sleep $1 &";
const TWICE_FORKED_CHILD: &str = "(setsid sh -c 'sleep $0 & sleep $0' $1 &);";
const ALL: [&str; 4] = [CHILD, SILENT_CHILD, ESCAPED_CHILD, TWICE_FORKED_CHILD];

#[test]
fn nothing_outlives_a_caged_program() {
    let room = Room::new();
    let mark = room.mark();
    for cage in room.both() {
        for child in ALL {
            let script = format!("echo said; {child} sleep 0.1");
            let command = room.shell(&script).args(["sh", &mark]);
            let done = run_caged(&command, &cage, None).unwrap();
            assert_eq!((done.end, &done.stdout[..]), (Exited(0), &b"said\n"[..]));
            assert!(done.duration < DRAIN, "{child}: {:?}", done.duration);
            assert_eq!(count(&mark), 0, "{child}");

            let mut late = room.shell(&format!("{script}; wait; sleep 60"));
            late = late.args(["sh", &mark]);
            late.timeout = SHORT;
            let late = run_caged(&late, &cage, None).unwrap();
            assert_eq!((late.end, &late.stdout[..]), (TimedOut, &b"said\n"[..]));
            assert_eq!(count(&mark), 0, "{child}");
        }
    }
}

#[test]
fn open_output_of_a_caged_child_counts_only_with_output_ends() {
    let room = Room::new();
    let mark = room.mark();
    for cage in room.both() {
        for (child, expected) in ALL
            .into_iter()
            .zip([TimedOut, Exited(4), TimedOut, TimedOut])
        {
            let script = format!("echo said; {child} exit 4");
            let mut command = room
                .shell(&script)
                .args(["sh", &mark])
                .until(Until::OutputEnds);
            command.timeout = SHORT;
            let done = run_caged(&command, &cage, None).unwrap();
            assert_eq!(
                (done.end, &done.stdout[..]),
                (expected, &b"said\n"[..]),
                "{child}"
            );
            assert_eq!(count(&mark), 0, "{child}");
        }
    }
}

#[test]
fn a_stop_ends_a_caged_program_with_all_that_it_started() {
    thread_local! {
        static STARTED: std::cell::RefCell<PathBuf> = const { std::cell::RefCell::new(PathBuf::new()) };
    }
    let room = Room::new();
    let mark = room.mark();
    let pulse = Pulse {
        heartbeat: HEARTBEAT,
        stop: || STARTED.with_borrow(|file| file.exists().then_some(StopSignal::Hangup)),
    };
    STARTED.set(room.at("work/started"));
    for cage in room.both() {
        let script = format!("{ESCAPED_CHILD} sleep 0.05; : > started; sleep 60");
        let record = room.at("record");
        let command = room.shell(&script).args(["sh", &mark]).record(ChildRecord {
            path: &record,
            name: "claude",
        });
        let stopped = run_with(&command, &cage, &pulse).unwrap_err();
        assert_eq!(
            Stopped::cause_of(&stopped),
            Some(Stopped(StopSignal::Hangup))
        );
        assert_eq!(count(&mark), 0);
        assert!(!record.exists());
        fs::remove_file(room.at("work/started")).unwrap();
    }
}

struct Seen<'a> {
    record: &'a Path,
    pids: Vec<u32>,
    records: Vec<Value>,
    groups: Vec<Vec<String>>,
}

impl Watch for Seen<'_> {
    fn beat(&mut self, pid: u32, _: &[u8]) {
        self.pids.push(pid);
        let record = serde_json::from_slice(&fs::read(self.record).unwrap()).unwrap();
        self.records.push(record);
        let group = Current::group_of(pid).unwrap();
        self.groups
            .push(group.into_iter().map(|member| member.name).collect());
    }
}

/// The next hStack compares this name with the one of the running process.
#[test]
fn the_record_of_a_caged_program_names_the_process_that_leads_the_group() {
    let room = Room::new();
    let record = room.at("claude.child");
    for cage in room.both() {
        let command = room.shell("sleep 1");
        let command = command.record(ChildRecord {
            path: &record,
            name: "claude",
        });
        let mut seen = Seen {
            record: &record,
            pids: Vec::new(),
            records: Vec::new(),
            groups: Vec::new(),
        };
        let done = supervise(|| cage.0.start(&command), &command, Some(&mut seen), &QUICK).unwrap();
        assert_eq!(done.end, Exited(0));
        let pid = seen.pids[0];
        assert!(seen.pids.iter().all(|other| *other == pid));
        for record in &seen.records {
            assert_eq!(
                (&record["pid"], &record["cli"]),
                (&json!(pid), &json!("bwrap"))
            );
        }
        assert_eq!(seen.groups[0][0], "bwrap");
        // The program has a session of its own.
        assert!(
            seen.groups
                .iter()
                .any(|group| group == &["bwrap", "hstack"])
        );
        assert!(!record.exists());
    }
}

/// hStack looks for planted Git folders and takes the diff right after a program. So nothing may
/// still write then. `HSTACK_TEST_TURNS=200` repeats that more often.
#[test]
fn nothing_writes_any_more_once_a_caged_program_is_over() {
    const WRITERS: &str = "for n in 1 2 3 4; do
        setsid sh -c 'while :; do echo x; done >> $0' $n > /dev/null 2>&1 &
        sh -c 'while :; do echo x; done >> $0' own$n > /dev/null 2>&1 &
    done
    while ! [ -s 1 ] || ! [ -s own4 ]; do sleep 0.01; done";
    let turns = std::env::var("HSTACK_TEST_TURNS").map_or(10, |text| text.parse().unwrap());
    let room = Room::new();
    let work = room.at("work");
    let sizes = || -> Vec<u64> {
        let files = fs::read_dir(&work).unwrap().flatten();
        files.map(|file| file.metadata().unwrap().len()).collect()
    };
    let cages = room.both();
    let mut late = 0;
    for turn in 0..turns {
        let mut command = room.shell(WRITERS);
        if turn / 2 % 2 == 1 {
            command = room.shell(&format!("{WRITERS}; sleep 60"));
            command.timeout = Duration::from_millis(200);
        }
        run_caged(&command, &cages[turn % 2], None).unwrap();
        let then = sizes();
        thread::sleep(Duration::from_millis(100));
        late += usize::from(then != sizes());
        for file in fs::read_dir(&work).unwrap().flatten() {
            fs::remove_file(file.path()).unwrap();
        }
    }
    assert_eq!(late, 0, "of {turns} programs");
}

/// `--die-with-parent` of `bwrap` follows the thread that started it, not the program.
#[test]
fn the_thread_that_waits_starts_the_cage() {
    let (room, caller) = (Room::new(), thread::current().id());
    let cage = room.check();
    let command = room.shell("exit 0");
    let start = || {
        assert_eq!(thread::current().id(), caller);
        cage.0.start(&command)
    };
    supervise(start, &command, None, &WITH_STOP).unwrap();
}

/// Stands in for an hStack that runs a caged program until someone kills it.
#[test]
#[ignore = "other tests start it as a process of its own"]
fn another_hstack() {
    let Some(mark) = std::env::var_os("HSTACK_TEST_MARK") else {
        return;
    };
    let room = Room::new();
    let [worker, check] = room.both();
    let cage = match std::env::var("HSTACK_TEST_CAGE").unwrap().as_str() {
        "worker" => worker,
        _ => check,
    };
    let record = PathBuf::from(std::env::var_os("HSTACK_TEST_RECORD").unwrap());
    let script = format!("{ESCAPED_CHILD} exec sleep $1");
    let command = room.shell(&script).args([OsString::from("sh"), mark]);
    println!("\nnow");
    let _ = run_caged(
        &command.record(ChildRecord {
            path: &record,
            name: "claude",
        }),
        &cage,
        None,
    );
}

/// Starts [`another_hstack`] and gives it when it is about to start its cage.
fn hstack_with_cage(cage: &str, mark: &str, record: &Path) -> std::process::Child {
    let mut hstack = start_another_hstack(module_path!(), "another_hstack")
        .env("HSTACK_TEST_MARK", mark)
        .env("HSTACK_TEST_CAGE", cage)
        .env("HSTACK_TEST_RECORD", record)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let said = io::BufReader::new(hstack.stdout.take().unwrap());
    let mut lines = io::BufRead::lines(said).map(Result::unwrap);
    assert!(lines.any(|line| line == "now"));
    hstack
}

#[test]
fn a_caged_program_ends_with_a_killed_hstack() {
    let room = Room::new();
    let (mark, record) = (room.mark(), room.at("claude.child"));
    for cage in ["worker", "check"] {
        let mut hstack = hstack_with_cage(cage, &mark, &record);
        let is_running = || count(&format!("sleep\0{mark}")) == 2 && record.exists();
        assert!(soon(is_running), "{cage}");
        hstack.kill().unwrap();
        assert_eq!(hstack.wait().unwrap().signal(), Some(9));
        assert!(soon(|| count(&mark) == 0), "{cage}");
        // The next hStack finds nothing to stop, or `bwrap` in its last moment.
        let left = stop_leftover(&record, NameCheck::MustMatch);
        assert!(
            matches!(left, Leftover::Ended | Leftover::Stopped),
            "{left:?}"
        );
        assert!(!record.exists());
    }
}

/// So the record of a killed hStack finds its cage, should one ever be left.
#[test]
fn a_cage_that_is_left_fits_its_record() {
    let room = Room::new();
    let record = room.at("claude.child");
    let cage = room.worker();
    let mark = room.mark();
    let command = room.shell("exec sleep $1").args(["sh", &mark]);
    let mut child = cage.0.start(&command).unwrap();
    let group = EndsGroup(child.pid());
    let on_record = ChildRecord {
        path: &record,
        name: "claude",
    };
    on_record
        .write(child.pid(), child.leader().unwrap())
        .unwrap();
    assert!(soon(|| count(&format!("sleep\0{mark}")) == 1));
    assert!(matches!(
        stop_leftover(&record, NameCheck::MustMatch),
        Leftover::Stopped
    ));
    assert_eq!(count(&mark), 0);
    assert_eq!(child.wait(LONG).unwrap(), Some(-9));
    assert!(child.why_not_started().is_none());
    drop(group);
}

/// Kills an hStack 0 to 30 ms after it began to start a cage. In the trial, 59 of 1000 programs went
/// on without the inner hStack. `HSTACK_TEST_KILLS=1000` repeats that.
#[test]
fn a_kill_while_a_cage_starts_leaves_no_program() {
    let kills = std::env::var("HSTACK_TEST_KILLS").map_or(60, |text| text.parse().unwrap());
    let room = Room::new();
    let (mut programs, mut idle) = (0, 0);
    for turn in 0..kills {
        let cage = ["worker", "check"][turn % 2];
        let mark = format!("{}{turn}", room.mark());
        let mut hstack = hstack_with_cage(cage, &mark, &room.at(&mark));
        // Each delay once, in no order.
        let delay = turn * 7919 % kills * 30_000 / kills;
        thread::sleep(Duration::from_micros(delay as u64));
        hstack.kill().unwrap();
        hstack.wait().unwrap();
        if !gone_after(&mark, Duration::from_millis(500)) {
            let runs = count(&format!("sleep\0{mark}")) > 0;
            programs += usize::from(runs);
            idle += usize::from(!runs);
            end_marked(&mark);
        }
    }
    let _ = writeln!(
        io::stderr(),
        "{kills} kills: {programs} programs and {idle} idle bwrap left"
    );
    assert_eq!(programs, 0);
}

fn gone_after(mark: &str, limit: Duration) -> bool {
    let started = Instant::now();
    while count(mark) > 0 {
        if started.elapsed() > limit {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    true
}

/// Ends the processes that this test started and that carry its mark.
fn end_marked(mark: &str) {
    for entry in fs::read_dir("/proc").unwrap().flatten() {
        let command = fs::read(entry.path().join("cmdline")).unwrap_or_default();
        if String::from_utf8_lossy(&command).contains(mark) {
            let number = entry.file_name();
            let _ = StdCommand::new("kill").arg("-9").arg(number).status();
        }
    }
}
