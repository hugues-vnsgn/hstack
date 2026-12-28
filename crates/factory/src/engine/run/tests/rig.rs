//! A world for one run after the other: a repository that stands in for the one on GitHub, the
//! owner's checkout of it, an hStack home with a repo config, and workers that do what a test says.
//! Git, the cages and the ledger are the real ones.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::config::{load_work_item_spec, resolve_repo_config};
use crate::engine::locked::LockedRun;
use crate::engine::run::tests::workers::{Builder, Verifier, workers};
use crate::engine::run::{OwnDrivers, Work, check_allowed_base_failures, history};
use crate::engine::{EngineError, run_work_item};
use crate::git::testing::{commit_all, git, shell, write};
use crate::git::{Mirror, WorkerClone};
use crate::os::fs::resolve;
use crate::os::testing::write_program;
use crate::store::{Ledger, Transition};
use crate::text::private_paths::PathHider;
use crate::types::{
    AttemptRecord, CommitId, DriverName, EventRecord, GateName, HstackHome, RunId, RunRecord,
    RunState,
};

pub(super) const APP: &str = "src/app.txt";
pub(super) const GOOD: File = (APP, "hello world\n");
pub(super) const HALF: File = (APP, "hello half world\n");
pub(super) const BAD: File = (APP, "hello BROKEN world\n");
/// The form of a token of GitHub, so it must never show.
pub(super) const SECRET: &str = concat!("ghp", "_abcdefghijklmnopqrstuvwxyz0123456789");
const TOKEN: &str = concat!("gho", "_RigToken0123456789abcdefXYZ");
const URL: &str = "https://github.com/acme/widgets.git";

const CHECK: &str = r#"test -f node_modules/dep/index.txt || { echo "deps missing" >&2; exit 1; }
if grep -q BROKEN src/app.txt; then echo "src/app.txt is BROKEN" >&2; exit 1; fi
echo "check ok"
"#;

const BODY: &str = "
## Problem

The greeting in src/app.txt is too short.
Users expect the whole world to be greeted.

## Acceptance Criteria

- [ ] src/app.txt says hello world.
";

/// A path in the repository and what the file there holds.
pub(super) type File = (&'static str, &'static str);

/// What a test says about the repo. The rest is the same in each.
pub(super) struct Repo {
    pub(super) builder: (DriverName, &'static str),
    pub(super) verifier: (DriverName, &'static str),
    pub(super) read_only_dirs: Vec<PathBuf>,
    pub(super) timeout_s: u64,
    /// The last command of `[setup]`.
    pub(super) install: String,
    /// More lines of `[setup]`.
    pub(super) setup: &'static str,
    pub(super) tier1: Vec<Vec<String>>,
    pub(super) format: Vec<Vec<String>>,
    pub(super) sandbox_allow: &'static [&'static str],
}

impl Default for Repo {
    fn default() -> Self {
        Self {
            builder: (DriverName::Claude, "claude-opus-5-5"),
            verifier: (DriverName::Agy, "gemini-4-neon"),
            read_only_dirs: Vec::new(),
            timeout_s: 120,
            install: "mkdir -p node_modules/dep; echo ok > node_modules/dep/index.txt".to_owned(),
            setup: "",
            tier1: vec![argv(&["sh", "check.sh"])],
            format: Vec::new(),
            sandbox_allow: &[],
        }
    }
}

impl Repo {
    /// Claude builds and reviews.
    pub(super) fn of_one_vendor() -> Self {
        Self {
            verifier: (DriverName::Claude, "claude-opus-5-6"),
            ..Self::default()
        }
    }
}

pub(super) fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// What a test says about the work item.
pub(super) struct Item {
    pub(super) title: &'static str,
    pub(super) allowed_failing_base_commands: Vec<String>,
    pub(super) hidden_sets: &'static [&'static str],
}

impl Default for Item {
    fn default() -> Self {
        Self {
            title: "Greet the whole world",
            allowed_failing_base_commands: Vec::new(),
            hidden_sets: &[],
        }
    }
}

pub(super) struct Rig {
    folder: Option<TempDir>,
    pub(super) root: PathBuf,
    pub(super) home: HstackHome,
}

impl Rig {
    /// `None` on a system without a cage, where no command of a repo can run.
    pub(super) fn new() -> Option<Self> {
        if !crate::os::cage::IS_SUPPORTED {
            eprintln!("NOT RUN: this system has no cage yet");
            return None;
        }
        // Below the user's home folder, because hidden test sets work only there.
        let own = std::env::current_exe().unwrap();
        let target = own.ancestors().nth(3).expect("cargo has a target folder");
        let folder = tempfile::Builder::new()
            .prefix("rig-")
            .tempdir_in(target)
            .unwrap();
        let mut rig = Self::at(resolve(folder.path()));
        rig.folder = Some(folder);
        let root = rig.root.clone();
        git(&root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
        git(&root, &["init", "-q", "-b", "main", "upstream"]);
        for (path, content) in [
            (".gitignore", "node_modules/\n"),
            (APP, "hello\n"),
            ("check.sh", CHECK),
            (
                "package.json",
                "{\"name\": \"widgets\", \"scripts\": {\"test\": \"sh check.sh\"}}\n",
            ),
            ("package-lock.json", "{\"lockfileVersion\": 3}\n"),
            ("tests/existing.test.txt", "existing\n"),
            ("config/settings.yml", "level: 1\n"),
        ] {
            write(&rig.upstream(), path, content);
        }
        commit_all(&rig.upstream(), "base");
        rig.publish_upstream();
        git(&root, &["clone", "-q", "origin.git", "owner"]);
        git(&root.join("owner"), &["remote", "set-url", "origin", URL]);
        fs::create_dir(rig.toolchain()).unwrap();
        rig.tool(
            "gh",
            &format!("test \"$*\" = 'auth token --user octo' && echo {TOKEN}\n"),
        );
        rig.configure(&Repo::default());
        let repo = resolve_repo_config(&"widgets".parse().unwrap(), &rig.home).unwrap();
        Mirror::ensure(&rig.home, &repo).unwrap();
        let origin = root.join("origin.git");
        let instead = format!("url.{}.insteadOf", origin.display());
        git(&rig.mirror(), &["config", &instead, URL]);
        Some(rig)
    }

    /// The world that another process of the same test has made.
    pub(super) fn at(root: PathBuf) -> Self {
        Self {
            folder: None,
            home: HstackHome::new(root.join("hstack-home")),
            root,
        }
    }

    pub(super) fn upstream(&self) -> PathBuf {
        self.root.join("upstream")
    }

    pub(super) fn toolchain(&self) -> PathBuf {
        self.root.join("toolchain")
    }

    pub(super) fn mirror(&self) -> PathBuf {
        self.home.mirror(&"widgets".parse().unwrap())
    }

    /// Puts a script with this name before the tools of the system.
    pub(super) fn tool(&self, name: &str, script: &str) {
        write_program(&self.toolchain().join(name), &shell(script));
    }

    pub(super) fn publish_upstream(&self) {
        let (upstream, main) = (self.upstream(), "+HEAD:refs/heads/main");
        let upstream = upstream.to_str().unwrap();
        git(
            &self.root.join("origin.git"),
            &["fetch", "-q", upstream, main],
        );
    }

    /// Adds a commit to `main` on GitHub.
    pub(super) fn push_upstream(&self, (path, content): (&str, &str)) -> CommitId {
        write(&self.upstream(), path, content);
        let commit = commit_all(&self.upstream(), &format!("change {path}"));
        self.publish_upstream();
        commit
    }

    pub(super) fn configure(&self, repo: &Repo) {
        // JSON is right for these values in TOML too.
        let config = format!(
            r#"repo_id = "widgets"
repo_path = {owner}
default_base_branch = "main"
forge_account = "octo"
toolchain_path = {toolchain}

[drivers]
builder_driver = "{}"
builder_model = "{}"
builder_effort = "high"
verifier_driver = "{}"
verifier_model = "{}"
verifier_effort = "high"
allow_same_vendor_verifier = {same_vendor}
read_only_dirs = {read_only_dirs}

[budgets]
max_fix_rounds = 2
max_builder_turns = 30
max_builder_budget_usd = 5.0
max_worker_timeout_s = {timeout_s}

[setup]
deps_cache_dir = {deps}
lockfiles = ["package-lock.json"]
install_commands = [["sh", "-c", {install}]]
{setup}

[verification]
tier1_commands = {tier1}
format_commands = {format}
protected_paths = ["config/**"]
protected_existing_paths = ["tests/**"]
protected_package_json_keys = ["scripts"]
sandbox_allow = {sandbox_allow}
"#,
            repo.builder.0,
            repo.builder.1,
            repo.verifier.0,
            repo.verifier.1,
            owner = json!(self.root.join("owner")),
            toolchain = json!(self.toolchain()),
            same_vendor = repo.builder.1.split('-').next() == repo.verifier.1.split('-').next(),
            read_only_dirs = json!(repo.read_only_dirs),
            timeout_s = repo.timeout_s,
            deps = json!(self.home.root().join("deps-cache/widgets")),
            install = json!(repo.install),
            setup = repo.setup,
            tier1 = json!(repo.tier1),
            format = json!(repo.format),
            sandbox_allow = json!(repo.sandbox_allow),
        );
        write(self.home.root(), "repos/widgets.toml", config);
    }

    pub(super) fn spec(&self, item: &Item) -> PathBuf {
        let text = format!(
            "---\nid: wi-1\nrepo: widgets\ntitle: {}\nbase_branch: main\n\
             allowed_protected_paths: []\nallowed_failing_base_commands: {}\nholdouts: {}\n---\n\
             {BODY}",
            item.title,
            json!(item.allowed_failing_base_commands),
            json!(item.hidden_sets),
        );
        write(&self.root, "specs/wi-1.md", text);
        self.root.join("specs/wi-1.md")
    }

    /// Starts a run and works on it to its end.
    pub(super) fn try_run(
        &self,
        item: &Item,
        builder: &Builder<'_>,
        verifier: &Verifier<'_>,
    ) -> Result<RunRecord, EngineError> {
        run_work_item(&self.home, &self.spec(item), workers(builder, verifier))
    }

    pub(super) fn run(&self, builder: &Builder<'_>, verifier: &Verifier<'_>) -> RunRecord {
        self.try_run(&Item::default(), builder, verifier).unwrap()
    }

    /// Goes on with a run as `hstack resume` does with one that nothing speaks against.
    pub(super) fn resume(
        &self,
        run_id: &RunId,
        builder: &Builder<'_>,
        verifier: &Verifier<'_>,
    ) -> Result<RunRecord, EngineError> {
        let locked = LockedRun::open(&self.home, run_id)?;
        locked.refuse_pending_action()?;
        locked.clear_earlier_process()?;
        let (ledger, mut run) = (&locked.ledger, locked.run.clone());
        let repo = resolve_repo_config(&run.repo_id, &self.home)?;
        let spec = load_work_item_spec(Path::new(&run.spec_path), Some(&run.base_branch))?;
        assert_eq!(spec.spec_sha256, run.spec_sha256);
        check_allowed_base_failures(&spec, &repo)?;
        let events = ledger.events(run_id)?;
        let base_failures = match run.state {
            RunState::Intake | RunState::BaselineChecking => Vec::new(),
            _ => history::baseline_failures(&events, &run, &spec)?,
        };
        let holdouts = match run.state {
            RunState::Intake => crate::engine::holdout::pin_sets(&self.home, &spec)?,
            _ => history::holdout_pins(&events, &run, &spec)?,
        };
        let own = OwnDrivers::new(&repo)?;
        let (builder, verifier) = own.or(workers(builder, verifier), &repo)?;
        let mirror = Mirror::ensure(&self.home, &repo)?;
        let go_on = match run.state {
            RunState::BlockedBuilderQuota => Some(RunState::Executing),
            RunState::BlockedVerifierUnavailable => Some(RunState::Tier3Reviewing),
            _ => None,
        };
        if let Some(to) = go_on {
            let step = Transition {
                from: Some(run.state),
                ..Transition::to(to)
            };
            run = ledger.transition(run_id, step)?;
        }
        let mut deps = None;
        if !matches!(run.state, RunState::Intake | RunState::BaselineChecking) {
            let clone = WorkerClone {
                mirror: &mirror,
                path: Path::new(&run.clone_path),
                branch: &run.branch_name,
            };
            clone.reset(run.clean_sha())?;
            mirror.set_branch(&run.branch_name, run.head_sha.as_ref())?;
            let limit = repo.budgets.max_worker_timeout();
            deps = mirror.deps_cache(&run.base_sha, &repo.setup, limit, &locked.scratch)?;
        }
        let head = run.head_sha.as_ref();
        let work = Work {
            ledger,
            spec: &spec,
            repo: &repo,
            mirror: &mirror,
            scratch: &locked.scratch,
            hider: &PathHider::new(&self.home),
            builder,
            verifier,
            holdouts,
            deps,
            feedback: history::last_failure_feedback(&events, &run)
                .filter(|_| run.state == RunState::Executing && run.fix_rounds_used > 0),
            tier1_summary: head
                .filter(|_| run.state == RunState::Tier3Reviewing)
                .map(|head| history::last_tier1_summary(&events, head))
                .unwrap_or_default(),
            base_failures,
            record: run,
            resuming: true,
            login_renewed: false,
        };
        work.run_to_end()
    }

    pub(super) fn ledger(&self) -> Ledger {
        Ledger::open(self.home.clone()).unwrap()
    }

    /// The run that began last.
    pub(super) fn last_run(&self) -> RunRecord {
        self.ledger().runs().unwrap().remove(0)
    }

    pub(super) fn attempts(&self, run: &RunRecord) -> Vec<AttemptRecord> {
        self.ledger().attempts(&run.run_id).unwrap()
    }

    pub(super) fn events(&self, run: &RunRecord) -> Vec<EventRecord> {
        self.ledger().events(&run.run_id).unwrap()
    }

    /// The states that a run was in, the first one first.
    pub(super) fn path(&self, run: &RunRecord) -> Vec<RunState> {
        let mut states = vec![RunState::Intake];
        for event in self.events(run) {
            if let Some(to) = event.to_state {
                assert_eq!(event.from_state.as_ref(), states.last());
                states.push(to);
            }
        }
        states
    }

    /// The results of one gate, with the commits that they are about.
    pub(super) fn results(
        &self,
        run: &RunRecord,
        gate: GateName,
    ) -> Vec<(Option<CommitId>, Value)> {
        let events = self.events(run).into_iter();
        let of_gate = events.filter(|event| event.gate() == Some(gate));
        of_gate
            .map(|event| (event.head_sha, Value::Object(event.detail)))
            .collect()
    }

    pub(super) fn details(&self, run: &RunRecord, gate: GateName) -> Vec<Value> {
        let results = self.results(run, gate);
        results.into_iter().map(|(_, detail)| detail).collect()
    }

    pub(super) fn draft(&self, run: &RunRecord) -> Option<String> {
        self.ledger()
            .load_pr_draft(&run.run_id)
            .ok()
            .map(|draft| draft.body().to_owned())
    }

    /// What Git says in the mirror.
    pub(super) fn git(&self, args: &[&str]) -> String {
        git(&self.mirror(), args)
    }

    /// Makes the ledger what it was before the event and the attempt with these numbers, as if a
    /// kill had come then. The event after which the run was in another state decides the rest.
    pub(super) fn rewind(&self, run: &RunRecord, events: usize, attempts: usize) {
        let kept = &self.events(run)[..events];
        let moved = kept.iter().rev().find(|event| event.to_state.is_some());
        let moved = moved.expect("the run has begun");
        let rounds = kept
            .iter()
            .filter(|event| event.detail.contains_key("fix_round"));
        let first = |table: &str, count: usize| {
            format!(
                "DELETE FROM {table} WHERE run_id = '{id}' AND rowid NOT IN
                    (SELECT rowid FROM {table} WHERE run_id = '{id}' ORDER BY rowid LIMIT {count});",
                id = run.run_id
            )
        };
        let changes = [first("events", events), first("attempts", attempts)].concat();
        let db = rusqlite::Connection::open(self.ledger().path()).unwrap();
        db.execute_batch(&changes).unwrap();
        let changed = db.execute(
            "UPDATE runs SET state = ?2, head_sha = ?3, fix_rounds_used = ?4, block_reason = NULL
                WHERE run_id = ?1",
            rusqlite::params![
                run.run_id.as_str(),
                moved.to_state.unwrap().as_str(),
                moved.head_sha.as_ref().map(CommitId::as_str),
                i64::try_from(rounds.count()).unwrap(),
            ],
        );
        assert_eq!(changed.unwrap(), 1);
    }

    /// Each place below the hStack home that holds this text, also with odd characters in between.
    /// The hidden test sets themselves do not count.
    pub(super) fn traces(&self, text: &str) -> Vec<PathBuf> {
        let (own, mut found) = (self.home.root().join("holdouts"), Vec::new());
        let mut left = vec![self.home.root().to_owned()];
        while let Some(folder) = left.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path == own || path.is_symlink() {
                    continue;
                }
                if path.is_dir() {
                    left.push(path);
                } else if without_odd(&fs::read(&path).unwrap()).contains(text) {
                    found.push(path);
                }
            }
        }
        found.sort();
        found
    }
}

/// Text without the characters that can hide a secret from a search, and without their names in
/// JSON.
fn without_odd(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).replace(['\0', '\u{fffd}'], "");
    ["\\u0000", "\\ufffd", "\\ud83d"]
        .iter()
        .fold(text, |text, name| text.replace(name, ""))
}
