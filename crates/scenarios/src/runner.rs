//! Runs the scenarios side by side and compares each with its golden answer.

use std::collections::BTreeSet;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::compare::{differences, render};
use crate::snapshot;
use crate::world::{Program, World};

const SHOWN_DIFFERENCES: usize = 12;

/// One story, and the name of its golden answer.
#[derive(Debug, Clone, Copy)]
pub struct Scenario {
    pub name: &'static str,
    pub play: fn(&mut World) -> Result<()>,
}

struct Settings {
    program: Program,
    golden: PathBuf,
    bless: bool,
    keep: bool,
    folder: PathBuf,
}

/// Run the scenarios that the command line selects.
pub fn run(scenarios: &[Scenario], stand_in: &str, golden: &Path) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let filters: Vec<&String> = args.iter().filter(|arg| !arg.starts_with('-')).collect();
    let chosen: Vec<&Scenario> = scenarios
        .iter()
        .filter(|one| filters.is_empty() || filters.iter().any(|part| one.name.contains(*part)))
        .collect();
    if args.iter().any(|arg| arg == "--list") {
        chosen.iter().for_each(|one| println!("{}: test", one.name));
        return ExitCode::SUCCESS;
    }
    let Some(hstack) = std::env::var_os("HSTACK_BIN") else {
        if std::env::var("HSTACK_CAGE_MUST_WORK").ok().as_deref() == Some("1") {
            eprintln!(
                "HSTACK_CAGE_MUST_WORK=1: scenarios: {} not run, because HSTACK_BIN names no program",
                chosen.len()
            );
            return ExitCode::FAILURE;
        }
        println!(
            "scenarios: {} skipped, because HSTACK_BIN names no program",
            chosen.len()
        );
        return ExitCode::SUCCESS;
    };
    match run_all(&chosen, hstack.into(), stand_in, golden) {
        Ok(0) if filters.is_empty() => match unused(scenarios, golden) {
            Ok(names) if names.is_empty() => ExitCode::SUCCESS,
            Ok(names) => {
                eprintln!("golden answers that no scenario uses: {}", names.join(", "));
                ExitCode::FAILURE
            }
            Err(error) => report(&error),
        },
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(error) => report(&error),
    }
}

fn report(error: &anyhow::Error) -> ExitCode {
    eprintln!("scenarios: {error:#}");
    ExitCode::FAILURE
}

fn unused(scenarios: &[Scenario], golden: &Path) -> Result<Vec<String>> {
    let known: BTreeSet<String> = scenarios
        .iter()
        .flat_map(|one| {
            [
                format!("{}.json", one.name),
                format!("{}.linux.json", one.name),
            ]
        })
        .collect();
    let mut found = Vec::new();
    for entry in fs::read_dir(golden)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if !known.contains(&name) {
            found.push(name);
        }
    }
    Ok(found)
}

fn run_all(chosen: &[&Scenario], hstack: PathBuf, stand_in: &str, golden: &Path) -> Result<usize> {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| value == "1");
    let jobs = match std::env::var("HSTACK_SCENARIO_JOBS") {
        Ok(jobs) => jobs
            .parse()
            .context("HSTACK_SCENARIO_JOBS is not a number")?,
        Err(_) => std::thread::available_parallelism().map_or(1, |cores| cores.get().div_ceil(2)),
    };
    let base = if cfg!(target_os = "linux") {
        PathBuf::from("/var/tmp")
    } else {
        std::env::temp_dir()
    };
    let temp = base.canonicalize()?;
    let settings = Settings {
        program: Program {
            hstack: hstack
                .canonicalize()
                .with_context(|| format!("HSTACK_BIN {hstack:?}"))?,
            stand_in: PathBuf::from(stand_in),
            git: find_git()?,
        },
        golden: golden.to_path_buf(),
        bless: set("HSTACK_BLESS"),
        keep: set("HSTACK_KEEP"),
        folder: temp.join(format!("hstack-scenarios-{}", std::process::id())),
    };
    let started = Instant::now();
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| {
                while let Some(one) = chosen.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let begun = Instant::now();
                    let problem = play(one, &settings).err();
                    let verdict = if problem.is_some() { "FAILED" } else { "ok" };
                    let seconds = begun.elapsed().as_secs_f64();
                    println!("scenario {} ... {verdict} ({seconds:.1} s)", one.name);
                    if let (Some(problem), Ok(mut failed)) = (problem, failed.lock()) {
                        failed.push(format!("---- {} ----\n{problem:#}\n", one.name));
                    }
                }
            });
        }
    });
    if !settings.keep {
        // Each scenario removed its own folder, so this one is empty.
        let _ = fs::remove_dir(&settings.folder);
    }
    let failed = failed.into_inner().unwrap_or_default();
    failed.iter().for_each(|text| eprintln!("\n{text}"));
    println!(
        "scenarios: {} passed, {} failed in {:.1} s against {}",
        chosen.len() - failed.len(),
        failed.len(),
        started.elapsed().as_secs_f64(),
        settings.program.hstack.display()
    );
    Ok(failed.len())
}

fn find_git() -> Result<PathBuf> {
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    let path = std::env::var_os("PATH").context("PATH is not set")?;
    let found = std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|git| git.is_file());
    found.context("git is not on PATH")
}

fn play(one: &Scenario, settings: &Settings) -> Result<()> {
    let folder = settings.folder.join(one.name);
    let played = catch_unwind(AssertUnwindSafe(|| -> Result<Value> {
        let mut world = World::new(&settings.program, folder.clone())?;
        (one.play)(&mut world)?;
        snapshot::take(&mut world)
    }));
    if !settings.keep && folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    let mut got = match played {
        Ok(got) => got?,
        Err(_) => bail!("the scenario panicked"),
    };
    let name = format!("{}.json", one.name);
    let linux = format!("{}.linux.json", one.name);
    let path = if cfg!(target_os = "linux") && settings.golden.join(&linux).is_file() {
        settings.golden.join(linux)
    } else {
        settings.golden.join(name)
    };
    if settings.bless {
        // The order of the keys depends on the features that the build gives `serde_json`.
        got.sort_all_objects();
        return Ok(fs::write(path, render(&got, 0) + "\n")?);
    }
    let text = fs::read(&path).with_context(|| format!("no golden answer {}", path.display()))?;
    let found = differences(&serde_json::from_slice(&text)?, &got);
    if found.is_empty() {
        return Ok(());
    }
    let shown = found
        .iter()
        .take(SHOWN_DIFFERENCES)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    bail!(
        "{} differences from the golden answer\n{shown}",
        found.len()
    )
}
