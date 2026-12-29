//! The login of `claude`, which carries the plan of a scenario.
//!
//! On macOS the real one is in the password store. There `.claude.json` stands for it, because a
//! caged worker may read that file. Elsewhere it is a file, and a worker must get it without the
//! part that renews it.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

/// A worker then works in a home folder of its own, with a copy of the login.
pub const IN_A_FILE: bool = !cfg!(target_os = "macos");
const PART: &str = "claudeAiOauth";
const RENEWAL: &str = "refreshToken";

/// Who asks for the login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    User,
    Worker,
}

fn place(home: &Path) -> PathBuf {
    home.join(if IN_A_FILE {
        ".claude/.credentials.json"
    } else {
        ".claude.json"
    })
}

/// Log the user in, with this plan.
pub fn write(home: &Path, plan: &Value) -> Result<()> {
    let path = place(home);
    let mut login = plan.clone();
    if IN_A_FILE {
        login[RENEWAL] = json!("what renews the login");
        login = json!({PART: login});
    }
    fs::create_dir_all(path.parent().context("a login lies in a folder")?)?;
    fs::write(&path, login.to_string()).with_context(|| format!("cannot write {}", path.display()))
}

/// The plan, for a `claude` with this home folder.
pub fn read(home: &Path, reader: Reader) -> Result<Value> {
    let path = place(home);
    let text = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
    let mut login: Value = serde_json::from_slice(&text)?;
    if IN_A_FILE {
        login = login[PART].take();
        let can_renew = login[RENEWAL].is_string();
        ensure!(
            can_renew == (reader == Reader::User),
            "the login of the {reader:?} is wrong, because it can{} be renewed",
            if can_renew { "" } else { "not" }
        );
    }
    Ok(login)
}
