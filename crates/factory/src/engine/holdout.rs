use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::config::{load_holdout_set, resolve_repo_config};
use crate::engine::{EngineError, refused};
use crate::forge::{parse_github_repo, read_token};
use crate::gates::CheckRoom;
use crate::git::{DepsCache, ForgeRemote, Git, Mirror, copy_cache_dirs};
use crate::os::fs::{FsError, Readers, create_file};
use crate::pystr::{casefold, repr};
use crate::scratch::{Prefix, Scratch};
use crate::store::RepoLock;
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
    let repo = resolve_repo_config(repo_id, home)?;
    let _lock = RepoLock::acquire(home, repo_id)?;
    // Declared before the scratch so that it drops after it, while the lock still holds.
    let _cleanup = RemoveIfEmpty(home.runs().join(format!(".check-holdout-{repo_id}")));
    let scratch = Scratch::for_holdout_check(home, repo_id);
    let _ = scratch.clear_earlier();
    let holdout = load_holdout_set(home, repo_id, name)?;
    let remote = base_remote(&repo)?;
    let branch = base_branch.unwrap_or(&repo.default_base_branch);
    let (mirror, base) = Mirror::fetch_base(home, &repo, branch, &remote)?;
    let deps = mirror.deps_cache(
        &base,
        &repo.setup,
        repo.budgets.max_worker_timeout(),
        &scratch,
    )?;
    let room = HoldoutRoom {
        home,
        repo: &repo,
        mirror: &mirror,
        deps: deps.as_ref(),
        commit: &base,
        scratch: &scratch,
    };
    room.check_references(&holdout)
}

/// The folder below `runs/` of a check goes away when nothing is left in it, as in 0.3.1.
struct RemoveIfEmpty(PathBuf);

impl Drop for RemoveIfEmpty {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

fn base_remote(repo: &RepoConfig) -> Result<ForgeRemote, EngineError> {
    let origin_url = Git::new(&repo.toolchain_path).origin_url(&repo.repo_path)?;
    let owner_repo = parse_github_repo(&origin_url)?;
    let token = read_token(&repo.forge_account, &repo.toolchain_path)?;
    Ok(ForgeRemote {
        url: owner_repo.https_url(),
        token,
    })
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
    use std::fs;
    use std::path::PathBuf;

    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::config::resolve_repo_config;
    use crate::git::testing::{commit_all, git, write};
    use crate::os::fs::resolve;
    use crate::os::testing::{ask_python, has_cage, make_link, write_program};
    use crate::store::StoreError;

    const WANTS: &str = "grep -qx \"hello world\" src/app.txt\n";
    const TOKEN: &str = "opaque_holdout_token_9876543210";

    struct Site {
        _folder: TempDir,
        root: PathBuf,
        home: HstackHome,
        origin: PathBuf,
        upstream: PathBuf,
        toolchain: PathBuf,
    }

    impl Site {
        fn new() -> Self {
            let own = std::env::current_exe().unwrap();
            let target = own.ancestors().nth(3).expect("cargo has a target folder");
            let folder = tempfile::Builder::new()
                .prefix("holdout-test-")
                .tempdir_in(target)
                .unwrap();
            let root = resolve(folder.path());
            let origin = root.join("origin.git");
            let upstream = root.join("upstream");
            let owner = root.join("owner");
            let toolchain = root.join("toolchain");
            fs::create_dir_all(&toolchain).unwrap();
            write_program(
                &toolchain.join("gh"),
                &format!(
                    "#!/bin/sh\n\
                     if [ \"$1\" = \"auth\" ] && [ \"$2\" = \"token\" ]; then printf '%s\\n' '{TOKEN}'; exit 0; fi\n\
                     exit 9\n"
                ),
            );
            let home = HstackHome::new(root.join("hstack-home"));
            fs::create_dir_all(home.repo_configs()).unwrap();
            let site = Self {
                _folder: folder,
                root: root.clone(),
                home,
                origin: origin.clone(),
                upstream: upstream.clone(),
                toolchain,
            };
            git(
                &root,
                &[
                    "init",
                    "-q",
                    "--bare",
                    "-b",
                    "main",
                    &origin.to_string_lossy(),
                ],
            );
            git(
                &root,
                &["init", "-q", "-b", "main", &upstream.to_string_lossy()],
            );
            write(&upstream, "src/app.txt", "hello\n");
            commit_all(&upstream, "base");
            git(
                &origin,
                &[
                    "fetch",
                    "-q",
                    &upstream.to_string_lossy(),
                    "+HEAD:refs/heads/main",
                ],
            );
            git(
                &root,
                &[
                    "clone",
                    "-q",
                    &origin.to_string_lossy(),
                    &owner.to_string_lossy(),
                ],
            );
            git(
                &owner,
                &[
                    "remote",
                    "set-url",
                    "origin",
                    "https://github.com/acme/widgets.git",
                ],
            );
            site.write_config("main");
            let repo = resolve_repo_config(&widgets(), &site.home).unwrap();
            Mirror::ensure(&site.home, &repo).unwrap();
            let mirror = site.home.mirror(&widgets());
            let instead = format!("url.{}.insteadOf", origin.display());
            git(
                &mirror,
                &["config", &instead, "https://github.com/acme/widgets.git"],
            );
            site
        }

        fn widgets() -> Slug {
            "widgets".parse().unwrap()
        }

        fn write_config(&self, default_base: &str) {
            let path = self.home.repo_config(&Self::widgets());
            let text = format!(
                "repo_id = \"widgets\"\n\
                 repo_path = \"{}\"\n\
                 default_base_branch = \"{default_base}\"\n\
                 forge_account = \"octo\"\n\
                 toolchain_path = \"{}\"\n\
                 \n[drivers]\n\
                 builder_driver = \"claude\"\n\
                 builder_model = \"claude-opus-5-6\"\n\
                 builder_effort = \"high\"\n\
                 verifier_driver = \"agy\"\n\
                 verifier_model = \"gemini-4-neon\"\n\
                 verifier_effort = \"high\"\n\
                 \n[budgets]\n\
                 max_fix_rounds = 2\n\
                 max_builder_turns = 30\n\
                 max_builder_budget_usd = 5.0\n\
                 max_worker_timeout_s = 120\n\
                 \n[setup]\n\
                 deps_cache_dir = \"{}\"\n\
                 lockfiles = []\n\
                 install_commands = []\n\
                 \n[verification]\n\
                 tier1_commands = [[\"true\"]]\n\
                 protected_paths = []\n\
                 protected_existing_paths = []\n\
                 protected_package_json_keys = []\n\
                 sandbox_allow = []\n",
                self.root.join("owner").display(),
                self.toolchain.display(),
                self.home.root().join("deps-cache").display(),
            );
            fs::write(path, text).unwrap();
        }

        fn set_default_base(&mut self, branch: &str) {
            self.write_config(branch);
        }

        fn add_set(&self, name: &str, script: &str, patches: &[&str]) {
            let slug: Slug = name.parse().unwrap();
            let set = self.home.holdout_set(&Self::widgets(), &slug);
            fs::create_dir_all(set.join("files/tests/hidden")).unwrap();
            write(
                &set,
                "holdout.toml",
                "files = [\"tests/hidden/greeting.txt\"]\n\
                 commands = [[\"sh\", \"tests/hidden/greeting.txt\"]]\n",
            );
            write(&set, "files/tests/hidden/greeting.txt", script);
            for (at, patch) in patches.iter().enumerate() {
                let name = if at == 0 {
                    "reference.patch".to_owned()
                } else {
                    format!("reference-{}.patch", at + 1)
                };
                write(&set, &name, patch);
            }
        }

        fn check(&self, name: &str) -> Result<HoldoutCheck, EngineError> {
            check_holdout(&self.home, &Self::widgets(), &name.parse().unwrap(), None)
        }
    }

    fn widgets() -> Slug {
        "widgets".parse().unwrap()
    }

    fn greeting_patch(text: &str) -> String {
        format!("--- a/src/app.txt\n+++ b/src/app.txt\n@@ -1 +1 @@\n-hello\n+{text}\n")
    }

    #[test]
    fn check_holdout_prints_each_result_and_leaves_nothing_behind() {
        if !has_cage() {
            return;
        }
        let site = Site::new();
        let right = greeting_patch("hello world");
        site.add_set("right", WANTS, &[&right]);
        let check = site.check("right").unwrap();
        assert_eq!(check.base, HoldoutColor::Red);
        assert_eq!(
            check.references,
            [("reference".to_owned(), HoldoutColor::Green)]
        );
        assert!(check.passed());
        assert!(!site.home.ledger().exists());
        assert!(!site.home.runs().join(".check-holdout-widgets").exists());
        let copies: Vec<_> = fs::read_dir(site.home.root())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("hstack-holdout-"))
            .collect();
        assert!(copies.is_empty(), "{copies:?}");

        site.add_set("unproven", WANTS, &[]);
        let check = site.check("unproven").unwrap();
        assert_eq!(check.base, HoldoutColor::Red);
        assert!(check.references.is_empty());
        assert!(!check.passed());

        site.add_set("always", "true\n", &[&right]);
        let check = site.check("always").unwrap();
        assert_eq!(check.base, HoldoutColor::Green);
        assert!(!check.passed());
    }

    #[test]
    fn check_holdout_fetches_the_configured_base_branch_or_the_one_it_is_told() {
        if !has_cage() {
            return;
        }
        let mut site = Site::new();
        let right = greeting_patch("hello world");
        site.add_set("right", WANTS, &[&right]);
        git(&site.upstream, &["checkout", "-q", "-b", "release"]);
        write(&site.upstream, "src/app.txt", "hello world\n");
        commit_all(&site.upstream, "release greets the world");
        git(
            &site.origin,
            &[
                "fetch",
                "-q",
                &site.upstream.to_string_lossy(),
                "+HEAD:refs/heads/release",
            ],
        );
        git(&site.upstream, &["checkout", "-q", "main"]);
        site.set_default_base("release");
        let check = site.check("right").unwrap();
        assert_eq!(check.base, HoldoutColor::Green);
        assert!(!check.passed());
        let check = check_holdout(
            &site.home,
            &widgets(),
            &"right".parse().unwrap(),
            Some("main"),
        )
        .unwrap();
        assert_eq!(check.base, HoldoutColor::Red);
        assert!(check.passed());
        let error =
            check_holdout(&site.home, &widgets(), &"right".parse().unwrap(), Some("")).unwrap_err();
        assert_eq!(error.to_string(), "invalid branch name ''");
    }

    #[test]
    fn check_holdout_is_refused_while_a_run_works_in_the_repo() {
        let site = Site::new();
        let right = greeting_patch("hello world");
        site.add_set("right", WANTS, &[&right]);
        let lock = RepoLock::acquire(&site.home, &widgets()).unwrap();
        let error = site.check("right").unwrap_err();
        assert!(matches!(
            error,
            EngineError::Store(StoreError::Locked { .. })
        ));
        assert!(
            error
                .to_string()
                .contains("repo widgets is locked by another run"),
            "{error}"
        );
        drop(lock);
        if has_cage() {
            assert!(site.check("right").unwrap().passed());
        }
    }

    #[test]
    fn check_holdout_removes_what_a_killed_check_left_and_its_own_folder() {
        if !has_cage() {
            return;
        }
        let site = Site::new();
        let right = greeting_patch("hello world");
        site.add_set("right", WANTS, &[&right]);
        let scratch = Scratch::for_holdout_check(&site.home, &widgets());
        let folder = scratch
            .recorded_folder(site.home.root(), Prefix::Holdout)
            .unwrap();
        let old = folder.path().to_owned();
        std::mem::forget(folder);
        std::mem::forget(scratch);
        assert!(old.exists());
        assert!(site.check("right").unwrap().passed());
        assert!(!old.exists());
        assert!(!site.home.runs().join(".check-holdout-widgets").exists());
        let error = site.check("missing").unwrap_err();
        assert!(
            error.to_string().contains("holdout set 'missing'"),
            "{error}"
        );
        assert!(!site.home.runs().join(".check-holdout-widgets").exists());
    }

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
