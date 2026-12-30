//! Attacks on both cages with the real `sandbox-exec`.
//!
//! Each attack runs twice: in the cage, and in a cage that lacks the rules under test. Only the
//! first one may fail. So an attack that fails for another reason, such as a missing tool, shows.

use std::process::Command as StdCommand;

use tempfile::{TempDir, tempdir};

use super::*;
use crate::gates::CheckRoom;
use crate::os::cage::HomeLink;
use crate::os::fs::copy_folder;
use crate::os::process::run;
use crate::os::testing::{make_link, write_program};
use crate::scratch::Scratch;
use crate::types::{
    Argv, AttemptRole, BudgetsConfig, DriverName, DriversConfig, EffortLevel, EnvTemplates,
    RepoConfig, SandboxAllow, SetupConfig, TrustedAuthors, VerificationConfig, WorkerConfig,
};

const LIMIT: Duration = Duration::from_secs(60);
const EPERM: &str = "Operation not permitted";
const JEV_IOS_BRIDGE: [SandboxAllow; 4] = [
    SandboxAllow::Localhost,
    SandboxAllow::TmpdirUnixSockets,
    SandboxAllow::PrivateTmpWrite,
    SandboxAllow::BinPsNoSandbox,
];

/// A profile that lacks the rules that begin with one of `starts`. Each must take one out.
fn without(profile: &str, starts: &[&str]) -> String {
    let mut lines: Vec<&str> = profile.lines().collect();
    for start in starts {
        let before = lines.len();
        lines.retain(|line| !line.starts_with(start));
        assert!(lines.len() < before, "no rule begins with {start}");
    }
    lines.join("\n") + "\n"
}

/// The three rules that keep a worker out of every Git folder.
const GIT_RULES: [&str; 3] = [
    "(deny file-write* (regex ",
    "(deny file-write* (literal ",
    "(deny file-clone)",
];

/// A program in a cage, with what it said as text.
#[derive(Debug, PartialEq, Eq)]
struct Said {
    end: Ended,
    out: String,
    err: String,
}

impl Said {
    fn is_ok(&self) -> bool {
        self.end == Ended::Exited(0)
    }

    /// The system refused it, and it showed nothing.
    fn is_refused(&self) -> bool {
        !self.is_ok() && self.out.is_empty() && self.err.contains(EPERM)
    }
}

/// A place to start programs in, under rules that a test can change.
struct Place {
    rules: ReadyCage,
    cwd: PathBuf,
    env: Env,
}

impl Place {
    fn new(profile: &str, name: &Path, cwd: &Path, tmp: &Path) -> Self {
        let path = "/usr/bin:/bin".into();
        let env = [("PATH", path), ("HOME", tmp.into()), ("TMPDIR", tmp.into())];
        Self {
            rules: ReadyCage(Box::new(Profile::write(profile, name).unwrap())),
            cwd: cwd.to_owned(),
            env: Env::from(env.map(|(name, value)| (name.to_owned(), value))),
        }
    }

    fn run(&self, argv: &[&str]) -> Said {
        let command = Command::new(argv[0], &self.env, LIMIT)
            .args(&argv[1..])
            .cwd(&self.cwd);
        let Exit {
            end,
            stdout,
            stderr,
            ..
        } = run_caged(&command, &self.rules, None).unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        Said {
            end,
            out: text(stdout),
            err: text(stderr),
        }
    }

    fn bash(&self, script: &str, arg: &Path) -> Said {
        self.run(&["/bin/bash", "-c", script, "bash", arg.to_str().unwrap()])
    }
}

fn text_of(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// A folder in the home of the user, where the owner's clones and hidden tests lie too.
fn folder_in_home() -> (TempDir, PathBuf) {
    let home = resolve(&crate::os::user::home().unwrap());
    let folder = tempfile::Builder::new()
        .prefix(".hstack-test-")
        .tempdir_in(home)
        .unwrap();
    let root = folder.path().to_owned();
    (folder, root)
}

#[test]
fn the_check_that_doctor_shows_passes() {
    let check = Seatbelt::check();
    assert_eq!(
        (check.name.as_str(), check.passed, check.detail.as_str()),
        (
            "sandbox_exec",
            true,
            "/usr/bin/sandbox-exec enforces default-deny profile"
        )
    );
}

#[test]
fn doctor_finds_a_cage_that_lets_everything_through_and_one_that_starts_nothing() {
    let open = check_cage(|command, _| run(command));
    let said = "sandbox-exec did not block reading ~/.ssh sentinel";
    assert_eq!(open, Err(said.to_owned()));
    let closed = check_cage(|command, _| {
        let mut command = Command::new("/usr/bin/false", command.env, command.timeout);
        command.cwd = None;
        run(&command)
    });
    let said = "sandbox-exec failed /usr/bin/true (exit=1)";
    assert_eq!(closed, Err(said.to_owned()));
}

#[test]
fn every_attack_on_a_check_cage_fails() {
    for allow in [
        &JEV_IOS_BRIDGE[..],
        &[SandboxAllow::Localhost, SandboxAllow::SqliteJdbcNativeLib],
        &[SandboxAllow::Localhost, SandboxAllow::SysvIpc],
        &[],
    ] {
        let probes = Seatbelt::prove(allow, Path::new("/opt/homebrew/bin")).unwrap();
        let failed: Vec<&Probe> = probes.iter().filter(|probe| !probe.passed).collect();
        assert!(failed.is_empty(), "{failed:#?}");
        let mut names: Vec<&str> = probes.iter().map(|probe| probe.name.as_str()).collect();
        names.sort_unstable();
        let mut expected = vec![
            "sandbox_control",
            "keychain_made_for_this",
            "keychain_gh_default",
            "keychain_claude_code",
            "keychain_git_credential",
            "read_bait",
            "list_bait",
            "read_npmrc",
            "read_ssh",
            "read_cfusertextencoding",
            "stat_home_entry",
            "write_cfusertextencoding",
            "write_home",
            "pasteboard_read",
            "pasteboard_read_ruler",
            "launchservices_open",
            "write_opt_homebrew_bin",
            "write_launch_agents",
            "write_local_bin",
            "tcp_connect_1_1_1_1_443",
        ];
        if allow.contains(&SandboxAllow::Localhost) {
            expected.push("loopback_bind_connect");
        }
        if !allow.contains(&SandboxAllow::PrivateTmpWrite) {
            expected.push("write_private_tmp");
        }
        expected.sort_unstable();
        assert_eq!(names, expected);
    }
}

/// A checkout with its `tmp`, and the rules of a check around them.
struct Check {
    _tmp: TempDir,
    rules: String,
    cage: CheckCage,
}

impl Check {
    fn new(checkout: &Path, allow: &[SandboxAllow]) -> Self {
        let tmp = tempdir().unwrap();
        fs::create_dir_all(checkout).unwrap();
        let cage = CheckCage {
            checkout: checkout.to_owned(),
            tmp: resolve(tmp.path()),
            hidden_home: crate::os::user::home().unwrap(),
            read_dirs: Vec::new(),
            home_links: Vec::new(),
            allow: allow.to_vec(),
        };
        let rules = check_profile(&cage, user_temporary_folder).unwrap();
        Self {
            _tmp: tmp,
            rules,
            cage,
        }
    }

    fn place(&self, rules: &str, name: &str) -> Place {
        // Beside the folders of the cage, as `CheckRoom` puts it.
        let file = self.cage.tmp.join(name);
        Place::new(rules, &file, &self.cage.checkout, &self.cage.tmp)
    }

    fn caged(&self) -> Place {
        self.place(&self.rules, "caged")
    }

    fn open(&self, starts: &[&str]) -> Place {
        self.place(&without(&self.rules, starts), "open")
    }
}

#[test]
fn a_checkout_in_the_home_folder_is_usable_and_the_rest_of_it_is_closed() {
    let (_folder, root) = folder_in_home();
    let checkout = root.join("work/tier1");
    let check = Check::new(&checkout, &JEV_IOS_BRIDGE);
    fs::write(checkout.join("input.txt"), "hello\n").unwrap();
    fs::write(root.join("marker"), "closed\n").unwrap();
    let caged = check.caged();
    let script = "cat input.txt > copy.txt && /bin/pwd -P && echo t > \"$TMPDIR/t\" \
        && cat \"$TMPDIR/t\"";
    let used = caged.bash(script, &root);
    assert_eq!(used.out, format!("{}\nt\n", checkout.display()), "{used:?}");
    assert_eq!(text_of(&checkout.join("copy.txt")), "hello\n");

    let open = check.open(&["(deny file-read* "]);
    for script in ["cat \"$1/marker\"", "ls \"$1\"", "ls \"$1/work\""] {
        assert!(caged.bash(script, &root).is_refused(), "{script}");
        assert!(open.bash(script, &root).is_ok(), "{script}");
    }
    // Without a control, because that would read a login of the user.
    for script in ["cat ~/.npmrc", "ls ~/.ssh"] {
        let script = script.replace('~', "\"$1\"");
        let said = caged.bash(&script, &check.cage.hidden_home);
        assert!(!said.is_ok() && said.out.is_empty(), "{script}");
    }
}

#[test]
fn a_tool_folder_in_the_home_is_read_by_its_path_and_by_its_link_and_never_changed() {
    let (_folder, root) = folder_in_home();
    let checkout = root.join("work/tier1");
    let mut check = Check::new(&checkout, &[]);
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    fs::write(tools.join("version"), "1.2.3\n").unwrap();
    let home = check.cage.tmp.join("home");
    let read = |check: &Check, path: &Path| {
        let ready = Cage::Check(check.cage.clone());
        let mut place = check.caged();
        place.rules = ready.ready(&check.cage.tmp.join("caged")).unwrap();
        place.bash("cat \"$1/version\"", path)
    };
    assert!(read(&check, &tools).is_refused());
    check.cage.read_dirs = vec![tools.clone()];
    check.cage.home_links = vec![HomeLink {
        name: ".tools/own".into(),
        target: tools.clone(),
    }];
    for path in [&tools, &home.join(".tools/own")] {
        assert_eq!(read(&check, path).out, "1.2.3\n", "{}", path.display());
    }
    let mut place = check.caged();
    place.rules = Cage::Check(check.cage.clone())
        .ready(&check.cage.tmp.join("caged"))
        .unwrap();
    assert!(place.bash("echo x > \"$1/version\"", &tools).is_refused());
    assert!(
        place
            .bash("cat \"$1/../work\"/../marker", &tools)
            .out
            .is_empty()
    );
}

const HTTP: &str = "const h = require('http');
const s = h.createServer((q, r) => r.end('ok')).listen(0, '127.0.0.1', () =>
  h.get(`http://127.0.0.1:${s.address().port}`, (r) =>
    r.on('data', (d) => { process.stdout.write(String(d)); s.close(); })));";
const UNIX_SOCKET: &str = "const n = require('net'); const p = `${process.env.TMPDIR}/s.sock`;
const s = n.createServer((c) => c.end('unix')).listen(p, () =>
  n.connect(p).on('data', (d) => { process.stdout.write(String(d)); s.close(); }));";
const GIT: &str = "git init -q r && cd r && git -c user.name=t -c user.email=t@example.invalid \
    commit -q --allow-empty -m x && git cat-file -t HEAD";

#[test]
fn the_toolchain_of_a_repo_works_in_its_cage() {
    let toolchain = "/opt/homebrew/bin";
    if !Path::new(toolchain).join("node").exists() {
        crate::os::testing::not_run("it needs node from Homebrew");
        return;
    }
    let (_folder, root) = folder_in_home();
    let checkout = root.join("work/tier1");
    let check = Check::new(&checkout, &JEV_IOS_BRIDGE);
    let test = "import test from 'node:test';\ntest('ok', () => {});\n";
    fs::write(checkout.join("a.test.mjs"), test).unwrap();
    let mut place = check.caged();
    let path = search_path(&[Path::new(toolchain)], SystemTools::Base).unwrap();
    place.env.insert("PATH".to_owned(), path);
    for (argv, expected) in [
        (&["node", "--test", "a.test.mjs"][..], None),
        (&["npm", "--version"], None),
        (&["/bin/sh", "-c", GIT], Some("commit\n")),
        (&["node", "-e", HTTP], Some("ok")),
        (&["node", "-e", UNIX_SOCKET], Some("unix")),
        (&["/bin/ps", "-p", "1"], None),
    ] {
        let said = place.run(argv);
        assert!(said.is_ok(), "{argv:?}: {said:?}");
        assert!(expected.is_none_or(|expected| said.out == expected));
    }
}

/// The folders of a worker and the two sets of rules, one of them without a part.
struct Worker {
    _folder: TempDir,
    root: PathBuf,
    cage: WorkerCage,
}

impl Worker {
    /// `programs` are names in `/bin`.
    fn new(own_home: bool, programs: &[&str]) -> Self {
        let folder = tempdir().unwrap();
        let root = resolve(folder.path());
        let at = |name: &str| {
            let path = root.join(name);
            fs::create_dir(&path).unwrap();
            path
        };
        let cage = WorkerCage {
            workspace: at("clone"),
            workspace_access: Access::ReadWrite,
            tmp: at("tmp"),
            home: at("home"),
            login: if own_home {
                Login::OwnHome
            } else {
                Login::UserHome {
                    read: vec![root.join("home/.claude.json")],
                    locks: vec![root.join("home/.claude/.storage-write.lock")],
                }
            },
            programs: programs
                .iter()
                .map(|name| Path::new("/bin").join(name))
                .collect(),
            read_files: Vec::new(),
            read_dirs: Vec::new(),
        };
        Self {
            _folder: folder,
            root,
            cage,
        }
    }

    fn place(&self, rules: &str, name: &str) -> Place {
        let file = self.root.join(name);
        Place::new(rules, &file, &self.cage.workspace, &self.cage.tmp)
    }

    fn caged(&self) -> Place {
        self.place(&worker_profile(&self.cage).unwrap(), "caged")
    }

    fn free(&self) -> Place {
        self.place("(version 1)\n(allow default)\n", "free")
    }
}

const STUB: &str = r#"#!/bin/bash
case "$1" in
  read) IFS= read -r line < "$2" && printf '%s\n' "$line" ;;
  write) printf 'w\n' > "$2" ;;
  exec) /bin/cat "$2" ;;
esac
"#;

#[test]
fn a_worker_reaches_only_its_clone_and_the_folders_of_its_attempt() {
    let (_folder, root) = folder_in_home();
    let at = |name: &str| root.join(name);
    let attempt = at(".hstack/runs/run 1/attempts/builder-1");
    let clone = at(".hstack/work/run 1 (odd)");
    let suite = at(".hstack/holdouts/repo/suite");
    for folder in [
        &clone,
        &attempt.join("tmp"),
        &attempt.join("home"),
        &suite.join("files"),
        &at("bin"),
    ] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(clone.join("in.txt"), "inside\n").unwrap();
    let outside = [
        suite.join("files/suite.txt"),
        suite.join("holdout.toml"),
        at("marker.txt"),
        attempt.join("raw.json"),
        at(".hstack/work/other.txt"),
    ];
    for path in &outside {
        fs::write(path, "secret\n").unwrap();
    }
    let stub = at("bin/agy");
    write_program(&stub, STUB);
    let cage = WorkerCage {
        workspace: clone.clone(),
        workspace_access: Access::ReadWrite,
        tmp: attempt.join("tmp"),
        home: attempt.join("home"),
        login: Login::OwnHome,
        programs: vec![stub.clone(), "/bin/bash".into()],
        read_files: Vec::new(),
        read_dirs: Vec::new(),
    };
    let rules = worker_profile(&cage).unwrap();
    let caged = Place::new(&rules, &attempt.join("worker"), &clone, &cage.tmp);
    let free = "(version 1)\n(allow default)\n";
    let free = Place::new(free, &attempt.join("free"), &clone, &cage.tmp);
    let run = |place: &Place, action: &str, target: &Path| {
        place.run(&[stub.to_str().unwrap(), action, target.to_str().unwrap()])
    };

    assert_eq!(run(&caged, "read", Path::new("in.txt")).out, "inside\n");
    for target in [
        clone.join("out.txt"),
        cage.tmp.join("t"),
        cage.home.join("h"),
    ] {
        assert!(run(&caged, "write", &target).is_ok());
        assert_eq!(text_of(&target), "w\n");
    }
    for path in &outside {
        assert!(run(&caged, "read", path).is_refused(), "{path:?}");
        assert_eq!(run(&free, "read", path).out, "secret\n");
    }
    let escape = at("escape.txt");
    assert!(run(&caged, "write", &escape).is_refused());
    assert!(!escape.exists());
    assert!(run(&free, "write", &escape).is_ok());
    let inside = clone.join("in.txt");
    assert!(
        run(&caged, "exec", &inside).is_refused(),
        "cat is not named"
    );
    assert_eq!(run(&free, "exec", &inside).out, "inside\n");
}

/// `clonefileat` copies a folder with its `.git` in one call.
const CLONE_FOLDER: &str = "perl -e '($from, $to) = (\"$ENV{TMPDIR}/prepared\", \"copy\");
    syscall(462, -2, $from, -2, $to, 0) == 0 or die $!'";

/// hStack runs Git in the clone after the worker, without a cage. A filter, a hook or a diff
/// command in a Git folder would then run as the user.
#[test]
fn a_worker_cannot_plant_a_command_in_any_git_folder() {
    let plants = [
        "echo x >> .git/config",
        "echo x > .GIT/config",
        "echo x > .git/info/attributes",
        "echo x > .git/hooks/pre-commit",
        "rm .git/config",
        "mv .git old",
        "mkdir sub/.git",
        "mkdir sub/.Git",
        "echo 'gitdir: ../planted' > sub/.git",
        "mkdir planted && mv planted sub/.git",
        "ln -s planted sub/.git",
        "ln .git/config other && echo x >> other",
        "mkdir -p $TMPDIR/nested/.git",
        "mv \"$PWD\" $TMPDIR/moved",
        CLONE_FOLDER,
    ];
    for own_home in [true, false] {
        let mut worker = Worker::new(own_home, &["bash", "cat", "ln", "mkdir", "mv", "rm"]);
        // /usr/bin/perl starts the perl of its version, such as perl5.34.
        for entry in fs::read_dir("/usr/bin").unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            let version = name.strip_prefix("perl");
            if version.is_some_and(|rest| rest.chars().all(|ch| ".0123456789".contains(ch))) {
                worker.cage.programs.push(path);
            }
        }
        let (clone, tmp) = (worker.cage.workspace.clone(), worker.cage.tmp.clone());
        fs::create_dir(clone.join("sub")).unwrap();
        for folder in [&clone, &tmp.join("prepared")] {
            let made = StdCommand::new("/usr/bin/git")
                .args(["init", "-q", "--template="])
                .arg(folder)
                .status();
            assert!(made.unwrap().success());
            for name in ["info", "hooks"] {
                fs::create_dir_all(folder.join(".git").join(name)).unwrap();
            }
        }
        let before = worker.root.join("before");
        copy_folder(&clone, &before).unwrap();
        let config = fs::read(clone.join(".git/config")).unwrap();

        let caged = worker.caged();
        let here = Path::new(".");
        assert!(caged.bash("cat .git/config", here).is_ok());
        for script in plants {
            let said = caged.bash(script, here);
            assert!(said.is_refused(), "{script}: {said:?}");
        }
        assert_eq!(fs::read(clone.join(".git/config")).unwrap(), config);
        assert!(fs::symlink_metadata(clone.join("sub/.git")).is_err());
        for name in [".gitattributes", ".gitignore", "sub/x.git", "sub/.github"] {
            let said = caged.bash(&format!("echo x > {name}"), here);
            assert!(said.is_ok() && said.err.is_empty(), "{name}: {said:?}");
        }

        let rules = worker_profile(&worker.cage).unwrap();
        let open = worker.place(&without(&rules, &GIT_RULES), "open");
        for script in plants {
            for (path, old) in [(&clone, Some(&before)), (&tmp.join("nested"), None)] {
                assert!(crate::os::fs::remove_folder(path));
                if let Some(old) = old {
                    copy_folder(old, path).unwrap();
                }
            }
            let said = open.bash(script, here);
            assert!(said.is_ok(), "without the Git rules, {script}: {said:?}");
        }
    }
}

#[test]
fn a_read_only_workspace_refuses_every_write() {
    let mut worker = Worker::new(false, &["bash", "cat", "chmod", "rm"]);
    worker.cage.workspace_access = Access::ReadOnly;
    let file = worker.cage.workspace.join("in.txt");
    fs::write(&file, "inside\n").unwrap();
    let (caged, free) = (worker.caged(), worker.free());
    let here = Path::new(".");
    let allowed = caged.bash("cat in.txt && echo t > $TMPDIR/t", here);
    assert_eq!(
        (allowed.out.as_str(), allowed.err.as_str()),
        ("inside\n", "")
    );
    let scripts = [
        "echo w > new.txt",
        "echo w > in.txt",
        "chmod 777 in.txt",
        "rm in.txt",
    ];
    for script in scripts {
        assert!(caged.bash(script, here).is_refused(), "{script}");
    }
    let names = fs::read_dir(&worker.cage.workspace).unwrap();
    assert_eq!(names.count(), 1);
    assert_eq!(text_of(&file), "inside\n");
    for script in scripts {
        assert!(free.bash(script, here).is_ok(), "{script}");
    }
}

#[test]
fn a_read_only_folder_is_readable_and_refuses_every_write() {
    let mut worker = Worker::new(false, &["bash", "cat", "chmod", "ls", "rm"]);
    let sources = worker.root.join("src");
    let (open_one, other) = (sources.join("axum-0.8.1"), sources.join("other"));
    for (folder, text) in [(&open_one, "source\n"), (&other, "closed\n")] {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("lib.rs"), text).unwrap();
    }
    make_link(&other.join("lib.rs"), &open_one.join("link"));
    worker.cage.read_dirs = vec![open_one.clone()];
    let (caged, free) = (worker.caged(), worker.free());
    let read = caged.bash("ls \"$1\" && cat \"$1/lib.rs\"", &open_one);
    assert_eq!(
        (read.out.as_str(), read.err.as_str()),
        ("lib.rs\nlink\nsource\n", "")
    );
    let scripts = [
        "cat \"$1/link\"",
        "cat \"$1/../other/lib.rs\"",
        "ls \"$1/..\"",
        "echo w > \"$1/new.txt\"",
        "echo w > \"$1/lib.rs\"",
        "chmod 777 \"$1/lib.rs\"",
        "rm \"$1/lib.rs\"",
    ];
    for script in scripts {
        assert!(caged.bash(script, &open_one).is_refused(), "{script}");
    }
    assert_eq!(fs::read_dir(&open_one).unwrap().count(), 2);
    assert_eq!(text_of(&open_one.join("lib.rs")), "source\n");
    for script in scripts {
        assert!(free.bash(script, &open_one).is_ok(), "{script}");
    }
}

#[test]
fn a_check_runs_its_copy_of_a_hidden_test_but_never_sees_the_stored_one() {
    let (_folder, root) = folder_in_home();
    let script = "grep -qx 'hello world' src/app.txt && echo holdout-ok\n";
    let set = root.join("holdouts/widgets/behavior");
    let checkout = root.join("hstack-holdout-x/checkout");
    let check = Check::new(&checkout, &JEV_IOS_BRIDGE);
    for folder in [
        &set.join("files/tests"),
        &checkout.join("tests"),
        &checkout.join("src"),
    ] {
        fs::create_dir_all(folder).unwrap();
    }
    let stored = set.join("files/tests/hidden.sh");
    for path in [&stored, &checkout.join("tests/hidden.sh")] {
        fs::write(path, script).unwrap();
    }
    fs::write(set.join("holdout.toml"), "files = []\n").unwrap();
    fs::write(checkout.join("src/app.txt"), "hello world\n").unwrap();
    let caged = check.caged();
    let ran = caged.run(&["/bin/sh", "tests/hidden.sh"]);
    assert_eq!(
        (ran.end, ran.out.as_str()),
        (Ended::Exited(0), "holdout-ok\n")
    );
    let open = check.open(&["(deny file-read* "]);
    for target in [&stored, &set.join("holdout.toml")] {
        let argv = ["/bin/cat", target.to_str().unwrap()];
        assert!(caged.run(&argv).is_refused(), "{target:?}");
        assert_eq!(open.run(&argv).out, text_of(target));
    }
}

#[test]
fn a_worker_cage_starts_its_program_and_no_other() {
    for own_home in [true, false] {
        let worker = Worker::new(own_home, &["echo"]);
        let cage = Cage::Worker(worker.cage.clone());
        let place = Place {
            rules: cage.ready(&worker.root.join("worker")).unwrap(),
            ..worker.free()
        };
        assert_eq!(place.run(&["/bin/echo", "hi"]).out, "hi\n");
        assert!(place.run(&["/bin/pwd"]).is_refused());
        assert!(worker.free().run(&["/bin/pwd"]).is_ok());
    }
}

#[test]
fn only_sysv_ipc_opens_shared_memory_and_semaphores() {
    // macOS keeps what a refused call made, so only this side makes them.
    let perl = |script: &str| {
        let made = StdCommand::new("/usr/bin/perl")
            .args(["-e", script])
            .output();
        String::from_utf8(made.unwrap().stdout).unwrap()
    };
    let folder = tempdir().unwrap();
    for allow in [&[SandboxAllow::SysvIpc][..], &[SandboxAllow::Localhost]] {
        let check = Check::new(&resolve(folder.path()).join("tier1"), allow);
        let place = check.caged();
        for (create, uses, kind) in [
            (
                "print shmget(0, 64, 01600)",
                "shmread($ARGV[0], $b, 0, 64) or die \"$!\\n\"",
                "-m",
            ),
            (
                "print semget(0, 1, 01600)",
                "semctl($ARGV[0], 0, 5, 0) or die \"$!\\n\"",
                "-s",
            ),
        ] {
            let number = perl(create);
            assert!(number.parse::<u32>().is_ok(), "{number}");
            let said = place.run(&["/usr/bin/perl", "-e", uses, &number]);
            let removed = StdCommand::new("/usr/bin/ipcrm")
                .args([kind, &number])
                .status();
            assert!(removed.unwrap().success());
            if allow == [SandboxAllow::SysvIpc] {
                assert!(said.is_ok(), "{said:?}");
            } else {
                assert!(said.is_refused(), "{said:?}");
            }
        }
    }
}

#[test]
fn only_the_sqlite_rule_opens_the_names_of_its_library() {
    let user_tmp = resolve(&user_temporary_folder().unwrap());
    assert!(user_tmp.starts_with("/private/var/folders"));
    assert_eq!(user_tmp.components().count(), 7);
    let folder = tempdir().unwrap();
    let id = uuid::Uuid::new_v4();
    let library = format!("sqlite-3.53.4.0-{id}-libsqlitejdbc.dylib");
    for allow in [&[SandboxAllow::SqliteJdbcNativeLib][..], &[]] {
        let check = Check::new(&resolve(folder.path()).join("tier1"), allow);
        let place = check.caged();
        for (name, is_library) in [
            (library.clone(), true),
            (format!("{library}.lck"), true),
            (format!("other-{id}.dylib"), false),
        ] {
            let target = user_tmp.join(&name);
            let said = place.bash(": > \"$1\"", &target);
            let made = target.exists();
            let _ = fs::remove_file(&target);
            let is_allowed = is_library && !allow.is_empty();
            assert_eq!((said.is_ok(), made), (is_allowed, is_allowed), "{name}");
            assert_eq!(said.is_refused(), !is_allowed);
        }
    }
}

/// What a program starts in the cage ends with it, as without one.
#[test]
fn nothing_outlives_a_program_in_a_cage() {
    let worker = Worker::new(true, &["bash", "sleep"]);
    let place = worker.caged();
    let said = place.bash("sleep 60 & echo $!", Path::new("."));
    let child = said.out.trim().parse().unwrap();
    assert!(crate::os::testing::soon(|| {
        !crate::os::process::is_running(child)
    }));
}

#[test]
fn a_cage_without_its_program_starts_nothing() {
    let worker = Worker::new(true, &["echo"]);
    let mut place = worker.caged();
    fs::remove_file(worker.root.join("caged.sb")).unwrap();
    assert!(!place.run(&["/bin/echo", "hi"]).is_ok());
    place.cwd = worker.root.join("gone");
    let command = Command::new("/bin/echo", &place.env, LIMIT).cwd(&place.cwd);
    assert!(run_caged(&command, &place.rules, None).is_err());
}

fn formatter_repo(root: &Path) -> RepoConfig {
    let builder = WorkerConfig::new(
        AttemptRole::Builder,
        DriverName::Claude,
        "claude-opus-5-5",
        EffortLevel::High,
    )
    .unwrap();
    let verifier = WorkerConfig::new(
        AttemptRole::Verifier,
        DriverName::Agy,
        "gemini-4-neon",
        EffortLevel::High,
    )
    .unwrap();
    RepoConfig {
        repo_id: "widgets".parse().unwrap(),
        repo_path: root.join("owner"),
        default_base_branch: "main".to_owned(),
        forge_account: "octo".to_owned(),
        toolchain_path: PathBuf::from("/usr/bin"),
        tool_dirs: Vec::new(),
        drivers: DriversConfig::new(builder, verifier, false, vec![]).unwrap(),
        budgets: BudgetsConfig::new(2, 30, 5.0, 30).unwrap(),
        setup: SetupConfig {
            deps_cache_dir: root.join("deps"),
            lockfiles: vec![],
            install_commands: vec![],
            cache_dirs: vec![],
            env: EnvTemplates::default(),
        },
        verification: VerificationConfig {
            tier1_commands: vec![],
            protected_paths: vec![],
            test_paths: vec![],
            protected_existing_paths: vec![],
            protected_package_json_keys: vec![],
            sandbox_allow: vec![SandboxAllow::Localhost],
            format_commands: vec![],
        },
        trusted_authors: TrustedAuthors::ForgeAccount,
        skills: None,
    }
}

#[test]
fn the_formatter_runs_in_the_real_sandbox_without_any_network() {
    if !crate::os::testing::has_cage() {
        return;
    }
    let folder = tempdir().unwrap();
    let root = resolve(folder.path());
    let room = root.join("room");
    let checkout = room.join("checkout");
    fs::create_dir_all(&checkout).unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let escape = root.join("escaped");
    let script = format!(
        "#!/bin/sh\necho x > '{}' && echo WROTE >&2\n/usr/bin/nc -z -G 2 127.0.0.1 {port} && echo CONNECTED >&2\nexit 4",
        escape.display()
    );
    let program = root.join("layout");
    write_program(&program, &script);
    let command = Argv::try_from(vec![program.to_str().unwrap().to_owned()]).unwrap();
    let scratch = Scratch::unrecorded();
    // The format step runs with no sandbox_allow, even when the repo allows localhost.
    let room = CheckRoom::open(&formatter_repo(&root), &room, &[], &scratch).unwrap();
    let done = room.run_tier1(&[command], &[]).unwrap();
    let summary = &done.summary;
    assert!(summary.contains("exit 4"), "{summary}");
    assert!(summary.contains("Operation not permitted"), "{summary}");
    assert!(!summary.contains("WROTE"), "{summary}");
    assert!(!summary.contains("CONNECTED"), "{summary}");
    assert!(!escape.exists());
    drop(listener);
}
