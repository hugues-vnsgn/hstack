use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use crate::config::load_holdout_set;
use crate::engine::{EngineError, refused};
use crate::gates::CheckRoom;
use crate::git::{DepsCache, Mirror, copy_cache_dirs};
use crate::os::fs::{FsError, Readers, create_file};
use crate::pystr::{casefold, repr};
use crate::scratch::{Prefix, Scratch};
use crate::types::{
    CommitId, HoldoutCheck, HoldoutColor, HoldoutOutcome, HoldoutPin, HoldoutSet, HstackHome,
    RepoConfig, RunId, Slug, WorkItemSpec,
};

/// Runs a hidden test set on the base of a repo, alone and with each reference patch. Leaves no run
/// in the ledger.
///
/// `base_branch` is that of the repo config if it is `None`.
///
/// # Errors
///
/// If the set or the config is not usable, if another run holds the repo, and if the base cannot be
/// fetched.
pub fn check_holdout(
    home: &HstackHome,
    repo_id: &Slug,
    name: &Slug,
    base_branch: Option<&str>,
) -> Result<HoldoutCheck, EngineError> {
    let _ = (home, repo_id, name, base_branch);
    todo!("in Scratch::for_holdout_check, whose folder below runs/ goes away if it is empty")
}

/// Reads the hidden test sets of a spec and gives their hashes, which the run must keep.
///
/// # Errors
///
/// If one is missing or malformed.
pub(super) fn pin_sets(
    home: &HstackHome,
    spec: &WorkItemSpec,
) -> Result<Vec<HoldoutPin>, EngineError> {
    let pin = |name: &Slug| {
        let set = load_holdout_set(home, &spec.repo_id, name)?;
        Ok(HoldoutPin {
            name: set.name,
            sha256: set.sha256,
        })
    };
    spec.holdouts.iter().map(pin).collect()
}

/// Reads a hidden test set that the run has pinned.
///
/// # Errors
///
/// If it is not the one from the start of the run any more.
pub(super) fn load_pinned(
    home: &HstackHome,
    repo_id: &Slug,
    run_id: &RunId,
    pin: &HoldoutPin,
) -> Result<HoldoutSet, EngineError> {
    let set = load_holdout_set(home, repo_id, &pin.name)
        .or_else(|error| refused(format!("run {run_id} cannot reload its pinned {error}")))?;
    if set.sha256 != pin.sha256 {
        return refused(format!(
            "holdout set {} changed since run {run_id} pinned it (expected {}, got {})",
            repr(pin.name.as_str()),
            pin.sha256,
            set.sha256
        ));
    }
    Ok(set)
}

/// Where a hidden test set runs: a repo, the commit, and its dependencies.
#[derive(Debug, Clone, Copy)]
pub(super) struct HoldoutRoom<'a> {
    pub(super) home: &'a HstackHome,
    pub(super) repo: &'a RepoConfig,
    pub(super) mirror: &'a Mirror,
    pub(super) deps: Option<&'a DepsCache>,
    pub(super) commit: &'a CommitId,
    pub(super) scratch: &'a Scratch,
}

impl HoldoutRoom<'_> {
    /// Runs a set on the commit, with `patch` applied to it first if there is one.
    ///
    /// A patch that does not fit counts as [`HoldoutOutcome::Fail`].
    ///
    /// # Errors
    ///
    /// If the checkout or its cage cannot be made.
    pub(super) fn run(
        &self,
        set: &HoldoutSet,
        patch: Option<&[u8]>,
    ) -> Result<HoldoutOutcome, EngineError> {
        let repo = self.repo;
        // In the hStack home, which no command of the repo can read.
        let folder = self
            .scratch
            .recorded_folder(self.home.root(), Prefix::Holdout)?;
        let checkout = folder.path().join("checkout");
        let deps = self
            .deps
            .map(|deps| (deps, repo.setup.lockfiles.as_slice()));
        self.mirror.checkout(self.commit, &checkout, deps)?;
        if let Some(patch) = patch {
            let file = folder.path().join("change.patch");
            fs::write(&file, patch).map_err(|source| FsError::new(&file, source))?;
            if !self.mirror.git().apply_patch(&checkout, &file)? {
                return Ok(HoldoutOutcome::Fail);
            }
        }
        if !lay_over(&checkout, &set.files)? {
            return Ok(HoldoutOutcome::Shadowed);
        }
        let home = folder.path().join("tmp").join("home");
        copy_cache_dirs(self.deps, &repo.setup.cache_dirs, &home)?;
        let allow = &repo.verification.sandbox_allow;
        let room = CheckRoom::open(repo, folder.path(), allow, self.scratch)?;
        for command in &set.commands {
            if !room.run(command)?.end.is_success() {
                return Ok(HoldoutOutcome::Fail);
            }
        }
        Ok(HoldoutOutcome::Pass)
    }

    /// Runs a set on the commit alone and then with each of its reference patches.
    ///
    /// # Errors
    ///
    /// As [`HoldoutRoom::run`].
    pub(super) fn check_references(&self, set: &HoldoutSet) -> Result<HoldoutCheck, EngineError> {
        let color = |outcome| match outcome {
            HoldoutOutcome::Pass => HoldoutColor::Green,
            HoldoutOutcome::Fail | HoldoutOutcome::Shadowed => HoldoutColor::Red,
        };
        let base = self.run(set, None)?;
        let mut references = Vec::new();
        for (name, patch) in &set.references {
            // A patch cannot make room for a set whose path the base already has.
            let outcome = match base {
                HoldoutOutcome::Shadowed => HoldoutOutcome::Shadowed,
                HoldoutOutcome::Pass | HoldoutOutcome::Fail => self.run(set, Some(patch))?,
            };
            references.push((name.clone(), color(outcome)));
        }
        Ok(HoldoutCheck {
            base: color(base),
            references,
        })
    }
}

/// Puts the files of a set into a checkout. Says no if the commit has something where one of them
/// must go, also under a name in other letters or behind a link, so that no commit can stand in
/// for a hidden test.
fn lay_over(checkout: &Path, files: &[(String, Vec<u8>)]) -> Result<bool, EngineError> {
    for (path, data) in files {
        let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
        let mut folder = checkout.to_owned();
        for part in folders.split('/').filter(|part| !part.is_empty()) {
            let found = names_like(&folder, part)?;
            folder.push(part);
            if found.is_empty() {
                if !is_new(fs::create_dir(&folder).map_err(|source| FsError::new(&folder, source)))?
                {
                    return Ok(false);
                }
            } else if found.iter().any(|name| name != part) || !is_real_folder(&folder) {
                return Ok(false);
            }
        }
        if !names_like(&folder, name)?.is_empty()
            || !is_new(create_file(&folder.join(name), data, Readers::Everyone))?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The names in a folder that are this one but for the case of their letters.
fn names_like(folder: &Path, name: &str) -> Result<Vec<String>, FsError> {
    let failed = |source| FsError::new(folder, source);
    let wanted = casefold(name);
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).map_err(failed)? {
        let entry = entry.map_err(failed)?.file_name();
        let entry = entry.to_string_lossy();
        if casefold(&entry) == wanted {
            found.push(entry.into_owned());
        }
    }
    Ok(found)
}

fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|known| known.is_dir())
}

/// Whether a name was free. The disk can take two names for one that [`names_like`] tells apart.
fn is_new(made: Result<(), FsError>) -> Result<bool, FsError> {
    match made {
        Err(error) if error.source.kind() == ErrorKind::AlreadyExists => Ok(false),
        made => made.map(|()| true),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::os::testing::{ask_python, make_link};

    /// What a commit has already, and the files that a set puts beside it. A name that ends with
    /// `/` is a folder, and one with ` -> ` a link.
    const CASES: [(&[&str], &[&str]); 16] = [
        (&[], &["probe.sh"]),
        (&[], &["tests/deep/probe.sh", "tests/deep/other.sh"]),
        (&["tests/app.txt"], &["tests/probe.sh"]),
        (&["tests/deep/"], &["tests/deep/probe.sh"]),
        (&["tests/probe.sh"], &["tests/probe.sh"]),
        (&["tests/probe.sh"], &["tests/new.sh", "tests/probe.sh"]),
        (&["tests/PROBE.sh"], &["tests/probe.sh"]),
        (&["Tests/app.txt"], &["tests/probe.sh"]),
        (&["stra\u{df}e/app.txt"], &["strasse/probe.sh"]),
        (&["stra\u{df}e.sh"], &["STRASSE.sh"]),
        (&["tests"], &["tests/probe.sh"]),
        (&["tests/probe.sh/"], &["tests/probe.sh"]),
        (&["real/", "tests -> real"], &["tests/probe.sh"]),
        (&["tests -> nowhere"], &["tests/probe.sh"]),
        (&["probe.sh -> nowhere"], &["probe.sh"]),
        (&["probe.sh -> /outside"], &["probe.sh"]),
    ];

    #[test]
    fn nothing_in_a_commit_can_stand_in_for_a_hidden_test() {
        let folder = tempfile::tempdir().unwrap();
        let mut answers = Vec::new();
        for (number, (has, files)) in CASES.iter().enumerate() {
            let make = |by: &str| {
                let checkout = folder.path().join(format!("{by}-{number}"));
                fs::create_dir(&checkout).unwrap();
                for name in *has {
                    let (name, target) = match name.split_once(" -> ") {
                        Some((name, target)) => (name, Some(target)),
                        None => (*name, None),
                    };
                    let path = checkout.join(name);
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    if let Some(target) = target {
                        make_link(Path::new(target), &path);
                    } else if name.ends_with('/') {
                        fs::create_dir(path).unwrap();
                    } else {
                        fs::write(path, "of the commit").unwrap();
                    }
                }
                checkout
            };
            let _ = make("python");
            let files: Vec<_> = files
                .iter()
                .map(|name| ((*name).to_owned(), b"hidden".to_vec()))
                .collect();
            let checkout = make("rust");
            let fits = lay_over(&checkout, &files).unwrap();
            for (name, _) in &files {
                let is_hidden = fs::read(checkout.join(name)).is_ok_and(|text| text == b"hidden");
                assert!(!fits || is_hidden, "{name} in {number}");
            }
            answers.push(fits);
        }
        let expected = ask_python(
            "import json, sys
from pathlib import Path
from factory.engine import _overlay
folder, cases = json.loads(sys.argv[1])
print(json.dumps([_overlay(Path(folder, f'python-{number}'),
    tuple((name, b'hidden') for name in files)) for number, files in enumerate(cases)]))",
            &json!([folder.path(), CASES.map(|(_, files)| files)]),
        );
        assert_eq!(json!(answers), expected);
        let refused = answers.iter().filter(|fits| !**fits).count();
        assert_eq!((answers.len(), refused), (16, 12));
    }
}
