//! What the tests of this module share: a world of small repositories, plain Git to look at them
//! and to show that a trap works, and a `git` that writes down how hStack calls it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

use crate::git::{ForgeRemote, GitError, Mirror, WorkerClone};
use crate::os::fs::resolve;
use crate::os::process::{Env, NULL_DEVICE, SystemTools, find_program, search_path};
use crate::os::testing::{set_mode, write_program};
use crate::scratch::Scratch;
use crate::types::{
    AttemptRole, BudgetsConfig, CommitId, DriverName, DriversConfig, EffortLevel, EnvTemplates,
    ForgeToken, HstackHome, RepoConfig, RepoPath, SetupConfig, TrustedAuthors, VerificationConfig,
    WorkerConfig,
};

pub(super) const BRANCH: &str = "hstack/run-1";

/// A token whose form no pattern knows.
pub(super) const TOKEN: &str = "opaque forge token 9876543210";

/// A repository on the far side, the owner's checkout of it, and an hStack home beside both.
///
/// Two worlds have the same commits, because each date is fixed.
pub(super) struct World {
    folder: Option<TempDir>,
    /// The real path of the folder that holds everything.
    pub(super) root: PathBuf,
    pub(super) home: HstackHome,
    pub(super) repo: RepoConfig,
}

impl World {
    pub(super) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut world = Self::at(resolve(folder.path()));
        world.folder = Some(folder);
        fs::create_dir(world.toolchain()).unwrap();
        let origin = world.origin();
        git(
            &world.root,
            &["init", "-q", "--bare", "-b", "main", text(&origin)],
        );
        git(&world.root, &["init", "-q", "-b", "main", "upstream"]);
        for (path, content) in [
            (".gitignore", ".env\nnode_modules/\n*.local\n"),
            ("VERSION", "v1\n"),
            ("src/app.ts", "export const a = 1;\n"),
            ("src/old.ts", "line\nline\nline\nline\nline\nline\n"),
            (
                "package-lock.json",
                "{\"lockfileVersion\": 3, \"root\": 1}\n",
            ),
            ("stack/package.json", "{\"name\": \"stack\"}\n"),
            ("stack/package-lock.json", "{\"lockfileVersion\": 3}\n"),
        ] {
            write(&world.upstream(), path, content);
        }
        commit_all(&world.upstream(), "base");
        world.publish_upstream();
        git(&world.root, &["clone", "-q", text(&origin), "owner"]);
        write(&world.owner(), ".env", "A_KEY=private\n");
        write(&world.owner(), "untracked.txt", "a note of the owner\n");
        world
    }

    /// The world that another process of the same test has made.
    pub(super) fn at(root: PathBuf) -> Self {
        let home = HstackHome::new(root.join("home"));
        Self {
            folder: None,
            repo: repo_config(&root, &home),
            home,
            root,
        }
    }

    pub(super) fn upstream(&self) -> PathBuf {
        self.root.join("upstream")
    }

    /// Stands in for the repository on GitHub.
    pub(super) fn origin(&self) -> PathBuf {
        self.root.join("origin.git")
    }

    pub(super) fn owner(&self) -> PathBuf {
        self.root.join("owner")
    }

    pub(super) fn toolchain(&self) -> PathBuf {
        self.root.join("toolchain")
    }

    pub(super) fn clone_path(&self) -> PathBuf {
        self.home.worker_clone(&"run-1".parse().unwrap())
    }

    pub(super) fn scratch(&self) -> Scratch {
        Scratch::for_run(&self.home, &"run-1".parse().unwrap())
    }

    pub(super) fn remote(&self) -> ForgeRemote {
        remote(text(&self.origin()))
    }

    /// Adds a commit to `main` on the far side.
    pub(super) fn push_upstream(&self, path: &str, content: &str) -> CommitId {
        write(&self.upstream(), path, content);
        let commit = commit_all(&self.upstream(), &format!("change {path}"));
        self.publish_upstream();
        commit
    }

    /// Brings `main` to the far side with a fetch, which starts no hook for a push there.
    pub(super) fn publish_upstream(&self) {
        let main = "+HEAD:refs/heads/main";
        let upstream = self.upstream();
        git(&self.origin(), &["fetch", "-q", text(&upstream), main]);
    }

    pub(super) fn fetch(&self) -> (Mirror, CommitId) {
        self.try_fetch("main").unwrap()
    }

    pub(super) fn try_fetch(&self, branch: &str) -> Result<(Mirror, CommitId), GitError> {
        Mirror::fetch_base(&self.home, &self.repo, branch, &self.remote())
    }

    /// The mirror, its newest commit, and a clone of that commit at `path`.
    pub(super) fn start(&self, path: &Path) -> (Mirror, CommitId) {
        let (mirror, base) = self.fetch();
        clone_of(&mirror, path).create(&base).unwrap();
        (mirror, base)
    }

    /// Puts a `git` in the toolchain that runs `script` first and then the real one.
    pub(super) fn fake_git(&self, script: &str) {
        let real = system_program("git");
        let run = format!("{script}\nexec '{}' \"$@\"\n", real.display());
        write_program(&self.toolchain().join("git"), &shell(&run));
    }

    /// Puts a `git` in the toolchain that notes each call before it runs the real one.
    pub(super) fn record_calls(&self) {
        let log = self.root.join("git-calls.log");
        self.fake_git(&format!(
            "{{ for word in \"$@\"; do printf '%s\\0' \"$word\"; done; printf '\\0%s\\0%s\\0\\0' \
             \"$(pwd)\" \"$(env)\"; }} >> '{}'",
            log.display()
        ));
    }

    /// The calls since the last time. A repository that a call names shows as text.
    pub(super) fn take_calls(&self) -> Vec<GitCall> {
        let log = self.root.join("git-calls.log");
        let noted = fs::read(&log).unwrap_or_default();
        let _ = fs::remove_file(&log);
        let mut fields = noted.split(|byte| *byte == 0).map(String::from_utf8_lossy);
        let mut calls = Vec::new();
        loop {
            let args: Vec<String> = fields
                .by_ref()
                .take_while(|field| !field.is_empty())
                .map(|field| field.into_owned())
                .collect();
            let (Some(folder), Some(env)) = (fields.next(), fields.next()) else {
                return calls;
            };
            // The shell adds these three itself.
            let env = env
                .lines()
                .filter_map(|line| line.split_once('='))
                .filter(|(name, _)| !["_", "PWD", "SHLVL"].contains(name))
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect();
            calls.push(GitCall {
                args,
                folder: folder.into_owned(),
                env,
            });
            fields.next();
        }
    }
}

/// How hStack called Git.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GitCall {
    pub(super) args: Vec<String>,
    pub(super) folder: String,
    pub(super) env: BTreeMap<String, String>,
}

fn repo_config(root: &Path, home: &HstackHome) -> RepoConfig {
    let worker =
        |role, driver, model| WorkerConfig::new(role, driver, model, EffortLevel::High).unwrap();
    let command = |words: &[&str]| {
        words
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>()
    };
    RepoConfig {
        repo_id: "demo-repo".parse().unwrap(),
        repo_path: root.join("owner"),
        default_base_branch: "main".to_owned(),
        forge_account: "someone".to_owned(),
        toolchain_path: root.join("toolchain"),
        tool_dirs: Vec::new(),
        drivers: DriversConfig::new(
            worker(AttemptRole::Builder, DriverName::Claude, "claude-opus-5-5"),
            worker(AttemptRole::Verifier, DriverName::Agy, "gemini-4-neon"),
            false,
            vec![],
        )
        .unwrap(),
        budgets: BudgetsConfig::new(2, 30, 5.0, 600).unwrap(),
        setup: SetupConfig {
            deps_cache_dir: home.root().join("deps-cache/demo-repo"),
            lockfiles: command(&["package-lock.json", "stack/package-lock.json"]),
            install_commands: vec![
                command(&["npm", "ci"]).try_into().unwrap(),
                command(&["npm", "ci", "--prefix", "stack"])
                    .try_into()
                    .unwrap(),
            ],
            cache_dirs: vec![],
            env: EnvTemplates::default(),
        },
        verification: VerificationConfig {
            tier1_commands: vec![],
            protected_paths: vec![],
            test_paths: vec![],
            protected_existing_paths: vec![],
            protected_package_json_keys: vec![],
            sandbox_allow: vec![],
            format_commands: vec![],
        },
        trusted_authors: TrustedAuthors::ForgeAccount,
        skills: None,
    }
}

pub(super) fn remote(url: &str) -> ForgeRemote {
    ForgeRemote {
        url: url.to_owned(),
        token: ForgeToken::new(TOKEN.to_owned()).unwrap(),
    }
}

pub(super) fn clone_of<'a>(mirror: &'a Mirror, path: &'a Path) -> WorkerClone<'a> {
    WorkerClone {
        mirror,
        path,
        branch: BRANCH,
    }
}

pub(super) fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// A program that the system has for hStack too.
pub(crate) fn system_program(name: &str) -> PathBuf {
    let path = search_path(&[], SystemTools::Base).unwrap();
    let env = Env::from([("PATH".to_owned(), path)]);
    find_program(name, &env).unwrap()
}

/// A script that the system can start.
pub(crate) fn shell(script: &str) -> String {
    format!("#!{}\n{script}", system_program("sh").display())
}

pub(crate) fn write(folder: &Path, path: &str, content: impl AsRef<[u8]>) {
    let path = folder.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// Adds to a file, or makes it.
pub(super) fn append(folder: &Path, path: &str, content: &str) {
    let before = fs::read_to_string(folder.join(path)).unwrap_or_default();
    write(folder, path, before + content);
}

/// Git as the owner runs it, with the hooks and the config of the repository.
pub(super) fn plain_git(folder: &Path, args: &[&str]) -> Output {
    let own = |name: &str| std::env::var_os(name).unwrap_or_default();
    Command::new("git")
        .args(args)
        .current_dir(folder)
        .env_clear()
        .env("PATH", own("PATH"))
        .env("HOME", folder)
        .env("GIT_CONFIG_GLOBAL", NULL_DEVICE)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .envs(["AUTHOR", "COMMITTER"].into_iter().flat_map(|role| {
            [
                (format!("GIT_{role}_NAME"), "Owner"),
                (format!("GIT_{role}_EMAIL"), "owner@example.invalid"),
                (format!("GIT_{role}_DATE"), "1766900000 +0000"),
            ]
        }))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// What Git prints, without the hooks of the repository.
pub(crate) fn git(folder: &Path, args: &[&str]) -> String {
    let no_hooks = format!("core.hooksPath={NULL_DEVICE}");
    let done = plain_git(folder, &[&["-c", &no_hooks], args].concat());
    let complaint = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "git {args:?}: {complaint}");
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}

pub(crate) fn commit_all(repo: &Path, message: &str) -> CommitId {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "--no-verify", "-m", message]);
    git(repo, &["rev-parse", "HEAD"]).parse().unwrap()
}

/// Everything in a folder: for each path what a link leads to, whether a file is executable and
/// what is in it. A `.git` right in the folder is left out.
pub(crate) fn files_in(folder: &Path) -> BTreeMap<PathBuf, (&'static str, Vec<u8>)> {
    let mut found = BTreeMap::new();
    let mut left = vec![folder.to_owned()];
    while let Some(at) = left.pop() {
        for entry in fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let below = path.strip_prefix(folder).unwrap().to_owned();
            if below == Path::new(".git") {
                continue;
            }
            let state = if path.is_symlink() {
                let target = fs::read_link(&path).unwrap();
                ("link", target.into_os_string().into_encoded_bytes())
            } else if path.is_dir() {
                left.push(path);
                continue;
            } else if crate::os::testing::mode_of(&path) & 0o100 != 0 {
                ("program", fs::read(&path).unwrap())
            } else {
                ("file", fs::read(&path).unwrap())
            };
            found.insert(below, state);
        }
    }
    found
}

pub(super) fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Plants a hook with each name that Git knows for a step of hStack. Each is this script.
pub(super) fn plant_hooks(git_dir: &Path, script: &str) {
    for name in [
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-commit",
        "post-checkout",
        "pre-push",
        "pre-receive",
        "update",
        "post-receive",
        "reference-transaction",
        "post-index-change",
    ] {
        let hook = format!("hooks/{name}");
        write(git_dir, &hook, script);
        set_mode(&git_dir.join(hook), 0o755);
    }
}

pub(super) fn paths(names: &[&str]) -> Vec<RepoPath> {
    names.iter().map(|name| RepoPath::new(*name)).collect()
}
