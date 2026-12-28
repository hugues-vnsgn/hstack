use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use sha2::{Digest, Sha256};

use crate::git::call::{args, tail};
use crate::git::{GitError, Mirror, check_free, create_folder, is_folder, refused};
use crate::os::fs::{FsError, copy_folder, resolve};
use crate::os::lock::FileLock;
use crate::os::process::{
    ChildRecord, Command, Env, ProcessError, SystemTools, Until, run, search_path,
};
use crate::pystr::repr;
use crate::scratch::{Prefix, Scratch};
use crate::text::json::dump;
use crate::types::{Argv, CommitId, Ended, SetupConfig};

/// The file that is there only in a cache entry that is complete.
pub(super) const READY: &str = ".ready";

/// Held while an entry gets its name, so that the first of two programs wins.
const PROMOTE_LOCK: &str = ".promote.lock";

/// The download cache of `npm`, which all entries of a repo share.
const NPM_CACHE: &str = "_npm-cache";

/// Holds the `cache_dirs` of an entry.
const CACHED_HOME: &str = "_home";

/// A lockfile with such a name has a `node_modules` beside it once its install has run.
const NODE_LOCKFILES: [&str; 6] = [
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
    "bun.lockb",
];

/// The installed dependencies of a commit, ready to copy into each checkout.
///
/// Its folder is named after a hash of the lockfiles and of everything else that decides what the
/// install commands do. So two runs with the same lockfiles share it, and so do both programs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepsCache {
    pub(super) folder: PathBuf,
}

impl DepsCache {
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Whether all of it is there. A stop leaves no half entry with this mark.
    fn is_ready(&self) -> bool {
        self.folder.join(READY).is_file() && !self.folder.is_symlink()
    }

    /// The owner may have deleted an entry since a run found it.
    pub(super) fn check_ready(&self) -> Result<(), GitError> {
        if self.is_ready() {
            return Ok(());
        }
        let folder = self.folder.display();
        refused(format!("deps cache {folder} has no {READY} marker"))
    }

    /// Where a `node_modules` lies in it.
    pub(super) fn modules(&self, name: &Path) -> Result<PathBuf, GitError> {
        let path = self.folder.join(name);
        if is_folder(&path) {
            return Ok(path);
        }
        let folder = self.folder.display();
        refused(format!("deps cache {folder} has no {}", name.display()))
    }

    /// Gives a finished entry its name, unless there is a ready one. An entry that is not ready
    /// goes to `stale`.
    fn promote(&self, finished: &Path, stale: &Path) -> Result<(), GitError> {
        let _lock = FileLock::wait(&self.folder.with_file_name(PROMOTE_LOCK))?;
        if self.is_ready() {
            return Ok(());
        }
        if fs::symlink_metadata(&self.folder).is_ok() {
            rename(&self.folder, stale)?;
        }
        fs::rename(finished, &self.folder).or_else(|error| {
            let folder = self.folder.display();
            let error = FsError::new(finished, error);
            let to = repr(&self.folder.to_string_lossy());
            refused(format!(
                "cannot promote deps cache {folder}: {error} -> {to}"
            ))
        })
    }
}

impl Mirror {
    /// Runs the install commands on a commit, unless their result is there already.
    ///
    /// They run without a cage, because they need the network, in a fresh checkout and with an
    /// empty home folder of their own. `timeout` counts for each command. If another hStack does
    /// the same work, the first result stays.
    ///
    /// Gives `None` if `setup` has no install command.
    ///
    /// # Errors
    ///
    /// If a lockfile is missing at that commit, if a command fails or takes too long, and if it
    /// does not leave each folder that `setup` names.
    pub fn deps_cache(
        &self,
        base: &CommitId,
        setup: &SetupConfig,
        timeout: Duration,
        scratch: &Scratch,
    ) -> Result<Option<DepsCache>, GitError> {
        if setup.install_commands.is_empty() {
            return Ok(None);
        }
        if setup.lockfiles.is_empty() {
            return refused("setup.install_commands requires at least one lockfile");
        }
        let key = self.deps_key(base, setup)?;
        let root = &setup.deps_cache_dir;
        let cache = DepsCache {
            folder: root.join(&key),
        };
        if cache.is_ready() {
            return Ok(Some(cache));
        }
        create_folder(root)?;
        let work = scratch.recorded_folder(root, Prefix::CacheEntry)?;
        let [checkout, home, tmp, entry, stale] =
            ["src", "home", "tmp", "staging", "stale"].map(|name| work.path().join(name));
        self.checkout_alone(base, &checkout)?;
        let npm_cache = root.join(NPM_CACHE);
        for folder in [&home, &tmp, &npm_cache] {
            create_folder(folder)?;
        }
        let env = self.install_env(setup, &home, &tmp, &npm_cache)?;
        for command in &setup.install_commands {
            install(command, base, &checkout, &env, timeout, scratch)?;
        }
        create_folder(&entry)?;
        for modules in node_modules_of(&setup.lockfiles) {
            let made = checkout.join(&modules);
            if !made.is_dir() {
                let modules = modules.display();
                return refused(format!("install_commands produced no {modules}"));
            }
            copy_tree(&made, &entry.join(modules))?;
        }
        for name in &setup.cache_dirs {
            let made = home.join(name);
            if !is_folder(&made) {
                return refused(format!("install_commands produced no $HOME/{name}"));
            }
            let cached_home = entry.join(CACHED_HOME);
            create_folder(&cached_home)?;
            rename(&made, &cached_home.join(name))?;
        }
        let ready = entry.join(READY);
        let text = dump(&json!({"key": key, "base_sha": base}));
        fs::write(&ready, format!("{text}\n")).map_err(|source| FsError::new(&ready, source))?;
        cache.promote(&entry, &stale)?;
        Ok(Some(cache))
    }

    /// Names the entry after all that decides what the install commands do.
    pub(super) fn deps_key(
        &self,
        base: &CommitId,
        setup: &SetupConfig,
    ) -> Result<String, GitError> {
        let mut hash = Sha256::new();
        // Each part has its length before it, so that no two inputs give the same bytes.
        let mut add = |name: &str, part: &[u8]| {
            hash.update(name);
            hash.update([0]);
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part);
        };
        let mut lockfiles: Vec<&String> = setup.lockfiles.iter().collect();
        lockfiles.sort();
        for lockfile in lockfiles {
            let object = format!("{base}:{lockfile}");
            let found = self.call().run(args!["cat-file", "blob", object])?;
            if found.code != 0 {
                let lockfile = repr(lockfile);
                return refused(format!("lockfile {lockfile} is missing at {base}"));
            }
            add("lockfile_path", lockfile.as_bytes());
            add("lockfile_blob", &found.stdout);
        }
        let commands: Vec<&[String]> = setup.install_commands.iter().map(Argv::words).collect();
        add("install_commands", dump(&commands).as_bytes());
        if !setup.cache_dirs.is_empty() || !setup.env.0.is_empty() {
            let layout = dump(&(&setup.cache_dirs, &setup.env.0));
            add("cache_layout", layout.as_bytes());
        }
        let toolchain = resolve(&self.git.toolchain);
        add("toolchain_path", toolchain.as_os_str().as_encoded_bytes());
        let digest = hash.finalize();
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// The variables of the install commands. The repo config can add some, but change none.
    fn install_env(
        &self,
        setup: &SetupConfig,
        home: &Path,
        tmp: &Path,
        npm_cache: &Path,
    ) -> Result<Env, GitError> {
        let mut env = setup.env.expand(home, tmp);
        let path = search_path(&[&self.git.toolchain], SystemTools::Base)?;
        for (name, value) in [
            ("PATH", path.as_os_str()),
            ("HOME", home.as_os_str()),
            ("TMPDIR", tmp.as_os_str()),
            ("LANG", "en_US.UTF-8".as_ref()),
            ("LC_ALL", "en_US.UTF-8".as_ref()),
            ("CI", "1".as_ref()),
            ("NO_COLOR", "1".as_ref()),
            ("GIT_TERMINAL_PROMPT", "0".as_ref()),
            ("npm_config_cache", npm_cache.as_os_str()),
            ("npm_config_update_notifier", "false".as_ref()),
            ("npm_config_fund", "false".as_ref()),
            ("npm_config_audit", "false".as_ref()),
        ] {
            env.insert(name.to_owned(), value.to_owned());
        }
        Ok(env)
    }
}

/// Runs one install command to its end. What it leaves in the background is stopped.
fn install(
    command: &Argv,
    base: &CommitId,
    checkout: &Path,
    env: &Env,
    timeout: Duration,
    scratch: &Scratch,
) -> Result<(), GitError> {
    let record = scratch.command_record();
    let name = Path::new(command.program()).file_name();
    let name = name.unwrap_or_default().to_string_lossy();
    let mut start = Command::new(command.program(), env, timeout)
        .args(command.args())
        .cwd(checkout)
        .until(Until::OutputEnds);
    start.record = record
        .as_deref()
        .map(|path| ChildRecord { path, name: &name });
    let done = run(&start).map_err(|error| match error {
        ProcessError::Start(error) | ProcessError::Lost(error) => GitError::File(error),
        ProcessError::Stopped(stopped) => GitError::Stopped(stopped),
    })?;
    let state = match done.end {
        Ended::Exited(0) => return Ok(()),
        Ended::Exited(code) => format!("exit {code}"),
        Ended::TimedOut => "timed out".to_owned(),
    };
    let output = [done.stdout, done.stderr].concat();
    let output = tail(&String::from_utf8_lossy(&output), None);
    let command = repr(&command.words().join(" "));
    refused(format!(
        "setup command {command} {state} on {base}: {output}"
    ))
}

/// The `node_modules` that the installs for these lockfiles fill, each once.
pub(super) fn node_modules_of(lockfiles: &[String]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for lockfile in lockfiles.iter().map(Path::new) {
        let is_node = NODE_LOCKFILES
            .iter()
            .any(|name| lockfile.file_name() == Some(name.as_ref()));
        let modules = lockfile.with_file_name("node_modules");
        if is_node && !found.contains(&modules) {
            found.push(modules);
        }
    }
    found
}

/// Copies a folder to a name that is free. Leaves nothing behind if it fails.
pub(super) fn copy_tree(from: &Path, to: &Path) -> Result<(), GitError> {
    let shown = from.display();
    if !is_folder(from) {
        return refused(format!("{shown} is not a directory"));
    }
    check_free(to, "copy destination")?;
    copy_folder(from, to)
        .or_else(|error| refused(format!("cannot copy {shown} to {}: {error}", to.display())))
}

fn rename(from: &Path, to: &Path) -> Result<(), GitError> {
    fs::rename(from, to).map_err(|source| FsError::new(from, source).into())
}

/// Copies the `cache_dirs` of a repo from the cache into the home folder that a command will get.
///
/// # Errors
///
/// If there are such folders to copy and no cache.
pub fn copy_cache_dirs(
    deps: Option<&DepsCache>,
    cache_dirs: &[String],
    home: &Path,
) -> Result<(), GitError> {
    if cache_dirs.is_empty() {
        return Ok(());
    }
    let Some(cache) = deps.filter(|cache| cache.is_ready()) else {
        return refused(format!(
            "cache_dirs need a deps cache with a {READY} marker"
        ));
    };
    let cached_home = cache.folder.join(CACHED_HOME);
    cache_dirs
        .iter()
        .try_for_each(|name| copy_tree(&cached_home.join(name), &home.join(name)))
}
