//! A throwaway trial: what can the factory protect on Windows without admin rights?

mod act;
mod lab;
mod probes;
mod report;
mod win;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail, ensure};

const USAGE: &str = "trial run --git FILE --node FILE --addon FILE [--claude FILE] --out FILE [--allow-administrator]\n\
                     trial act ACTION...";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((first, rest)) if first == "act" => act::main(rest),
        Some((first, rest)) if first == "run" => match run(rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("trial: {error:#}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

#[derive(Default)]
struct Options {
    git: Option<PathBuf>,
    node: Option<PathBuf>,
    addon: Option<PathBuf>,
    claude: Option<PathBuf>,
    out: Option<PathBuf>,
    allow_administrator: bool,
}

fn parse(args: &[String]) -> Result<Options> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(name) = args.next() {
        let mut file = || args.next().map(PathBuf::from).context(USAGE);
        match name.as_str() {
            "--git" => options.git = Some(file()?),
            "--node" => options.node = Some(file()?),
            "--addon" => options.addon = Some(file()?),
            "--claude" => options.claude = Some(file()?),
            "--out" => options.out = Some(file()?),
            "--allow-administrator" => options.allow_administrator = true,
            _ => bail!("unknown option {name}\n{USAGE}"),
        }
    }
    Ok(options)
}

fn run(args: &[String]) -> Result<()> {
    let options = parse(args)?;
    let git = options.git.context(USAGE)?;
    let node = options.node.context(USAGE)?;
    let addon = options.addon.context(USAGE)?;
    let out = options.out.context(USAGE)?;
    let administrator = win::is_administrator()?;
    ensure!(
        !administrator || options.allow_administrator,
        "this user is an administrator, so the result would not answer the question"
    );

    let lab = lab::Lab::new(&git, &node, &addon, options.claude.as_deref())?;
    let facts = facts(&lab, administrator);
    let cages = lab::NAMES;
    let result = probes::run(&lab, |rows| {
        fs::write(&out, report::render(&facts, &cages, rows, &[])).context("writing the table")
    });
    // The access entries go back even when a probe ended the run.
    let closing = lab.take_back();
    let table = report::render(&facts, &cages, &result?, &closing);
    fs::write(&out, &table).context("writing the table")?;
    println!("{table}");
    Ok(())
}

fn facts(lab: &lab::Lab, administrator: bool) -> Vec<String> {
    let mut facts = vec![
        format!("Processor: {}", std::env::consts::ARCH),
        if administrator {
            "**This ran as an administrator, so it does not answer the question.**".to_owned()
        } else {
            "This ran as a standard user, not an administrator.".to_owned()
        },
        format!("Desktop: `{}`", win::desktop()),
        format!(
            "Access of this process at its start: `{}`",
            lab.access_before
        ),
        format!(
            "Access of this process afterwards: `{}`",
            win::access_of_this_process().unwrap_or_else(|error| error.to_string())
        ),
    ];
    for path in [
        Path::new(r"C:\"),
        Path::new(r"C:\Users"),
        Path::new(r"\\.\NUL"),
        &lab.git,
        &lab.installed_node,
        &lab.hidden.join("secret.txt"),
        &lab.ssh_file,
    ] {
        facts.push(match win::access_of(path) {
            Ok(access) => format!("Access of `{}`: `{access}`", path.display()),
            Err(error) => format!("Access of `{}`: not read, {error}", path.display()),
        });
    }
    facts
}
