//! One scenario's GitHub, repository, home and programs, and the `hstack` that runs in it.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::{JoinHandle, sleep};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value, json};

use crate::claude_login;
use crate::config::{Spec, toml, usual_config};
use crate::ledger;

const PATIENCE: Duration = Duration::from_secs(180);
const PROGRAMS: [&str; 6] = ["claude", "agy", "gh", "git", "widget", "npm"];
const GITHUB_URL: &str = "https://github.com/acme/widgets.git";
const TOKEN: &str = "gho_StandInToken0123456789abcdefXYZ";
const AGY_DIR: &str = ".gemini/antigravity-cli";
const AGY_LOGIN: &str = "antigravity-oauth-token";
const AGY_NEW_LOGIN: &str = "antigravity-oauth-token-unified";
const AGY_LOGIN_MARKER: &str = "antigravity-oauth-token-unified-session";

/// The programs that every scenario uses.
#[derive(Debug, Clone)]
pub struct Program {
    pub hstack: PathBuf,
    pub stand_in: PathBuf,
    pub git: PathBuf,
}

/// What one command did.
#[derive(Debug, Clone)]
pub struct Done {
    pub args: Vec<String>,
    /// The exit code, or `signal <n>`.
    pub exit: Value,
    pub stdout: String,
    pub stderr: String,
}

/// A run as the ledger shows it.
#[derive(Debug, Clone)]
pub struct Run {
    pub id: String,
    pub state: String,
    pub branch: String,
    pub base: String,
    head: Option<String>,
}

impl Run {
    pub fn head(&self) -> &str {
        self.head.as_deref().unwrap_or("none")
    }
}

/// A step that waits, and the process that waits in it.
#[derive(Debug)]
pub struct Held {
    pub pid: i32,
    marker: PathBuf,
}

/// An `hstack` that is still running.
#[derive(Debug)]
pub struct Started {
    args: Vec<String>,
    child: Child,
    stdout: JoinHandle<Vec<u8>>,
    stderr: JoinHandle<Vec<u8>>,
}

#[derive(Debug)]
pub struct World {
    /// The repo config. `write_config` puts it on disk, and `spec` and `hstack` do so too.
    pub config: Value,
    /// Whether the snapshot keeps long lines and the environment of the workers whole.
    pub full_text: bool,
    /// Facts that a scenario wants to compare besides what every snapshot holds.
    pub notes: BTreeMap<String, Value>,
    pub(crate) root: PathBuf,
    pub(crate) steps: Vec<Done>,
    program: Program,
    seen_markers: BTreeSet<(PathBuf, i32)>,
}

impl World {
    pub fn new(program: &Program, root: PathBuf) -> Result<Self> {
        for folder in [
            "toolchain",
            "toolchain/hold",
            "toolchain/keep",
            "forge/control-planes",
            "hold",
            "keep",
            "tmp",
            "specs",
        ] {
            fs::create_dir_all(root.join(folder))?;
        }
        let mut world = Self {
            config: Value::Null,
            full_text: false,
            notes: BTreeMap::new(),
            root,
            steps: Vec::new(),
            program: program.clone(),
            seen_markers: BTreeSet::new(),
        };
        let (toolchain, home) = (world.toolchain(), world.home());
        fs::create_dir_all(home.join("repos"))?;
        // `hstack doctor` without a repo config looks here before it finds the owner's own CLIs.
        let bin = world.user_home().join(".local/bin");
        fs::create_dir_all(&bin)?;
        for name in PROGRAMS {
            link(&program.stand_in, &toolchain.join(name))?;
            link(&program.stand_in, &bin.join(name))?;
        }
        world.set_claude(&json!({}))?;
        world.set_agy(&json!({}))?;
        world.make_repository()?;
        let state = json!({"git": program.git, "origin": world.origin(), "repo": "acme/widgets",
            "token": TOKEN, "prs": [], "issues": {}, "checks": [{"name": "ci", "bucket": "pass"}]});
        fs::write(world.root.join("forge/state.json"), state.to_string())?;
        fs::write(world.root.join("forge/plan.json"), "{}")?;
        let text = |path: PathBuf| path.to_string_lossy().into_owned();
        world.config = usual_config(&text(world.owner()), &text(toolchain), &text(home));
        world.write_config()?;
        Ok(world)
    }

    fn make_repository(&self) -> Result<()> {
        let upstream = self.upstream();
        self.git(
            &self.root,
            &["init", "-q", "--bare", "-b", "main", "origin.git"],
        )?;
        self.git(&self.root, &["init", "-q", "-b", "main", "upstream"])?;
        for (path, text) in [
            (".gitignore", "node_modules/\n"),
            ("README.md", "# Widgets\n"),
            ("src/app.txt", "hello\n"),
            (
                "package.json",
                "{\"name\": \"widgets\", \"scripts\": {\"test\": \"widget check\"}}\n",
            ),
            ("package-lock.json", "{\"lockfileVersion\": 3}\n"),
            ("tests/existing.test.txt", "existing\n"),
            ("config/settings.yml", "level: 1\n"),
        ] {
            put(&upstream.join(path), text)?;
        }
        self.publish_upstream("base")?;
        self.git(&self.root, &["clone", "-q", "origin.git", "owner"])?;
        self.git(&self.owner(), &["remote", "set-url", "origin", GITHUB_URL])?;
        Ok(())
    }

    /// Commit a change of the base branch and show it on GitHub.
    pub fn push_upstream(&self, path: &str, text: &str) -> Result<String> {
        put(&self.upstream().join(path), text)?;
        self.publish_upstream(&format!("change {path}"))
    }

    fn publish_upstream(&self, message: &str) -> Result<String> {
        let upstream = self.upstream();
        self.git(&upstream, &["add", "-A"])?;
        self.git(&upstream, &["commit", "-q", "-m", message])?;
        let origin = self.origin();
        self.git(
            &upstream,
            &[
                "push",
                "-q",
                &origin.to_string_lossy(),
                "+HEAD:refs/heads/main",
            ],
        )?;
        self.git(&upstream, &["rev-parse", "HEAD"])
    }

    pub fn git(&self, cwd: &Path, args: &[&str]) -> Result<String> {
        let done = Command::new(&self.program.git)
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .envs([
                ("PATH", "/usr/bin:/bin"),
                ("GIT_CONFIG_GLOBAL", "/dev/null"),
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_AUTHOR_NAME", "Owner"),
                ("GIT_AUTHOR_EMAIL", "owner@example.invalid"),
                ("GIT_AUTHOR_DATE", "2026-01-02T03:04:05Z"),
                ("GIT_COMMITTER_NAME", "Owner"),
                ("GIT_COMMITTER_EMAIL", "owner@example.invalid"),
                ("GIT_COMMITTER_DATE", "2026-01-02T03:04:05Z"),
            ])
            .stdin(Stdio::null())
            .output()?;
        let stderr = String::from_utf8_lossy(&done.stderr);
        ensure!(done.status.success(), "git {args:?} failed: {stderr}");
        Ok(String::from_utf8(done.stdout)?.trim_end().to_owned())
    }

    pub(crate) fn git_program(&self) -> &Path {
        &self.program.git
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn origin(&self) -> PathBuf {
        self.root.join("origin.git")
    }

    pub fn owner(&self) -> PathBuf {
        self.root.join("owner")
    }

    pub fn toolchain(&self) -> PathBuf {
        self.root.join("toolchain")
    }

    /// The home folder of the user.
    pub fn user_home(&self) -> PathBuf {
        self.root.join("home")
    }

    /// The hStack home.
    pub fn home(&self) -> PathBuf {
        self.user_home().join(".hstack")
    }

    pub fn mirror(&self) -> PathBuf {
        self.home().join("mirrors/widgets.git")
    }

    pub fn tmp(&self) -> PathBuf {
        self.root.join("tmp")
    }

    fn upstream(&self) -> PathBuf {
        self.root.join("upstream")
    }

    pub fn attempt(&self, run: &Run, name: &str) -> PathBuf {
        self.home()
            .join("runs")
            .join(&run.id)
            .join("attempts")
            .join(name)
    }

    pub fn write_config(&self) -> Result<()> {
        put(&self.home().join("repos/widgets.toml"), &toml(&self.config))
    }

    /// Use `claude` for both roles.
    pub fn use_claude_only(&mut self) {
        self.config["drivers"]["verifier_driver"] = json!("claude");
        self.config["drivers"]["verifier_model"] = json!("claude-opus-5-6");
        self.config["drivers"]["verifier_effort"] = json!("xhigh");
        self.config["drivers"]["allow_same_vendor_verifier"] = json!(true);
    }

    /// Use `agy` for both roles.
    pub fn use_agy_only(&mut self) {
        self.config["drivers"]["builder_driver"] = json!("agy");
    }

    pub fn write_spec(&self, spec: &Spec) -> Result<String> {
        self.write_file(&format!("specs/{}.md", spec.id), &spec.text())
    }

    /// Write a file of the scenario's folder and give its whole path.
    pub fn write_file(&self, path: &str, text: &str) -> Result<String> {
        let path = self.root.join(path);
        #[cfg(unix)]
        if let Ok(metadata) = fs::symlink_metadata(&path) {
            use std::os::unix::fs::MetadataExt;
            if metadata.file_type().is_file() && metadata.nlink() > 1 {
                bail!(
                    "write_file would write through a hard link: {}",
                    path.display()
                );
            }
        }
        put(&path, text)?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// Write a script that the system can start, moving it into place in one step.
    pub fn write_program(&self, path: &str, text: &str) -> Result<String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = self.root.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_file_name(format!(
            ".{}.{}.{}.tmp",
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("program"),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        put(&temporary, text)?;
        #[cfg(unix)]
        fs::set_permissions(
            &temporary,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )?;
        fs::rename(&temporary, &path)?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// Say what each `claude` attempt does, such as `{"builder-1": {"exit": 1}}`.
    pub fn claude(&self, attempts: Value) -> Result<()> {
        self.set_claude(&json!({"attempts": attempts}))
    }

    /// Write the whole login of `claude`.
    pub fn set_claude(&self, state: &Value) -> Result<()> {
        claude_login::write(&self.user_home(), state)
    }

    /// Say what each `agy` attempt does.
    pub fn agy(&self, attempts: Value) -> Result<()> {
        self.set_agy(&json!({"attempts": attempts}))
    }

    fn agy_path(&self, name: &str) -> PathBuf {
        self.user_home().join(AGY_DIR).join(name)
    }

    /// Write the whole login file of `agy`, the old one only.
    pub fn set_agy(&self, state: &Value) -> Result<()> {
        remove_if_there(&self.agy_path(AGY_NEW_LOGIN))?;
        remove_if_there(&self.agy_path(AGY_LOGIN_MARKER))?;
        put(&self.agy_path(AGY_LOGIN), &state.to_string())
    }

    /// Write only the new login file of `agy`, with the marker that `agy` picks it by.
    pub fn set_agy_new(&self, state: &Value) -> Result<()> {
        remove_if_there(&self.agy_path(AGY_LOGIN))?;
        put(&self.agy_path(AGY_NEW_LOGIN), &state.to_string())?;
        put(&self.agy_path(AGY_LOGIN_MARKER), "")
    }

    /// Write both login files of `agy`, with or without the marker that picks the new one.
    pub fn set_agy_both(&self, old: &Value, new: &Value, marker: bool) -> Result<()> {
        self.set_agy_both_raw(&old.to_string(), new, marker)
    }

    /// Write both login files of `agy`, with the old one as raw bytes.
    pub fn set_agy_both_raw(&self, old: &str, new: &Value, marker: bool) -> Result<()> {
        put(&self.agy_path(AGY_LOGIN), old)?;
        put(&self.agy_path(AGY_NEW_LOGIN), &new.to_string())?;
        let path = self.agy_path(AGY_LOGIN_MARKER);
        if marker {
            put(&path, "")
        } else {
            remove_if_there(&path)
        }
    }

    /// Note both login files of `agy`, byte for byte, and whether the marker is there.
    pub fn note_agy_logins(&mut self) -> Result<()> {
        let read = |path: PathBuf| -> Result<Value> {
            Ok(match fs::read(&path) {
                Ok(bytes) => json!(String::from_utf8_lossy(&bytes).into_owned()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Value::Null,
                Err(error) => return Err(error.into()),
            })
        };
        let old = read(self.agy_path(AGY_LOGIN))?;
        let new = read(self.agy_path(AGY_NEW_LOGIN))?;
        let marker = self.agy_path(AGY_LOGIN_MARKER).exists();
        self.notes.insert("agy_old_login".into(), old);
        self.notes.insert("agy_new_login".into(), new);
        self.notes.insert("agy_login_marker".into(), json!(marker));
        Ok(())
    }

    /// Plan what goes wrong in a call such as `gh pr create` or `git push`.
    pub fn plan(&self, plan: Value) -> Result<()> {
        fs::write(self.root.join("forge/plan.json"), plan.to_string())?;
        Ok(())
    }

    /// Change the state of GitHub.
    pub fn forge(&self, change: impl FnOnce(&mut Value)) -> Result<()> {
        let path = self.root.join("forge/state.json");
        let mut state: Value = serde_json::from_slice(&fs::read(&path)?)?;
        change(&mut state);
        fs::write(path, state.to_string())?;
        Ok(())
    }

    /// Put a hidden test set that wants `hello world`, with its reference patches.
    pub fn add_hidden_set(&self, name: &str, wants: &str, patches: &[&str]) -> Result<()> {
        let set = self.home().join("holdouts/widgets").join(name);
        put(
            &set.join("holdout.toml"),
            &crate::holdout_manifest("tests/hidden/greeting.txt"),
        )?;
        put(&set.join("files/tests/hidden/greeting.txt"), wants)?;
        for (at, patch) in patches.iter().enumerate() {
            let number = if at == 0 {
                String::new()
            } else {
                format!("-{}", at + 1)
            };
            put(&set.join(format!("reference{number}.patch")), patch)?;
        }
        Ok(())
    }

    /// Make the next call of a step wait. Steps are the arguments of `widget`, and calls such as
    /// `git-fetch` and `gh-pr-view`.
    pub fn arm(&self, step: &str) -> Result<()> {
        for base in [self.root.clone(), self.toolchain()] {
            fs::write(base.join("keep").join(step), "")?;
            fs::write(base.join("hold").join(step), "")?;
        }
        Ok(())
    }

    /// Let later calls of a step pass. The one that waits goes on waiting.
    pub fn disarm(&self, step: &str) -> Result<()> {
        for base in [self.root.clone(), self.toolchain()] {
            let path = base.join("hold").join(step);
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    /// Let the call that waits go on.
    pub fn release(&self, step: &str) -> Result<()> {
        for base in [self.root.clone(), self.toolchain()] {
            let path = base.join("keep").join(step);
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    pub fn start(&self, args: &[&str]) -> Result<Started> {
        self.start_command(self.command(args, &[])?)
    }

    /// Start a program that ignores a hangup. `nohup` becomes the program and keeps its number.
    #[cfg(unix)]
    pub fn start_under_nohup(&self, args: &[&str]) -> Result<Started> {
        let hstack = self.program.hstack.to_string_lossy();
        let args: Vec<&str> = std::iter::once(&*hstack)
            .chain(args.iter().copied())
            .collect();
        self.start_command(self.command_of("/usr/bin/nohup".as_ref(), &args, &[])?)
    }

    fn command(&self, args: &[&str], env: &[(&str, &OsStr)]) -> Result<Command> {
        self.command_of(&self.program.hstack, args, env)
    }

    fn command_of(&self, program: &Path, args: &[&str], env: &[(&str, &OsStr)]) -> Result<Command> {
        let root = &self.root;
        let path = std::env::join_paths([
            self.toolchain(),
            "/usr/bin".into(),
            "/bin".into(),
            "/usr/sbin".into(),
            "/sbin".into(),
        ])?;
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(root)
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.user_home())
            .env("HSTACK_HOME", self.home())
            .env("TMPDIR", self.tmp())
            .env("USER", "owner")
            .env("LOGNAME", "owner")
            .env("LANG", "en_US.UTF-8")
            // None of these may reach a worker or a test.
            .env("GH_CONFIG_DIR", root.join("gh-config"))
            .env("XDG_CONFIG_HOME", root.join("xdg-config"))
            .env("CLAUDE_CONFIG_DIR", root.join("another-login"))
            .env("GH_TOKEN", "token-of-the-shell")
            .env("STAND_IN_SECRET", "secret-of-the-shell")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Ok(command)
    }

    fn start_command(&self, mut command: Command) -> Result<Started> {
        let mut child = command
            .spawn()
            .with_context(|| format!("cannot start {}", self.program.hstack.display()))?;
        fs::write(
            self.root
                .join("forge/control-planes")
                .join(child.id().to_string()),
            "",
        )?;
        let stdout = drain(child.stdout.take());
        let stderr = drain(child.stderr.take());
        let args = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        Ok(Started {
            args,
            child,
            stdout,
            stderr,
        })
    }

    /// Wait for a started command and keep what it did for the snapshot.
    pub fn finish(&mut self, started: Started) -> Result<Done> {
        let done = started.finish()?;
        self.steps.push(done.clone());
        Ok(done)
    }

    pub fn hstack(&mut self, args: &[&str]) -> Result<Done> {
        let started = self.start(args)?;
        self.finish(started)
    }

    /// Run a command with more environment variables.
    pub fn hstack_with(&mut self, args: &[&str], env: &[(&str, &OsStr)]) -> Result<Done> {
        let started = self.start_command(self.command(args, env)?)?;
        self.finish(started)
    }

    /// Run a command that has to end with `code`.
    pub fn expect(&mut self, code: i32, args: &[&str]) -> Result<Done> {
        let done = self.hstack(args)?;
        ensure!(
            done.exit == code,
            "hstack {args:?} ended with {} and not {code}\n{}{}",
            done.exit,
            done.stdout,
            done.stderr
        );
        Ok(done)
    }

    /// Run a command that hStack has to refuse, and note under `label` what it says.
    pub fn refused(&mut self, label: &str, args: &[&str]) -> Result<()> {
        let done = self.start(args)?.finish()?;
        ensure!(
            done.exit == 1 && done.stdout.is_empty(),
            "{label}: hstack ended with {}\n{}",
            done.exit,
            done.stdout
        );
        let known = self.notes.insert(label.into(), json!(done.stderr));
        ensure!(known.is_none(), "two cases are named {label}");
        Ok(())
    }

    /// Send lines to a command one by one, and read one answer to each line that wants one. The
    /// snapshot shows only that the command ran.
    pub fn converse(&mut self, args: &[&str], lines: &[(&str, bool)]) -> Result<Vec<String>> {
        let mut child = self
            .command(args, &[])?
            .stdin(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let mut stdin = child.stdin.take().context("no input")?;
        let stdout = BufReader::new(child.stdout.take().context("no output")?);
        let (sender, receiver) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            for line in stdout.lines().map_while(std::io::Result::ok) {
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        let mut answers = Vec::new();
        for (line, wants_answer) in lines {
            writeln!(stdin, "{line}")?;
            stdin.flush()?;
            if *wants_answer {
                let answer = receiver.recv_timeout(PATIENCE);
                answers.push(answer.with_context(|| format!("no answer to {line}"))?);
            }
        }
        drop(stdin);
        let status = child.wait()?;
        reader
            .join()
            .map_err(|_| anyhow!("cannot read the output"))?;
        ensure!(status.success(), "hstack {args:?} ended with {status}");
        ensure!(receiver.try_recv().is_err(), "an answer without a question");
        self.steps.push(Done {
            args: args.iter().map(ToString::to_string).collect(),
            exit: exit_of(status),
            stdout: String::new(),
            stderr: String::new(),
        });
        Ok(answers)
    }

    /// Run the usual spec and check the state it ends in.
    pub fn run_to(&mut self, state: &str) -> Result<Run> {
        self.run_spec_to(&Spec::default(), state)
    }

    pub fn run_spec_to(&mut self, spec: &Spec, state: &str) -> Result<Run> {
        self.write_config()?;
        let spec = self.write_spec(spec)?;
        let done = self.expect(i32::from(state != "VERIFIED"), &["run", &spec])?;
        let run = self.newest_run().with_context(|| done.stderr.clone())?;
        ensure!(
            run.state == state,
            "the run is {} and not {state}\n{}",
            run.state,
            done.stdout
        );
        Ok(run)
    }

    /// Run a command on a run and check the state it leaves.
    pub fn then(&mut self, code: i32, verb: &str, run: &Run, state: &str) -> Result<Run> {
        let args: &[&str] = match verb {
            "publish" | "merge" => &[verb, &run.id, "--sha", run.head()],
            "close" => &[verb, &run.id, "--reason", "not needed"],
            _ => &[verb, &run.id],
        };
        let done = self.expect(code, args)?;
        let after = self.run(&run.id)?;
        ensure!(
            after.state == state,
            "after {verb} the run is {} and not {state}\n{}{}",
            after.state,
            done.stdout,
            done.stderr
        );
        Ok(after)
    }

    /// Bring the ledger to what a kill between two writes leaves, which no scenario can time.
    pub fn change_ledger(&self, sql: &str) -> Result<()> {
        ledger::make(&self.ledger(), sql)
    }

    /// Go back to the moment before hStack wrote down that the run left `state`.
    pub fn rewind(&self, run: &Run, state: &str) -> Result<()> {
        let id = &run.id;
        self.change_ledger(&format!(
            "UPDATE runs SET state = '{state}', block_reason = NULL WHERE run_id = '{id}';
             DELETE FROM events WHERE run_id = '{id}' AND event_id =
                 (SELECT MAX(event_id) FROM events WHERE run_id = '{id}');"
        ))
    }

    /// Copy the rows of a run, which costs less than another run. `change` sets columns of `runs`.
    pub fn copy_run(&self, run: &Run, change: &str) -> Result<Run> {
        let id = format!("copy-{:02}", self.runs()?.len());
        let mut sql = String::new();
        for table in ["runs", "attempts", "events"] {
            let change = if table == "runs" {
                format!(", created_at = strftime('%Y-%m-%dT%H:%M:%f000+00:00', 'now'){change}")
            } else {
                String::new()
            };
            sql += &format!(
                "CREATE TEMP TABLE copied AS SELECT * FROM {table} WHERE run_id = '{}';
                 UPDATE copied SET run_id = '{id}'{change};
                 INSERT INTO {table} SELECT * FROM copied;
                 DROP TABLE copied;\n",
                run.id
            );
        }
        self.change_ledger(&sql)?;
        self.run(&id)
    }

    /// Give a second repo id the same repository, so that two runs can work at the same time.
    pub fn add_repo(&self, id: &str) -> Result<()> {
        let mut config = self.config.clone();
        config["repo_id"] = json!(id);
        put(
            &self.home().join(format!("repos/{id}.toml")),
            &toml(&config),
        )
    }

    /// Make the ledger from the SQL text of another version.
    pub fn make_ledger(&self, sql: &str) -> Result<()> {
        ledger::make(&self.ledger(), sql)
    }

    pub fn remove_ledger(&self) -> Result<()> {
        for end in ["", "-wal", "-shm"] {
            let path = self.home().join(format!("ledger.db{end}"));
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    /// The rows that a query finds in a database.
    pub fn query(&self, database: &Path, query: &str) -> Result<Value> {
        Ok(json!(ledger::rows(database, query)?))
    }

    pub fn ledger(&self) -> PathBuf {
        self.home().join("ledger.db")
    }

    pub fn runs(&self) -> Result<Vec<Run>> {
        let query = "SELECT * FROM runs ORDER BY created_at, run_id";
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        Ok(ledger::rows(&self.ledger(), query)?
            .iter()
            .map(|row| Run {
                id: text(&row["run_id"]),
                state: text(&row["state"]),
                branch: text(&row["branch_name"]),
                base: text(&row["base_sha"]),
                head: row["head_sha"].as_str().map(str::to_owned),
            })
            .collect())
    }

    pub fn run(&self, id: &str) -> Result<Run> {
        self.runs()?
            .into_iter()
            .find(|run| run.id == id)
            .with_context(|| format!("no run {id}"))
    }

    pub fn newest_run(&self) -> Result<Run> {
        self.runs()?.pop().context("the ledger has no run")
    }

    /// Wait until some step waits that did not wait before.
    pub fn wait_held(&mut self, started: &mut Started) -> Result<Held> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let mut found = Vec::new();
            for place in ["tmp", "home", "forge"] {
                find_markers(&self.root.join(place), &mut found);
            }
            for marker in found {
                // A step that went on has removed its marker by now.
                let Ok(text) = fs::read_to_string(&marker) else {
                    continue;
                };
                let pid = if cfg!(target_os = "linux") {
                    match host_pid_of_marker(&self.root, &self.home(), &marker) {
                        Ok(pid) => pid,
                        Err(error) => {
                            if Instant::now() >= deadline {
                                return Err(error);
                            }
                            sleep(Duration::from_millis(10));
                            continue;
                        }
                    }
                } else {
                    text.trim().parse()?
                };
                if self.seen_markers.insert((marker.clone(), pid)) {
                    return Ok(Held { pid, marker });
                }
            }
            if let Some(status) = started.child.try_wait()? {
                bail!(
                    "hstack {:?} ended with {status} before a step waited",
                    started.args
                );
            }
            ensure!(
                Instant::now() < deadline,
                "no step waited in {:?}",
                started.args
            );
            sleep(Duration::from_millis(10));
        }
    }

    /// A held worker writes its marker before hStack may have committed the attempt's first beat.
    /// Wait until the running attempt has its pid and heartbeat in the ledger.
    pub fn wait_for_beat(&self, held: &Held, started: &mut Started) -> Result<()> {
        let deadline = Instant::now() + PATIENCE;
        let query = "SELECT COUNT(*) AS found FROM attempts \
            WHERE status = 'running' AND pid IS NOT NULL AND heartbeat_at IS NOT NULL";
        loop {
            let rows = self.query(&self.ledger(), query)?;
            if rows[0]["found"].as_u64().unwrap_or(0) > 0 {
                return Ok(());
            }
            if let Some(status) = started.child.try_wait()? {
                bail!(
                    "hstack {:?} ended with {status} before the beat of worker {}",
                    started.args,
                    held.pid
                );
            }
            ensure!(
                Instant::now() < deadline,
                "no beat of worker {} in {:?}",
                held.pid,
                started.args
            );
            sleep(Duration::from_millis(10));
        }
    }

    /// Start a command, wait for the worker's first beat, and kill it when a step waits in it.
    pub fn kill_in_step_after_beat(&mut self, args: &[&str]) -> Result<Held> {
        let mut started = self.start(args)?;
        let held = self.wait_held(&mut started)?;
        self.wait_for_beat(&held, &mut started)?;
        started.kill()?;
        self.finish(started)?;
        Ok(held)
    }

    /// Start a command, and kill it when a step waits in it. Give the process of that step.
    pub fn kill_in_step(&mut self, args: &[&str]) -> Result<Held> {
        let mut started = self.start(args)?;
        let held = self.wait_held(&mut started)?;
        started.kill()?;
        self.finish(started)?;
        Ok(held)
    }
}

impl Held {
    /// The folder of the step that waits: the temporary folder of a command or a worker.
    pub fn folder(&self) -> &Path {
        self.marker.parent().unwrap_or(&self.marker)
    }

    /// Let a waiting worker go on.
    pub fn release(&self) -> Result<()> {
        Ok(fs::remove_file(&self.marker)?)
    }

    /// Check that a later command stopped the process.
    pub fn check_stopped(&self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(2);
        while alive(self.pid) {
            ensure!(
                Instant::now() < deadline,
                "the left-over process {} still runs",
                self.pid
            );
            sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

impl Started {
    pub fn kill(&mut self) -> Result<()> {
        Ok(self.child.kill()?)
    }

    /// Send a signal such as SIGTERM to the program that this scenario started.
    #[cfg(unix)]
    pub fn signal(&self, signal: i32) -> Result<()> {
        let pid = i32::try_from(self.child.id())
            .ok()
            .and_then(rustix::process::Pid::from_raw);
        let signal = rustix::process::Signal::from_named_raw(signal).context("unknown signal")?;
        Ok(rustix::process::kill_process(
            pid.context("no pid")?,
            signal,
        )?)
    }

    /// Wait for the end. The snapshot does not show this command.
    pub fn finish(mut self) -> Result<Done> {
        let deadline = Instant::now() + PATIENCE;
        let status = loop {
            if let Some(status) = self.child.try_wait()? {
                break status;
            }
            if Instant::now() > deadline {
                self.child.kill()?;
                bail!(
                    "hstack {:?} did not end within {} s",
                    self.args,
                    PATIENCE.as_secs()
                );
            }
            sleep(Duration::from_millis(5));
        };
        let text = |reader: JoinHandle<Vec<u8>>| -> Result<String> {
            let bytes = reader
                .join()
                .map_err(|_| anyhow!("cannot read the output"))?;
            Ok(String::from_utf8(bytes)?)
        };
        Ok(Done {
            args: self.args,
            exit: exit_of(status),
            stdout: text(self.stdout)?,
            stderr: text(self.stderr)?,
        })
    }
}

fn exit_of(status: ExitStatus) -> Value {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return json!(format!("signal {signal}"));
    }
    json!(status.code())
}

fn drain(stream: Option<impl Read + Send + 'static>) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stream) = stream {
            // A program that dies in the middle of a write leaves what it wrote.
            let _ = stream.read_to_end(&mut bytes);
        }
        bytes
    })
}

/// The host number of the process that holds `marker`. A process inside a cage sees only its own
/// process numbers, so the number written there is not used. Its host number is the one in the
/// child record that hStack wrote outside the cage.
fn host_pid_of_marker(root: &Path, home: &Path, marker: &Path) -> Result<i32> {
    #[cfg(target_os = "linux")]
    {
        let record_pid = |path: &Path| -> Option<i32> {
            let text = fs::read(path).ok()?;
            let value: Value = serde_json::from_slice(&text).ok()?;
            i32::try_from(value["pid"].as_i64()?).ok()
        };
        if let Some(attempt) = marker.parent().and_then(Path::parent)
            && let Ok(entries) = fs::read_dir(attempt)
        {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().ends_with(".child")
                    && let Some(pid) = record_pid(&entry.path())
                {
                    return Ok(pid);
                }
            }
        }
        if let Ok(entries) = fs::read_dir(home.join("runs")) {
            for entry in entries.flatten() {
                let run = entry.path();
                let recorded = fs::read(run.join("temporary-folders.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Vec<PathBuf>>(&bytes).ok());
                let owns = recorded
                    .is_some_and(|folders| folders.iter().any(|folder| marker.starts_with(folder)));
                if owns && let Some(pid) = record_pid(&run.join("command.child")) {
                    return Ok(pid);
                }
            }
        }
        // A forge and a login renewal run outside every cage, so their own numbers are the host's.
        if !marker.starts_with(home) && !marker.starts_with(root.join("tmp")) {
            return fs::read_to_string(marker)?
                .trim()
                .parse()
                .context("no pid in held");
        }
        bail!("no host process holds {}", marker.display())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (root, home);
        fs::read_to_string(marker)?
            .trim()
            .parse()
            .context("no pid in held")
    }
}

/// Whether a process still runs.
#[cfg(unix)]
pub fn alive(pid: i32) -> bool {
    rustix::process::Pid::from_raw(pid)
        .is_some_and(|pid| rustix::process::test_kill_process(pid).is_ok())
}

fn remove_if_there(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn put(path: &Path, text: &str) -> Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
}

/// A link, because macOS checks each new program file at its first start.
fn link(program: &Path, name: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    std::os::unix::fs::symlink(program, name)?;
    #[cfg(target_os = "linux")]
    if fs::hard_link(program, name).is_err() {
        fs::copy(program, name)?;
    }
    #[cfg(windows)]
    fs::copy(program, name.with_extension("exe"))?;
    Ok(())
}

fn find_markers(folder: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name == "held" {
            found.push(entry.path());
        } else if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && !["mirrors", "work", "node_modules", ".git"]
                .iter()
                .any(|skip| name == *skip)
        {
            find_markers(&entry.path(), found);
        }
    }
}
