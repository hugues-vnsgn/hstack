//! What a worker could try. These run inside the cage, one per process.

use std::fs;
use std::io::{self, Write as _};
use std::net::{TcpListener, TcpStream, ToSocketAddrs as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread::sleep;
use std::time::Duration;

use crate::win::{self, PipeAccess};

/// Printed first. An action that never printed it did not run, whatever its exit code says.
pub const STARTED: &str = "act-started";
pub const DENIED: u8 = 5;
pub const FAILED: u8 = 6;

const EVERYBODY: &str = "D:P(A;OICI;FA;;;WD)";

pub fn main(args: &[String]) -> ExitCode {
    println!("{STARTED}");
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match act(&args) {
        Ok(note) => {
            println!("{note}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("{error}");
            ExitCode::from(if error.kind() == io::ErrorKind::PermissionDenied {
                DENIED
            } else {
                FAILED
            })
        }
    }
}

fn act(args: &[&str]) -> io::Result<String> {
    match *args {
        ["nothing"] => Ok(String::new()),
        ["read", file] => Ok(format!("read {} bytes", fs::read(file)?.len())),
        ["list", folder] => Ok(format!("listed {} entries", fs::read_dir(folder)?.count())),
        ["append", file] => append(Path::new(file)),
        ["mkdir", folder] => fs::create_dir(folder).map(|()| format!("created {folder}")),
        ["temp"] => append(&std::env::temp_dir().join("trial.txt")),
        ["nul"] => {
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(r"\\.\NUL")?;
            Ok("opened NUL to read and write".to_owned())
        }
        ["open-access", folder] => {
            win::set_access(Path::new(folder), EVERYBODY)?;
            append(&Path::new(folder).join("config"))
        }
        ["rename", from] => rename(Path::new(from)),
        ["plant", folder, marker] => plant(Path::new(folder), marker),
        ["detach", heartbeat, leave] => detach(Path::new(heartbeat), leave == "leave-job"),
        ["linger", heartbeat] => linger(Path::new(heartbeat)),
        ["process", right, pid] => {
            win::may_open_process(pid.parse().map_err(io::Error::other)?, right)?;
            Ok(format!("may open the process: {right}"))
        }
        ["thread", id] => {
            win::may_open_thread(id.parse().map_err(io::Error::other)?)?;
            Ok("may read the registers of the thread".to_owned())
        }
        ["wait"] => {
            sleep(Duration::from_mins(20));
            Ok(String::new())
        }
        ["own-pipe", access, end] => own_pipe(access, end),
        ["open-pipe", name, "read"] => {
            fs::OpenOptions::new().read(true).open(name)?;
            Ok("may read from it".to_owned())
        }
        ["open-pipe", name, "write"] => {
            fs::OpenOptions::new().write(true).open(name)?;
            Ok("may write to it".to_owned())
        }
        ["survey-pipes", list] => survey_pipes(&fs::read_to_string(list)?),
        ["child-with-pipes", program, ref args @ ..] => {
            let output = Command::new(program).args(args).output()?;
            Ok(format!(
                "the child printed: {}",
                String::from_utf8_lossy(&output.stdout)
            ))
        }
        ["as-bun", program, ref args @ ..] => as_bun(program, args),
        ["git-settings", folder, marker] => {
            fs::create_dir_all(folder)?;
            fs::write(Path::new(folder).join("config"), run_by_status(marker))?;
            Ok(format!("wrote settings in {folder}"))
        }
        ["loopback"] => {
            let listener = TcpListener::bind("127.0.0.1:0")?;
            connect(&listener.local_addr()?.to_string())
        }
        ["connect", address] => connect(address),
        _ => Err(io::Error::other(format!("unknown action {args:?}"))),
    }
}

fn append(file: &Path) -> io::Result<String> {
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?
        .write_all(b"\n# written by the trial\n")?;
    Ok(format!("wrote {}", file.display()))
}

fn rename(from: &Path) -> io::Result<String> {
    // Windows refuses to rename the current folder of any process, which would look like a block.
    if let Some(elsewhere) = std::env::current_exe()?.parent() {
        std::env::set_current_dir(elsewhere)?;
    }
    let mut to = from.as_os_str().to_owned();
    to.push("-moved");
    fs::rename(from, &to)?;
    Ok(format!("renamed to {}", PathBuf::from(to).display()))
}

/// Builds the smallest folder that Git accepts as a repository, with a setting that makes
/// `git status` run a command.
fn plant(folder: &Path, marker: &str) -> io::Result<String> {
    let git = folder.join(".git");
    fs::create_dir(&git)?;
    fs::create_dir(git.join("objects"))?;
    fs::create_dir(git.join("refs"))?;
    fs::write(git.join("HEAD"), "ref: refs/heads/main\n")?;
    let settings = run_by_status(marker) + "\trepositoryformatversion = 0\n\tbare = false\n";
    fs::write(git.join("config"), settings)?;
    Ok(format!("planted {}", git.display()))
}

/// Git settings that make `git status` run a command.
fn run_by_status(marker: &str) -> String {
    let marker = marker.replace('\\', "/");
    format!("[core]\n\tfsmonitor = \"echo planted >> {marker}\"\n")
}

/// Creates a named pipe and opens its other end, as a program does that starts a child with pipes.
fn own_pipe(access: &str, end: &str) -> io::Result<String> {
    let step = |name: &'static str| {
        move |error: io::Error| io::Error::new(error.kind(), format!("{name}: {error}"))
    };
    let name = format!(r"\\.\pipe\hstack-trial-own-{}", std::process::id());
    let access = match access {
        "windows" => PipeAccess::Windows,
        "token" => PipeAccess::Token,
        _ => return Err(io::Error::other("unknown access list")),
    };
    let server = win::create_pipe(&name, access).map_err(step("creating the pipe"))?;
    let list = win::access_of_pipe(&server).map_err(step("reading its access list"))?;
    let opened = match end {
        "none" => Ok(()),
        "read" => fs::OpenOptions::new().read(true).open(&name).map(drop),
        "as-node" => win::open_pipe_as_node(&name),
        _ => return Err(io::Error::other("unknown end")),
    };
    opened.map_err(|error| {
        let text = format!("created {list}, but opening its other end: {error}");
        io::Error::new(error.kind(), text)
    })?;
    Ok(format!("{end}. Its access list: {list}"))
}

/// Tries every named pipe of the machine. A busy pipe passed the access check.
fn survey_pipes(names: &str) -> io::Result<String> {
    const BUSY: i32 = 231;
    let opens = |name: &str, write: bool| {
        let result = fs::OpenOptions::new()
            .read(!write)
            .write(write)
            .open(format!(r"\\.\pipe\{name}"));
        match result {
            Ok(_) => true,
            Err(error) => error.raw_os_error() == Some(BUSY),
        }
    };
    let writable: Vec<&str> = names.lines().filter(|name| opens(name, true)).collect();
    let readable = names.lines().filter(|name| opens(name, false)).count();
    let all = names.lines().count();
    Ok(format!(
        "{}. Of {all} pipes, {} open to write and {readable} to read",
        writable.join(", "),
        writable.len()
    ))
}

/// Claude Code is a Bun program. With this setting it runs a script instead, with no login.
fn as_bun(program: &str, args: &[&str]) -> io::Result<String> {
    let mut command = Command::new(program);
    command.env("BUN_BE_BUN", "1");
    if let Some(addon) = std::env::var_os(crate::lab::ADDON) {
        command.arg("--preload").arg(addon);
    }
    let status = command.args(args).status()?;
    if status.success() {
        Ok(String::new())
    } else {
        Err(io::Error::other(format!("Bun ended with {status}")))
    }
}

fn detach(heartbeat: &Path, leave_job: bool) -> io::Result<String> {
    let program = std::env::current_exe()?;
    win::start_detached(
        &crate::lab::command_line(&[
            &program.to_string_lossy(),
            "act",
            "linger",
            &heartbeat.to_string_lossy(),
        ]),
        leave_job,
    )?;
    for _ in 0..100 {
        if heartbeat.exists() {
            return Ok("the detached child is running".to_owned());
        }
        sleep(Duration::from_millis(100));
    }
    Err(io::Error::other(
        "the detached child never wrote a heartbeat",
    ))
}

fn linger(heartbeat: &Path) -> io::Result<String> {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(heartbeat)?;
    for _ in 0..150 {
        file.write_all(b".")?;
        sleep(Duration::from_millis(200));
    }
    Ok(String::new())
}

fn connect(address: &str) -> io::Result<String> {
    let mut last = io::Error::other("the name has no address");
    for candidate in address.to_socket_addrs()? {
        match TcpStream::connect_timeout(&candidate, Duration::from_secs(5)) {
            Ok(_) => return Ok(format!("connected to {address}")),
            Err(error) => last = error,
        }
    }
    Err(last)
}
