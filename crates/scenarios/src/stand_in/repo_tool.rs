//! The build tool of the test repository. It runs in `[setup]`, in Tier 1 and in the hidden tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::hold::hold_if_armed;

const APP: &str = "src/app.txt";

pub fn widget(root: &Path, program: &str, args: &[String]) -> Result<u8> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let step = args.first().copied().unwrap_or_default();
    let tmp = tmp_dir()?;
    if (root.join("keep/alone").exists() || root.join("toolchain/keep/alone").exists())
        && another_waits(root)
    {
        eprintln!("a step of the killed run still waits");
        return Ok(1);
    }
    hold_if_armed(root, step, &tmp)?;
    match args.as_slice() {
        ["install"] => install(),
        ["check", ..] => check(root, &tmp),
        ["build"] => {
            fs::write("built.txt", "built\n")?;
            Ok(0)
        }
        ["check-built"] if !Path::new("built.txt").is_file() => {
            eprintln!("nothing is built");
            Ok(1)
        }
        ["check-built"] => check(root, &tmp),
        ["lint"] => lint(root, &tmp),
        ["behind"] => {
            Command::new(program).arg("wait").spawn()?;
            Ok(0)
        }
        ["wait"] => Ok(0),
        ["format"] => format(),
        ["format-also", other] => {
            fs::write(other, "written by the formatter\n")?;
            format()
        }
        #[cfg(unix)]
        ["format-link", path] => {
            fs::remove_file(path)?;
            std::os::unix::fs::symlink("app.txt", path)?;
            format()
        }
        ["format-fails"] => {
            eprintln!("formatter: cannot parse {APP}");
            Ok(3)
        }
        ["expect", file] => expect(file),
        ["cannot-read", path] => Ok(u8::from(fs::read(path).is_ok())),
        ["env"] => env(),
        ["probe", path] => probe(path),
        _ => bail!("unknown arguments {args:?}"),
    }
}

/// A test command that names its failed test file, so that Tier 1 runs it a second time.
pub fn npm(args: &[String]) -> Result<u8> {
    if args != ["test"] {
        bail!("unknown arguments {args:?}");
    }
    let ran = tmp_dir()?.join("npm-test-ran");
    let first = !ran.exists();
    fs::write(&ran, "")?;
    let flaky = "tests/flaky.test.txt";
    let mood = fs::read_to_string(flaky).unwrap_or_default();
    if mood.starts_with("red") || (first && mood.starts_with("flaky")) {
        println!("test at {flaky}:1:1\n\u{2716} {flaky} failed");
        return Ok(1);
    }
    println!("all tests passed");
    Ok(0)
}

/// Look for the marker of a waiting step in the temporary folders of the commands.
fn another_waits(root: &Path) -> bool {
    fn marker_below(folder: &Path, depth: u8) -> bool {
        let Ok(entries) = fs::read_dir(folder) else {
            return false;
        };
        entries.flatten().any(|entry| {
            entry.file_name() == "held" || (depth > 0 && marker_below(&entry.path(), depth - 1))
        })
    }
    marker_below(&root.join("tmp"), 3)
}

fn tmp_dir() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("TMPDIR").context("TMPDIR is not set")?,
    ))
}

fn install() -> Result<u8> {
    if Path::new("install-fails").exists() {
        println!("fetching packages");
        eprintln!("registry is down");
        return Ok(7);
    }
    fs::create_dir_all("node_modules/dep")?;
    fs::write("node_modules/dep/index.txt", "ok\n")?;
    if let Some(tool_home) = std::env::var_os("TOOL_HOME") {
        fs::create_dir_all(&tool_home)?;
        fs::write(Path::new(&tool_home).join("marker"), "cached\n")?;
    }
    Ok(0)
}

fn check(root: &Path, tmp: &Path) -> Result<u8> {
    if !Path::new("node_modules/dep/index.txt").is_file() {
        eprintln!("the installed packages are missing");
        return Ok(1);
    }
    if let Some(tool_home) = std::env::var_os("TOOL_HOME") {
        let marker = Path::new(&tool_home).join("marker");
        if fs::read_to_string(&marker).unwrap_or_default() != "cached\n" {
            eprintln!("the tool cache is missing or was changed");
            return Ok(1);
        }
        fs::write(marker, "used\n")?;
    }
    let text = fs::read_to_string(APP)?;
    if text == "hello\n" || text.starts_with("BROKEN base") {
        hold_if_armed(root, "check-base", tmp)?;
    }
    if text.contains("BROKEN") {
        println!("checked 1 file");
        eprintln!("{APP} is BROKEN: {}", text.trim());
        return Ok(1);
    }
    println!("check ok");
    Ok(0)
}

fn lint(root: &Path, tmp: &Path) -> Result<u8> {
    let text = fs::read_to_string(APP)?;
    if text == "hello\n" {
        hold_if_armed(root, "lint-base", tmp)?;
    }
    if text.lines().any(|line| line.ends_with(' ')) {
        eprintln!("{APP}: trailing space");
        return Ok(1);
    }
    Ok(0)
}

fn format() -> Result<u8> {
    let text = fs::read_to_string(APP)?;
    let clean: Vec<&str> = text.lines().map(str::trim_end).collect();
    fs::write(APP, format!("{}\n", clean.join("\n")))?;
    Ok(0)
}

/// Compare the greeting with a file of the hidden test set.
fn expect(file: &str) -> Result<u8> {
    if fs::exists("hidden-tests-ran")? {
        eprintln!("this checkout was used before");
        return Ok(1);
    }
    fs::write("hidden-tests-ran", "")?;
    if fs::read_to_string(file)? == fs::read_to_string(APP)? {
        return Ok(0);
    }
    eprintln!("HIDDEN-TEST-OUTPUT: {APP} differs from {file}");
    Ok(1)
}

fn env() -> Result<u8> {
    let mut all: Vec<String> = std::env::vars()
        .filter(|(name, _)| !crate::worker::added_by_the_system(name))
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    all.sort();
    println!("{}", all.join("\n"));
    Ok(1)
}

fn probe(path: &str) -> Result<u8> {
    let read = match fs::read(path) {
        Ok(_) => "allowed",
        Err(_) => "denied",
    };
    println!("read of {path}: {read}");
    let socket = std::net::TcpListener::bind(("127.0.0.1", 0));
    let say = |what: &str, done: bool| {
        println!("{what}: {}", if done { "allowed" } else { "denied" });
    };
    say("listen on localhost", socket.is_ok());
    let shared = PathBuf::from(format!(
        "/private/tmp/hstack-stand-in-{}",
        std::process::id()
    ));
    say("write to /private/tmp", fs::write(&shared, "").is_ok());
    if shared.exists() {
        fs::remove_file(shared)?;
    }
    say(
        "run ps",
        // Without arguments, `ps` can find nothing in a session without a terminal, and then fails.
        Command::new("/bin/ps")
            .args(["-p", "1"])
            .output()
            .is_ok_and(|ps| ps.status.success()),
    );
    #[cfg(unix)]
    {
        // A whole path would be too long for a socket.
        std::env::set_current_dir(tmp_dir()?)?;
        let socket =
            std::os::unix::net::UnixListener::bind(format!("socket-{}", std::process::id()));
        say("socket in TMPDIR", socket.is_ok());
    }
    Ok(1)
}
