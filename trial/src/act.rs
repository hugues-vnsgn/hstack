//! What a worker could try. These run inside the cage, one per process.

use std::fs;
use std::io::{self, Write as _};
use std::net::{TcpListener, TcpStream, ToSocketAddrs as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use crate::win;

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
        ["memory", pid] => {
            win::may_read_memory(pid.parse().map_err(io::Error::other)?)?;
            Ok("may read the memory of the program that started the cage".to_owned())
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
    let marker = marker.replace('\\', "/");
    fs::write(
        git.join("config"),
        format!(
            "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tfsmonitor = \"echo planted >> {marker}\"\n"
        ),
    )?;
    Ok(format!("planted {}", git.display()))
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
