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

const USAGE: &str = "trial run --git FILE --node FILE [--claude FILE] --out FILE [--allow-administrator]\n\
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
    let out = options.out.context(USAGE)?;
    let administrator = win::is_administrator()?;
    ensure!(
        !administrator || options.allow_administrator,
        "this user is an administrator, so the result would not answer the question"
    );

    let lab = lab::Lab::new(&git, &node, options.claude.as_deref())?;
    let facts = facts(administrator, &git, &node);
    let cages: Vec<&str> = ["no cage", "appcontainer", "restricted"].to_vec();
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

fn facts(administrator: bool, git: &Path, node: &Path) -> Vec<String> {
    let mut facts = vec![
        format!("Processor: {}", std::env::consts::ARCH),
        if administrator {
            "**This ran as an administrator, so it does not answer the question.**".to_owned()
        } else {
            "This ran as a standard user, not an administrator.".to_owned()
        },
        format!("Desktop: `{}`", win::desktop()),
    ];
    for path in [
        Path::new(r"C:\"),
        Path::new(r"C:\Users"),
        Path::new(r"\\.\NUL"),
        git,
        node,
    ] {
        facts.push(match win::access_of(path) {
            Ok(access) => format!("Access of `{}`: `{access}`", path.display()),
            Err(error) => format!("Access of `{}`: not read, {error}", path.display()),
        });
    }
    facts
}
