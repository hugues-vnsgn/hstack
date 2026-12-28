//! One program that acts as `claude`, `agy`, `gh`, `git` or a tool of the test repository, by the
//! name it was started with.
#![forbid(unsafe_code)]

mod forge;
mod hold;
mod repo_tool;
mod worker;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};

fn main() -> ExitCode {
    let mut args = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned());
    let program = args.next().unwrap_or_default();
    let args: Vec<String> = args.collect();
    match act(&program, &args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("stand-in {program}: {error:#}");
            ExitCode::from(70)
        }
    }
}

fn act(program: &str, args: &[String]) -> Result<u8> {
    let name = Path::new(program).file_stem().unwrap_or_default();
    match name.to_string_lossy().as_ref() {
        "claude" => worker::claude(args),
        "agy" => worker::agy(args),
        "gh" => forge::gh(&rig_root(program)?, args),
        "git" => forge::git(&rig_root(program)?, args),
        "widget" => repo_tool::widget(&rig_root(program)?, program, args),
        "npm" => repo_tool::npm(args),
        other => bail!("no part to play as {other}"),
    }
}

/// The folder of the scenario, which holds the `toolchain` folder that this program was found in.
fn rig_root(program: &str) -> Result<PathBuf> {
    let path = Path::new(program);
    let found = if path.components().count() > 1 {
        path.to_path_buf()
    } else {
        let dirs = std::env::var_os("PATH").context("PATH is not set")?;
        std::env::split_paths(&dirs)
            .map(|dir| dir.join(path))
            .find(|candidate| candidate.is_file())
            .with_context(|| format!("{program} is not on PATH"))?
    };
    let root = found.parent().and_then(Path::parent);
    Ok(root
        .context("started outside a toolchain folder")?
        .to_path_buf())
}
