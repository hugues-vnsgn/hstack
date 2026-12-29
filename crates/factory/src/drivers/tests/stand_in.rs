//! Stands in for `claude` and `agy`. The tests build this file on its own with `rustc`, because a
//! cage starts no script.
//!
//! Its orders are files on its stage. That is the folder `stage` in its temporary folder, or in its
//! home folder if it runs without a cage. It writes down there how it was started. Each file name
//! begins with `usage` for `agy usage` and with `run` for all else.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, exit};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

pub fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args == ["linger"] {
        thread::sleep(Duration::from_secs(60));
        return;
    }
    let folder = |name| PathBuf::from(env::var_os(name).expect("a tool gets this variable"));
    let home = folder("HOME");
    let stage = [folder("TMPDIR"), home.clone()].map(|folder| folder.join("stage"));
    let stage = stage.iter().find(|stage| stage.is_dir());
    let stage = stage.expect("the test has made a stage");
    let is_usage = args.first().is_some_and(|arg| arg == "usage");
    let act = if is_usage { "usage" } else { "run" };
    let at = |name: &str| stage.join(format!("{act}.{name}"));
    let template = fs::metadata(stage.join("usage.stdout"))
        .ok()
        .map(|known| known.permissions());
    let note = |name: &str, text: &[u8]| {
        let path = at(name);
        fs::write(&path, text).expect("the stage is open");
        if let Some(permissions) = &template {
            let _ = fs::set_permissions(&path, permissions.clone());
        }
    };

    let mut stdin = Vec::new();
    let end = io::stdin().read_to_end(&mut stdin);
    end.expect("the input ends");
    let mut variables: Vec<String> = env::vars().map(|(key, value)| key + "=" + &value).collect();
    variables.sort();
    let cwd = env::current_dir().expect("the tool starts somewhere");
    note("stdin", &stdin);
    note("args", args.join("\0").as_bytes());
    note("env", variables.join("\0").as_bytes());
    note("cwd", cwd.to_string_lossy().as_bytes());
    note("pid", std::process::id().to_string().as_bytes());
    let entries = fs::read_dir(&cwd).map_or(0, Iterator::count);
    note("entries", entries.to_string().as_bytes());

    let mut looked = String::new();
    for path in String::from_utf8(read(at("reads")))
        .expect("paths are text")
        .lines()
    {
        looked += if fs::read(path).is_ok() {
            "open "
        } else {
            "closed "
        };
    }
    for path in String::from_utf8(read(at("writes")))
        .expect("paths are text")
        .lines()
    {
        looked += if fs::write(path, "w").is_ok() {
            if let Some(permissions) = &template {
                let _ = fs::set_permissions(path, permissions.clone());
            }
            "open "
        } else {
            "closed "
        };
    }
    note("looked", looked.as_bytes());

    if let Ok(login) = fs::read(at("new-login")) {
        let own = env::args().next().expect("a tool has a name");
        let place = if own.ends_with("claude") {
            ".claude/.credentials.json"
        } else {
            ".gemini/antigravity-cli/antigravity-oauth-token"
        };
        fs::write(home.join(place), login).expect("the home is open");
    }
    if at("lingers").exists() {
        let own = env::current_exe().expect("this program has a path");
        let child = Command::new(own).arg("linger").spawn();
        #[expect(clippy::zombie_processes, reason = "it is there to outlive this one")]
        let child = child.expect("a tool may start itself");
        note("child", child.id().to_string().as_bytes());
    }
    // A test that was itself ended says nothing more, and nobody else stops this program.
    let give_up = Instant::now() + Duration::from_secs(120);
    let wait_for = |name| {
        while !at(name).exists() {
            assert!(Instant::now() < give_up, "nobody made {name}");
            thread::sleep(Duration::from_millis(5));
        }
    };
    if at("waits").exists() {
        wait_for("start");
    }
    let (mut stdout, mut stderr) = (io::stdout(), io::stderr());
    let written = stdout.write_all(&read(at("stdout")));
    let written = written.and_then(|()| stdout.flush());
    let written = written.and_then(|()| stderr.write_all(&read(at("stderr"))));
    written.expect("somebody reads this");
    if at("holds").exists() {
        note("held", b"");
        wait_for("go");
    }
    let code = String::from_utf8(read(at("exit"))).expect("the code is a number");
    exit(code.parse().unwrap_or(0));
}

/// What a file holds, or nothing if there is none.
fn read(path: PathBuf) -> Vec<u8> {
    fs::read(path).unwrap_or_default()
}
