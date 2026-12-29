//! A step that waits, so that a scenario can kill the control plane in the middle of it.

use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::Result;

const LIMIT: Duration = Duration::from_secs(600);

/// Say in `folder` that this process waits, and wait for as long as `keep` exists.
pub fn hold(folder: &Path, keep: Option<&Path>) -> Result<()> {
    let marker = folder.join("held");
    let part = folder.join("held.part");
    std::fs::write(&part, std::process::id().to_string())?;
    std::fs::rename(&part, &marker)?;
    let started = Instant::now();
    while keep.unwrap_or(&marker).exists() && started.elapsed() < LIMIT {
        sleep(Duration::from_millis(10));
    }
    if keep.is_some() {
        std::fs::remove_file(&marker)?;
    }
    Ok(())
}

/// Wait if the scenario armed `step`.
pub fn hold_if_armed(root: &Path, step: &str, folder: &Path) -> Result<()> {
    let armed =
        root.join("hold").join(step).exists() || root.join("toolchain/hold").join(step).exists();
    if !armed {
        return Ok(());
    }
    let keep = if root.join("keep").join(step).exists() {
        root.join("keep").join(step)
    } else {
        root.join("toolchain/keep").join(step)
    };
    hold(folder, Some(&keep))?;
    Ok(())
}
