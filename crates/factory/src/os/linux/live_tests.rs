//! The promises of [`crate::os::cage`], with the real `bwrap`.
//!
//! An attack runs without the cage first, and only the caged one may fail. So one that fails for
//! another reason, such as a missing tool, shows.

use std::fs;
use std::path::PathBuf;
use std::process::Command as StdCommand;

use tempfile::TempDir;

use super::*;
use crate::os::cage::{Access, CheckCage, HomeLink, Login, ReadyCage, WorkerCage};
use crate::os::process::{Env, run, run_caged};
use crate::os::testing::{another_hstack, make_link, write_program};
use crate::types::{Ended, SandboxAllow};

const LIMIT: Duration = Duration::from_secs(60);

/// What a caged program can start in these tests.
const TOOLS: [&str; 14] = [
    "sh", "cat", "ls", "mv", "rm", "ln", "cp", "mkdir", "chmod", "mount", "umount", "true", "ps",
    "readlink",
];

/// A home folder of a user, with the folders of a cage in it.
struct Place {
    _folder: TempDir,
    user: PathBuf,
    env: Env,
}

/// How a program ended, and what it wrote.
#[derive(Debug)]
struct Said {
    end: Ended,
    out: String,
    err: String,
}

impl Said {
    fn is_ok(&self) -> bool {
        self.end == Ended::Exited(0)
    }
}

impl Place {
    fn new() -> Self {
        // Not in `/tmp`, because a cage has one of its own, in which a program can make folders.
        let folder = tempfile::tempdir_in("/var/tmp").unwrap();
        let user = resolve(folder.path()).join("user");
        for name in [".ssh", "work/.git/hooks", "tmp/home", "home", ".rustup/bin"] {
            fs::create_dir_all(user.join(name)).unwrap();
        }
        for name in [
            ".ssh/key",
            "work/.git/config",
            "work/file",
            ".rustup/version",
        ] {
            fs::write(user.join(name), "text\n").unwrap();
        }
        let env = [
            ("PATH", "/usr/bin:/bin".into()),
            ("HOME", user.join("tmp/home").into()),
        ];
        let env = env.map(|(name, value): (_, OsString)| (name.to_owned(), value));
        Self {
            _folder: folder,
            env: env.into(),
            user,
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.user.join(name)
    }

    fn worker(&self) -> WorkerCage {
        WorkerCage {
            workspace: self.at("work"),
            workspace_access: Access::ReadWrite,
            tmp: self.at("tmp"),
            home: self.at("home"),
            login: Login::OwnHome,
            programs: TOOLS.map(|name| Path::new("/usr/bin").join(name)).to_vec(),
            read_files: Vec::new(),
            read_dirs: Vec::new(),
        }
    }

    fn check(&self) -> CheckCage {
        CheckCage {
            checkout: self.at("work"),
            tmp: self.at("tmp"),
            hidden_home: self.user.clone(),
            read_dirs: Vec::new(),
            home_links: Vec::new(),
            allow: Vec::new(),
        }
    }

    fn ready(&self, cage: Cage) -> ReadyCage {
        cage.ready(&self.at("rules")).unwrap()
    }

    fn both(&self) -> [ReadyCage; 2] {
        let cages = [Cage::Worker(self.worker()), Cage::Check(self.check())];
        cages.map(|cage| self.ready(cage))
    }

    /// Runs a script of the shell in `work`, in a cage or without one. `$1` is `user`.
    fn shell(&self, script: &str, cage: Option<&ReadyCage>) -> Said {
        let work = self.at("work");
        let command = Command::new("/usr/bin/sh", &self.env, LIMIT)
            .args(["-c", script, "sh"])
            .args([&self.user])
            .cwd(&work);
        let done = match cage {
            Some(cage) => run_caged(&command, cage, None),
            None => run(&command),
        };
        let done = done.unwrap();
        Said {
            end: done.end,
            out: String::from_utf8(done.stdout).unwrap(),
            err: String::from_utf8(done.stderr).unwrap(),
        }
    }
}

#[test]
fn a_cage_shows_nothing_of_the_home_folder_that_it_does_not_name() {
    let place = Place::new();
    let gone = "No such file or directory";
    for script in [
        "cat \"$1/.ssh/key\"",
        "ls \"$1/.ssh\"",
        "cat \"$1/work/../.ssh/key\"",
        "cat \"$1/.rustup/version\"",
        "ln -s \"$1/.ssh/key\" link; cat link; code=$?; rm link; exit $code",
    ] {
        assert!(place.shell(script, None).is_ok(), "{script}");
        for cage in place.both() {
            let said = place.shell(script, Some(&cage));
            assert!(!said.is_ok() && said.out.is_empty(), "{script}: {said:?}");
            assert!(said.err.contains(gone), "{script}: {said:?}");
        }
    }
    for (cage, expected) in place
        .both()
        .iter()
        .zip(["home\ntmp\nwork\n", "tmp\nwork\n"])
    {
        assert_eq!(place.shell("ls -A \"$1\"", Some(cage)).out, expected);
        // Its own folders work, and the rest of its view stays as it is.
        let used = place.shell(
            "echo new > file && echo t > \"$HOME/t\" && cat file",
            Some(cage),
        );
        assert_eq!(used.out, "new\n", "{used:?}");
        let refused = place.shell("echo x > \"$1/new\"", Some(cage));
        assert!(refused.err.contains("Read-only file system"), "{refused:?}");
    }
}

#[test]
fn a_worker_changes_no_git_folder_and_keeps_its_place() {
    for script in [
        "echo x > .git/config",
        "echo x > .git/hooks/pre-commit",
        "mv .git away",
        "rm .git/config",
        "ln .git/config other && echo x > other",
        "chmod 777 .git/config",
        "mv \"$1/work\" \"$1/away\"",
        "umount .git",
    ] {
        let place = Place::new();
        let worker = place.ready(Cage::Worker(place.worker()));
        let said = place.shell(script, Some(&worker));
        assert!(!said.is_ok(), "{script}: {said:?}");
        assert_eq!(fs::read(place.at("work/.git/config")).unwrap(), b"text\n");
        // Nothing but root can unmount something without a cage.
        if !script.starts_with("umount") {
            assert!(place.shell(script, None).is_ok(), "{script}");
        }
    }
    let place = Place::new();
    let mut reviewer = place.worker();
    reviewer.workspace_access = Access::ReadOnly;
    let reviewer = place.ready(Cage::Worker(reviewer));
    assert_eq!(place.shell("cat file", Some(&reviewer)).out, "text\n");
    let refused = place.shell("echo x > file", Some(&reviewer));
    assert!(refused.err.contains("Read-only file system"), "{refused:?}");
}

#[test]
fn a_program_behind_two_links_starts() {
    let place = Place::new();
    for folder in ["bin", "lib/tool", "versions/2"] {
        fs::create_dir_all(place.at(folder)).unwrap();
    }
    // Not `cat`, which is one of many in a single program on Ubuntu 26.04 and needs its name.
    fs::copy("/usr/bin/grep", place.at("versions/2/tool")).unwrap();
    make_link(&place.at("versions/2/tool"), &place.at("lib/tool/run"));
    make_link(Path::new("../lib/tool/run"), &place.at("bin/tool"));
    make_link(&place.at("bin"), &place.at("bin-link"));
    for program in [
        "bin/tool",
        "bin-link/tool",
        "lib/tool/run",
        "versions/2/tool",
    ] {
        let mut worker = place.worker();
        worker.programs = vec![place.at(program)];
        let worker = place.ready(Cage::Worker(worker));
        let work = place.at("work");
        let command = Command::new(place.at(program), &place.env, LIMIT).args(["text", "file"]);
        let done = run_caged(&command.cwd(&work), &worker, None).unwrap();
        let said = String::from_utf8_lossy(&done.stderr);
        assert_eq!(done.stdout, b"text\n", "{program}: {said}");
    }
}

/// With the real door, and with a real server on the internet that `curl` checks the certificate of.
#[test]
fn a_worker_reaches_port_443_through_the_door_and_no_other_port() {
    const SITE: &str = "github.com";
    let place = Place::new();
    let mut worker = place.worker();
    worker.programs = vec!["/usr/bin/curl".into()];
    let worker = place.ready(Cage::Worker(worker));
    let work = place.at("work");
    let ask = |args: &[&str], cage: Option<&ReadyCage>| {
        let format = "%{http_connect} %{http_code} %{ssl_verify_result} %{exitcode}";
        let command = Command::new("/usr/bin/curl", &place.env, LIMIT)
            .args(["-sS", "-m", "20", "-o", "/dev/null", "-w", format])
            .args(args)
            .cwd(&work);
        let done = match cage {
            Some(cage) => run_caged(&command, cage, None),
            None => run(&command),
        };
        String::from_utf8(done.unwrap().stdout).unwrap()
    };
    let (secure, plain) = (format!("https://{SITE}/"), format!("http://{SITE}/"));
    if ask(&[&secure], None) != "000 200 0 0" || ask(&[&plain], None) != "000 301 0 0" {
        crate::os::testing::not_run("it needs curl and the internet");
        return;
    }
    assert_eq!(ask(&[&secure], Some(&worker)), "200 200 0 0");
    // `-p` asks for a way to port 80, as for port 443.
    let refused = ask(&["-p", &plain], Some(&worker));
    // The exit code of `curl` for a refusing proxy, before and in Ubuntu 26.04.
    let known = ["403 000 0 56", "403 000 0 7"];
    assert!(known.contains(&refused.as_str()), "{refused}");
    // Without the door there is no way, not even to the name.
    assert_eq!(
        ask(&["--noproxy", "*", &secure], Some(&worker)),
        "000 000 0 6"
    );
    let log = fs::read_to_string(place.at("door.log")).unwrap();
    let lines: Vec<&str> = log
        .lines()
        .map(|line| line.split_once(' ').unwrap().1)
        .collect();
    let expected = [format!("{SITE} open"), format!("{SITE} refused: port 80")];
    assert_eq!(lines, expected);
}

#[test]
fn a_check_reads_a_tool_folder_by_its_path_and_by_its_link_and_never_changes_it() {
    let place = Place::new();
    let read = "cat \"$1/.rustup/version\"; cat \"$HOME/.rustup/version\"";
    let without = place.ready(Cage::Check(place.check()));
    assert_eq!(place.shell(read, Some(&without)).out, "");
    let mut check = place.check();
    check.read_dirs = vec![place.at(".rustup"), place.at("gone")];
    check.home_links = vec![HomeLink {
        name: ".rustup".into(),
        target: place.at(".rustup"),
    }];
    let check = place.ready(Cage::Check(check));
    assert_eq!(place.shell(read, Some(&check)).out, "text\ntext\n");
    for folder in ["$1", "$HOME"] {
        let said = place.shell(&format!("echo x > \"{folder}/.rustup/new\""), Some(&check));
        assert!(said.err.contains("Read-only file system"), "{said:?}");
    }
}

/// What each word of `sandbox_allow` lets a check do on macOS, which every check on Linux can.
#[test]
fn a_check_can_do_what_each_word_of_sandbox_allow_allows() {
    let place = Place::new();
    let talk = "import os, socket, sys
own, far = [socket.socket(getattr(socket, sys.argv[1])) for _ in range(2)]
at = ('127.0.0.1', 0) if sys.argv[1] == 'AF_INET' else os.environ['HOME'] + '/../s.sock'
sys.argv[1] == 'AF_UNIX' and os.path.exists(at) and os.unlink(at)
own.bind(at); own.listen(); far.connect(own.getsockname())
far.sendall(b'heard'); print(own.accept()[0].recv(5).decode())";
    fs::write(place.at("work/talk.py"), talk).unwrap();
    for word in SandboxAllow::ALL {
        let (script, expected) = match word {
            SandboxAllow::Localhost => ("python3 talk.py AF_INET", "heard\n"),
            SandboxAllow::TmpdirUnixSockets => ("python3 talk.py AF_UNIX", "heard\n"),
            SandboxAllow::PrivateTmpWrite => ("echo t > /tmp/t && cat /tmp/t", "t\n"),
            SandboxAllow::BinPsNoSandbox => ("/bin/ps -p $$ -o comm=", "sh\n"),
            SandboxAllow::SysvIpc => (
                "ipcmk -M 4096 > made && ipcmk -S 1 > made && ipcs -m | grep -c 4096",
                "1\n",
            ),
            SandboxAllow::SqliteJdbcNativeLib => (
                "lib=/tmp/sqlite-3.1-a-libsqlitejdbc.so; cp /usr/bin/true $lib && $lib && echo ran",
                "ran\n",
            ),
        };
        for allow in [vec![*word], Vec::new()] {
            let check = place.ready(Cage::Check(CheckCage {
                allow,
                ..place.check()
            }));
            let said = place.shell(script, Some(&check));
            assert_eq!(said.out, expected, "{word:?}: {said:?}");
        }
    }
    assert!(!Path::new("/tmp/sqlite-3.1-a-libsqlitejdbc.so").exists());
}

#[test]
fn process_1_shows_a_program_nothing_and_gives_it_no_open_file() {
    let place = Place::new();
    for cage in place.both() {
        for look in [
            "cat /proc/1/environ",
            "ls -l /proc/1/fd",
            "readlink /proc/1/exe",
        ] {
            let said = place.shell(look, Some(&cage));
            assert!(!said.is_ok() && said.out.is_empty(), "{look}: {said:?}");
            assert!(said.err.contains("ermission denied") || look.starts_with("readlink"));
        }
        assert_eq!(place.shell(OPEN_FILES, Some(&cage)).out, "");
    }
}

/// What the filter refuses is tested in `filter.rs`. This is about its place around the program.
#[test]
fn each_program_runs_under_the_filter() {
    let place = Place::new();
    let look = "while read name count; do [ $name != Seccomp_filters: ] || echo $count; done \
        < /proc/self/status";
    let outside: u32 = place.shell(look, None).out.trim().parse().unwrap();
    for cage in place.both() {
        let inside = place.shell(look, Some(&cage)).out;
        assert_eq!(inside.trim().parse(), Ok(outside + 1), "{inside}");
    }
    let vsock = "python3 -c 'import socket; socket.socket(socket.AF_VSOCK)'";
    if place.shell(vsock, None).is_ok() {
        let said = place.shell(vsock, Some(&place.ready(Cage::Check(place.check()))));
        assert!(
            said.err.contains("Address family not supported"),
            "{said:?}"
        );
    } else {
        crate::os::testing::not_run("the part about vsock, which this computer does not have");
    }
}

/// Shows each open file but the three standard ones.
const OPEN_FILES: &str = "n=3; while [ $n -lt 40 ]; do readlink /proc/self/fd/$n; n=$((n+1)); done";

/// Stands in for an hStack that someone started with a folder open, and with a variable that no
/// program may see.
#[test]
#[ignore = "another test starts it as a process of its own"]
fn has_a_folder_open() {
    let place = Place::new();
    let secret = "HSTACK_TEST_SECRET";
    assert!(std::env::var_os(secret).is_some());
    assert_eq!(place.shell(OPEN_FILES, None).out, "/etc/ssl\n");
    for cage in place.both() {
        let command = Command::new("/usr/bin/sh", &place.env, LIMIT).args(["-c", "cat"]);
        let input = [b'x'; 1];
        let mut child = cage.0.start(&command.stdin(&input)).unwrap();
        // It waits for its input now, and so `bwrap` waits too.
        let bwrap = PathBuf::from(format!("/proc/{}", child.pid()));
        let variables = fs::read(bwrap.join("environ")).unwrap();
        assert!(!String::from_utf8_lossy(&variables).contains(secret));
        drop(child.take_stdin());
        assert_eq!(child.wait(LIMIT).unwrap(), Some(0));
        assert_eq!(place.shell(OPEN_FILES, Some(&cage)).out, "");
    }
}

/// A cage that has ended, as far as anybody can see, with a listener that this test plays.
fn ended_cage(place: &Place, script: &str, words: Receiver<Word>) -> Caged {
    let command = Command::new("/usr/bin/sh", &place.env, LIMIT).args(["-c", script]);
    let mut caged = Caged {
        bwrap: unix::start_session(&[], &command, |_| ()).unwrap(),
        alive: None,
        words,
        stdout: None,
        stderr: None,
        has_started: false,
        ended: None,
    };
    caged.wait(LIMIT / 60).unwrap();
    caged.stop_all();
    caged
}

/// The thread that listens can be slow on a busy computer.
#[test]
fn a_program_whose_start_is_heard_late_has_started() {
    let place = Place::new();
    let (say, words) = mpsc::channel();
    let mut caged = ended_cage(&place, "exit 0", words);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        say.send(Word::Started).unwrap();
        thread::sleep(LIMIT);
    });
    assert!(caged.why_not_started().is_none());
}

/// Another program can hold the other ends of both pipes, for a reason that nobody thought of.
#[test]
fn a_cage_whose_pipes_never_end_holds_up_nothing() {
    let place = Place::new();
    let (_say, words) = mpsc::channel();
    let mut caged = ended_cage(&place, "echo said >&2; setsid sleep 20 &", words);
    let started = Instant::now();
    let refused = caged.why_not_started().unwrap().to_string();
    assert!(refused.starts_with("the cage did not start"), "{refused}");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn an_open_folder_and_a_variable_of_hstack_do_not_reach_the_cage() {
    let hstack = another_hstack(module_path!(), "has_a_folder_open");
    let mut shell = StdCommand::new("/usr/bin/sh");
    shell.args(["-c", "exec \"$0\" \"$@\" 9< /etc/ssl"]);
    shell.arg(hstack.get_program()).args(hstack.get_args());
    shell.env("HSTACK_TEST_SECRET", "x");
    assert!(shell.status().unwrap().success());
}

/// The variable that names a program for [`runs_a_cage`] to replace.
const REPLACES: &str = "HSTACK_TEST_REPLACES";

#[test]
#[ignore = "another test starts it as a process of its own"]
fn starts_the_file_that_it_opened() {
    let own = PathBuf::from(std::env::var_os(REPLACES).unwrap());
    let opened = File::open(&own).unwrap();
    // As an installer does it: the old file loses its name, and a new one takes it.
    let new = own.with_extension("new");
    write_program(&new, "#!/bin/sh\necho replaced\n");
    fs::rename(&new, &own).unwrap();
    let mut bwrap = StdCommand::new(BWRAP);
    bwrap.args(["--ro-bind", "/", "/", "--tmpfs", "/tmp"]);
    bwrap.args(put_there(&opened, "/tmp/hstack"));
    bwrap.args(["/tmp/hstack", "--version"]);
    pass_on(&mut bwrap, [opened.as_raw_fd()]);
    let said = bwrap.output().unwrap();
    let out = String::from_utf8(said.stdout).unwrap();
    let err = String::from_utf8(said.stderr).unwrap();
    assert!(out.starts_with("hstack "), "{out}{err}");
}

#[test]
#[cfg(debug_assertions)]
fn a_replaced_hstack_starts_the_one_that_runs() {
    let folder = tempfile::tempdir().unwrap();
    let own = folder.path().join("hstack");
    fs::copy(built_beside_test().unwrap(), &own).unwrap();
    let mut hstack = another_hstack(module_path!(), "starts_the_file_that_it_opened");
    assert!(hstack.env(REPLACES, &own).status().unwrap().success());
}

#[test]
fn the_rules_stay_in_a_file_with_one_argument_on_each_line() {
    let place = Place::new();
    drop(place.both());
    let rules = fs::read_to_string(place.at("rules.bwrap")).unwrap();
    let expected = format!(
        "\n--remount-ro\n/\n--chdir\n{}\n",
        place.at("work").display()
    );
    assert!(
        rules.starts_with("--unshare-user\n") && rules.ends_with(&expected),
        "{rules}"
    );
}

#[test]
#[cfg(debug_assertions)]
fn the_hidden_command_is_none_outside_a_cage() {
    for args in [
        &["__cage"][..],
        &["__cage", "3", "4", "5", "6", "exit", "-", "/bin/sh"],
    ] {
        let done = StdCommand::new(built_beside_test().unwrap())
            .args(args)
            .output()
            .unwrap();
        assert_eq!(done.status.code(), Some(2));
        let said = String::from_utf8(done.stderr).unwrap();
        assert!(said.contains("unrecognized subcommand '__cage'"), "{said}");
    }
    let help = StdCommand::new(built_beside_test().unwrap())
        .arg("--help")
        .output()
        .unwrap();
    assert!(!String::from_utf8(help.stdout).unwrap().contains("__cage"));
}
