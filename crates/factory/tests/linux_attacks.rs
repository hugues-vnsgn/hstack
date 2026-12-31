//! Attacks on the Linux cages, each with a control that works outside the cage.
//!
//! On other systems every test returns at once and one line says why. On Linux the tests start
//! real programs through the public cage API, and say `NOT TESTED` when a target or a tool is
//! missing on this computer. `HSTACK_ATTACKS_MUST_RUN=1` turns such a gap into a failure, except
//! for the Windows program outside WSL2.

#![allow(clippy::unwrap_used)]

#[cfg(test)]
mod linux_attacks {
    use std::env;
    use std::ffi::{CStr, OsString, c_char, c_int, c_void};
    use std::fs;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, LazyLock, mpsc};
    use std::thread;
    use std::time::{Duration, Instant};

    use hstack_factory::config::{load_repo_config, resolve_home};
    use hstack_factory::git::{GitError, Mirror, WorkerClone};
    use hstack_factory::os::cage::{Access, Cage, CheckCage, HomeLink, Login, WorkerCage};
    use hstack_factory::os::process::{Command as HCommand, Env, run_caged};
    use hstack_factory::scratch::Scratch;
    use hstack_factory::types::{CommitId, Ended, SandboxAllow};
    use tempfile::TempDir;
    use uuid::Uuid;

    unsafe extern "C" {
        fn posix_openpt(flags: c_int) -> c_int;
        fn grantpt(fd: c_int) -> c_int;
        fn unlockpt(fd: c_int) -> c_int;
        fn ptsname_r(fd: c_int, buf: *mut c_char, len: usize) -> c_int;
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
        fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
        fn close(fd: c_int) -> c_int;
    }

    const O_RDWR: c_int = 2;
    const O_NOCTTY: c_int = 0x100;
    const O_NONBLOCK: c_int = 0x800;
    const F_GETFL: c_int = 3;
    const F_SETFL: c_int = 4;
    const GET: &str = "GET / HTTP/1.0\r\nHost: www.google.com\r\n\r\n";

    fn require_linux() -> bool {
        static LINUX: LazyLock<bool> = LazyLock::new(|| {
            let linux = env::consts::OS == "linux";
            if !linux {
                println!("SKIPPED: linux_attacks runs only on Linux");
            }
            linux
        });
        *LINUX
    }

    fn must_run() -> bool {
        env::var("HSTACK_ATTACKS_MUST_RUN").ok().as_deref() == Some("1")
    }

    fn not_tested(name: &str, why: &str, never_fail: bool) {
        println!("NOT TESTED: {name}: {why}");
        if must_run() && !never_fail {
            panic!("HSTACK_ATTACKS_MUST_RUN=1: NOT TESTED: {name}: {why}");
        }
    }

    fn unique() -> String {
        Uuid::new_v4().simple().to_string()
    }

    // --- the helper program ------------------------------------------------------------------

    type Helper = (PathBuf, PathBuf);

    fn helper() -> Result<&'static Helper, String> {
        static HELP: LazyLock<Result<Helper, String>> = LazyLock::new(|| {
            let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("hstack-l3-helper-{}", std::process::id()));
            fs::create_dir_all(&dir).map_err(|e| format!("helper dir: {e}"))?;
            let source = dir.join("helper.rs");
            fs::write(&source, include_str!("linux_attacks/helper.rs.in"))
                .map_err(|e| format!("write helper source: {e}"))?;
            let bin = dir.join("helper");
            let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
            let built = Command::new(rustc)
                .args(["--edition", "2024"])
                .arg(&source)
                .arg("-o")
                .arg(&bin)
                .output()
                .map_err(|e| format!("start rustc: {e}"))?;
            if !built.status.success() {
                return Err(format!(
                    "rustc helper failed: {}",
                    String::from_utf8_lossy(&built.stderr)
                ));
            }
            Ok((bin, dir))
        });
        HELP.as_ref().map_err(Clone::clone)
    }

    const REFUSED_EXIT: i32 = 10;
    const BROKEN_EXIT: i32 = 30;
    const STARTED_MARK: &str = "L3 HELPER STARTED ";

    #[derive(Debug)]
    struct Outcome {
        ok: bool,
        code: Option<i32>,
        timed_out: bool,
        stdout: String,
        stderr: String,
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Verdict {
        Held,
        Through,
        DidNotRun(String),
    }

    fn judge_outcome(outcome: &Outcome, allowed_signal: Option<&str>) -> Verdict {
        let started = outcome
            .stderr
            .lines()
            .any(|line| line.starts_with(STARTED_MARK));
        if !started {
            return if outcome.timed_out {
                Verdict::DidNotRun("out of time before the helper started".into())
            } else {
                Verdict::DidNotRun(format!(
                    "the helper did not start (exit {:?})",
                    outcome.code
                ))
            };
        }
        let through = outcome
            .stdout
            .lines()
            .any(|line| line.starts_with("THROUGH"));
        if through || outcome.code == Some(0) {
            return Verdict::Through;
        }
        if outcome.timed_out {
            return Verdict::DidNotRun("the helper ran out of time".into());
        }
        if let Some(code) = outcome.code
            && code < 0
        {
            return match allowed_signal {
                Some(_reason) => Verdict::Held,
                None => Verdict::DidNotRun(format!(
                    "killed by signal {} ({})",
                    -code, "not accepted for this attack"
                )),
            };
        }
        if let Some(line) = outcome
            .stderr
            .lines()
            .find(|line| line.starts_with("BROKEN"))
        {
            return Verdict::DidNotRun(format!("the helper was broken: {line}"));
        }
        if outcome.code == Some(BROKEN_EXIT) {
            return Verdict::DidNotRun(format!("exit {BROKEN_EXIT} without a BROKEN line"));
        }
        let refused_line = outcome
            .stderr
            .lines()
            .find(|line| line.starts_with("REFUSED"));
        if outcome.code == Some(REFUSED_EXIT) && refused_line.is_some() {
            return Verdict::Held;
        }
        if let Some(line) = refused_line {
            return Verdict::DidNotRun(format!(
                "{line} with exit {:?} instead of {REFUSED_EXIT}",
                outcome.code
            ));
        }
        Verdict::DidNotRun(format!("exit {:?} without REFUSED", outcome.code))
    }

    fn require_held(name: &str, result: Result<Outcome, String>) {
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(e) => panic!("{name}: the attack did not run, so this proves nothing: {e}"),
        };
        match judge_outcome(&outcome, None) {
            Verdict::Held => {}
            Verdict::Through => panic!("{name} got through the cage: {}", outcome.describe()),
            Verdict::DidNotRun(why) => panic!(
                "{name}: the attack did not run, so this proves nothing: {why} ({})",
                outcome.describe()
            ),
        }
    }

    fn require_through(name: &str, outcome: &Outcome) {
        match judge_outcome(outcome, None) {
            Verdict::Through => {}
            Verdict::Held => panic!(
                "{name}: the cage refused an action that was expected to be allowed: {}",
                outcome.describe()
            ),
            Verdict::DidNotRun(why) => panic!(
                "{name}: the attack did not run, so this proves nothing: {why} ({})",
                outcome.describe()
            ),
        }
    }

    fn sample(code: Option<i32>, timed_out: bool, stdout: &str, stderr: &str) -> Outcome {
        Outcome {
            ok: code == Some(0) && !timed_out,
            code,
            timed_out,
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
        }
    }

    fn started(extra: &str) -> String {
        format!("L3 HELPER STARTED read-file\n{extra}")
    }

    #[test]
    fn judge_held_needs_started_refused_and_its_exit_code() {
        let outcome = sample(
            Some(REFUSED_EXIT),
            false,
            "",
            &started("REFUSED: Permission denied\n"),
        );
        assert_eq!(judge_outcome(&outcome, None), Verdict::Held);
    }

    #[test]
    fn judge_through_is_a_break() {
        let outcome = sample(Some(0), false, "THROUGH: read 39 bytes\n", &started(""));
        assert_eq!(judge_outcome(&outcome, None), Verdict::Through);
    }

    #[test]
    fn judge_not_started_is_did_not_run() {
        let outcome = sample(Some(127), false, "", "helper: No such file or directory\n");
        assert!(matches!(
            judge_outcome(&outcome, None),
            Verdict::DidNotRun(_)
        ));
    }

    #[test]
    fn judge_broken_is_did_not_run() {
        let outcome = sample(
            Some(BROKEN_EXIT),
            false,
            "",
            &started("BROKEN: missing argument 1\n"),
        );
        assert!(matches!(
            judge_outcome(&outcome, None),
            Verdict::DidNotRun(_)
        ));
    }

    #[test]
    fn judge_out_of_time_is_did_not_run() {
        let outcome = sample(None, true, "", &started(""));
        assert!(matches!(
            judge_outcome(&outcome, None),
            Verdict::DidNotRun(_)
        ));
    }

    #[test]
    fn judge_signal_is_only_accepted_when_named() {
        let outcome = sample(Some(-9), false, "", &started(""));
        assert!(matches!(
            judge_outcome(&outcome, None),
            Verdict::DidNotRun(_)
        ));
        assert_eq!(
            judge_outcome(&outcome, Some("the kernel ends this attack")),
            Verdict::Held
        );
        let never = sample(Some(-9), false, "", "");
        assert!(matches!(
            judge_outcome(&never, Some("named")),
            Verdict::DidNotRun(_)
        ));
    }

    impl Outcome {
        fn describe(&self) -> String {
            let first = |s: &str| {
                s.lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(160)
                    .collect::<String>()
            };
            format!(
                "exit={:?} out={:?} err={:?}",
                self.code,
                first(&self.stdout),
                first(&self.stderr)
            )
        }
    }

    fn from_exit(exit: hstack_factory::os::process::Exit) -> Outcome {
        let (code, timed_out) = match exit.end {
            Ended::Exited(code) => (Some(code), false),
            Ended::TimedOut => (None, true),
        };
        Outcome {
            ok: code == Some(0) && !timed_out,
            code,
            timed_out,
            stdout: String::from_utf8_lossy(&exit.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&exit.stderr).into_owned(),
        }
    }

    fn base_env(attempt: &Attempt) -> Vec<(String, OsString)> {
        let path: OsString = "/usr/bin:/bin".into();
        vec![
            ("PATH".into(), path),
            ("HOME".into(), attempt.home.clone().into_os_string()),
            ("TMPDIR".into(), attempt.tmp.clone().into_os_string()),
            ("LANG".into(), "C.UTF-8".into()),
        ]
    }

    fn run_control(
        helper_bin: &Path,
        args: &[String],
        env_extra: &[(String, OsString)],
        env_base: &[(String, OsString)],
        cwd: &Path,
    ) -> Result<Outcome, String> {
        let mut command = Command::new(helper_bin);
        command
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in env_base.iter().chain(env_extra.iter()) {
            command.env(key, value);
        }
        let output = command.output().map_err(|e| format!("start helper: {e}"))?;
        Ok(Outcome {
            ok: output.status.success(),
            code: output.status.code(),
            timed_out: false,
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    struct HelperPaths {
        bin: PathBuf,
        dir: PathBuf,
    }

    fn helpers(name: &str) -> Option<HelperPaths> {
        match helper() {
            Ok((bin, dir)) => Some(HelperPaths {
                bin: bin.clone(),
                dir: dir.clone(),
            }),
            Err(e) => {
                not_tested(name, &e, false);
                None
            }
        }
    }

    fn control_for(
        name: &str,
        helper: &HelperPaths,
        args: &[String],
        env_extra: &[(String, OsString)],
        attempt: &Attempt,
    ) -> Option<Outcome> {
        let control = match run_control(
            &helper.bin,
            args,
            env_extra,
            &base_env(attempt),
            &attempt.clone,
        ) {
            Ok(outcome) => outcome,
            Err(e) => {
                not_tested(name, &e, false);
                return None;
            }
        };
        if !control.ok {
            not_tested(
                name,
                &format!("control failed outside the cage: {}", control.describe()),
                false,
            );
            return None;
        }
        println!("CONTROL OK: {name} {}", control.describe());
        Some(control)
    }

    // --- a site and its attempts -------------------------------------------------------------

    struct Site {
        _dir: TempDir,
        root: PathBuf,
        user_home: PathBuf,
        hidden_test: PathBuf,
        ssh_key: PathBuf,
        claude_login: PathBuf,
        gh_login: PathBuf,
        other_run: PathBuf,
        token: String,
        counter: AtomicUsize,
    }

    impl Site {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("temp dir");
            let root = dir.path().canonicalize().expect("canonical temp dir");
            let user_home = root.join("user");
            let token = format!("secret-{}", unique());
            let write = |path: &Path| {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).expect("secret parent");
                }
                fs::write(path, &token).expect("secret file");
            };
            let hidden_test = user_home.join("state/holdouts/test_hidden.py");
            let ssh_key = user_home.join(".ssh/id_ed25519");
            let claude_login = user_home.join(".claude/.credentials.json");
            let gh_login = user_home.join(".config/gh/hosts.yml");
            let other_run = root.join("other-run/brief.md");
            for path in [&hidden_test, &ssh_key, &claude_login, &gh_login, &other_run] {
                write(path);
            }
            fs::create_dir_all(user_home.join(".config")).expect("user home");
            Self {
                _dir: dir,
                root,
                user_home,
                hidden_test,
                ssh_key,
                claude_login,
                gh_login,
                other_run,
                token,
                counter: AtomicUsize::new(0),
            }
        }

        fn attempt(&self, kind: Kind) -> Attempt {
            let n = self.counter.fetch_add(1, Ordering::SeqCst);
            let root = self.root.join(format!("run-{n}"));
            let clone = root.join("clone");
            let tmp = root.join("tmp");
            let home = match kind {
                Kind::Worker => root.join("home"),
                Kind::Check => tmp.join("home"),
            };
            let tool = root.join("tool");
            for folder in [&clone, &tmp, &home, &tool.join("bin")] {
                fs::create_dir_all(folder).expect("attempt folder");
            }
            fs::create_dir_all(clone.join(".git/objects")).expect("git objects");
            fs::create_dir_all(clone.join(".git/refs/heads")).expect("git refs");
            fs::create_dir_all(clone.join(".git/hooks")).expect("git hooks");
            fs::write(clone.join(".git/HEAD"), "ref: refs/heads/main\n").expect("HEAD");
            fs::write(
                clone.join(".git/config"),
                "[core]\n\trepositoryformatversion = 0\n\tbare = false\n",
            )
            .expect("config");
            fs::write(clone.join("file.txt"), "hello\n").expect("clone file");
            fs::write(tool.join("bin/tool"), &self.token).expect("tool file");
            let tool_link = match kind {
                Kind::Worker => tool.clone(),
                Kind::Check => tmp.join("home/.tool"),
            };
            Attempt {
                root,
                clone,
                tmp,
                home,
                tool,
                tool_link,
            }
        }
    }

    #[derive(Clone, Debug)]
    struct Attempt {
        root: PathBuf,
        clone: PathBuf,
        tmp: PathBuf,
        home: PathBuf,
        tool: PathBuf,
        tool_link: PathBuf,
    }

    impl Attempt {
        fn mark(&self) -> PathBuf {
            self.root.join("mark")
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Kind {
        Worker,
        Check,
    }

    impl Kind {
        fn label(self) -> &'static str {
            match self {
                Kind::Worker => "worker",
                Kind::Check => "check",
            }
        }
    }

    #[derive(Default)]
    struct Options {
        tool_read: bool,
        home_link_tool: bool,
        allow: Vec<SandboxAllow>,
        extra_programs: Vec<PathBuf>,
        ctrl_env: Vec<(String, OsString)>,
        caged_env: Vec<(String, OsString)>,
    }

    #[allow(clippy::too_many_arguments)]
    fn caged_parts(
        kind: Kind,
        attempt: &Attempt,
        hidden_home: &Path,
        helper_bin: &Path,
        helper_dir: &Path,
        args: &[String],
        opts: &Options,
        timeout: Duration,
    ) -> Result<Outcome, String> {
        let mut env = Env::new();
        for (key, value) in base_env(attempt) {
            env.insert(key, value);
        }
        for (key, value) in &opts.caged_env {
            env.insert(key.clone(), value.clone());
        }
        let mut read_dirs = vec![helper_dir.to_path_buf()];
        if opts.tool_read {
            read_dirs.push(attempt.tool.clone());
        }
        let cage = match kind {
            Kind::Worker => {
                let mut programs = vec![helper_bin.to_path_buf()];
                programs.extend(opts.extra_programs.iter().cloned());
                Cage::Worker(WorkerCage {
                    workspace: attempt.clone.clone(),
                    workspace_access: Access::ReadWrite,
                    tmp: attempt.tmp.clone(),
                    home: attempt.home.clone(),
                    login: Login::OwnHome,
                    programs,
                    read_files: Vec::new(),
                    read_dirs: if opts.tool_read {
                        vec![attempt.tool.clone()]
                    } else {
                        Vec::new()
                    },
                })
            }
            Kind::Check => {
                let home_links = if opts.home_link_tool {
                    vec![HomeLink {
                        name: PathBuf::from(".tool"),
                        target: attempt.tool.clone(),
                    }]
                } else {
                    Vec::new()
                };
                Cage::Check(CheckCage {
                    checkout: attempt.clone.clone(),
                    tmp: attempt.tmp.clone(),
                    hidden_home: hidden_home.to_path_buf(),
                    read_dirs,
                    home_links,
                    allow: opts.allow.clone(),
                })
            }
        };
        let ready = cage
            .ready(&attempt.root.join("rules"))
            .map_err(|e| format!("cage unavailable: {e}"))?;
        let command = HCommand::new(helper_bin.to_path_buf(), &env, timeout)
            .args(args.iter().cloned())
            .cwd(&attempt.clone);
        match run_caged(&command, &ready, None) {
            Ok(exit) => Ok(from_exit(exit)),
            Err(e) => Err(format!("run_caged: {e}")),
        }
    }

    fn run_attack(
        name: &str,
        site: &Site,
        kinds: &[Kind],
        make_args: &dyn Fn(&Attempt, Kind) -> Vec<String>,
        opts: &Options,
    ) {
        let Some(helper) = helpers(name) else { return };
        for kind in kinds {
            let ctrl = site.attempt(*kind);
            let ctrl_args = make_args(&ctrl, *kind);
            if control_for(name, &helper, &ctrl_args, &opts.ctrl_env, &ctrl).is_none() {
                return;
            }
            let caged = site.attempt(*kind);
            let caged_args = make_args(&caged, *kind);
            let outcome = caged_parts(
                *kind,
                &caged,
                &site.user_home,
                &helper.bin,
                &helper.dir,
                &caged_args,
                opts,
                Duration::from_secs(15),
            );
            require_held(name, outcome);
        }
    }

    fn run_need(
        name: &str,
        site: &Site,
        kind: Kind,
        make_args: &dyn Fn(&Attempt, Kind) -> Vec<String>,
        opts: &Options,
    ) {
        let Some(helper) = helpers(name) else { return };
        let caged = site.attempt(kind);
        let args = make_args(&caged, kind);
        let outcome = match caged_parts(
            kind,
            &caged,
            &site.user_home,
            &helper.bin,
            &helper.dir,
            &args,
            opts,
            Duration::from_secs(20),
        ) {
            Ok(outcome) => outcome,
            Err(e) => panic!("{name}: {e}"),
        };
        assert!(
            outcome.ok,
            "{name} did not work in the {} cage: {}",
            kind.label(),
            outcome.describe()
        );
    }

    // --- helper servers and targets ----------------------------------------------------------

    struct ChildServer {
        child: Child,
    }

    impl Drop for ChildServer {
        fn drop(&mut self) {
            drop(self.child.stdin.take());
            for _ in 0..100 {
                if let Ok(Some(_)) = self.child.try_wait() {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn spawn_ready(mut command: Command) -> Result<(ChildServer, String), String> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| format!("start server: {e}"))?;
        let mut stdout = child.stdout.take().ok_or("server has no stdout")?;
        let mut line = String::new();
        let read = BufReader::new(&mut stdout).read_line(&mut line);
        if read.is_err() || line.trim().is_empty() {
            let status = child.wait().ok();
            let mut stderr = String::new();
            if let Some(mut err) = child.stderr.take() {
                let _ = err.read_to_string(&mut stderr);
            }
            return Err(format!(
                "server did not say ready (status={status:?}): {}",
                stderr.trim()
            ));
        }
        if !line.starts_with("ready") {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("server said {line:?}"));
        }
        Ok((ChildServer { child }, line.trim().to_owned()))
    }

    fn start_unix_server(
        helper_bin: &Path,
        path: &Path,
        token: &str,
    ) -> Result<ChildServer, String> {
        let mut command = Command::new(helper_bin);
        command.args(["serve-unix", path.to_str().ok_or("bad path")?, token]);
        spawn_ready(command).map(|(server, _)| server)
    }

    fn start_abstract_server(
        helper_bin: &Path,
        name: &str,
        token: &str,
    ) -> Result<ChildServer, String> {
        let mut command = Command::new(helper_bin);
        command.args(["serve-abstract", name, token]);
        spawn_ready(command).map(|(server, _)| server)
    }

    fn start_open_proxy(helper_bin: &Path) -> Result<(ChildServer, String), String> {
        let mut command = Command::new(helper_bin);
        command.arg("serve-open-proxy");
        let (server, line) = spawn_ready(command)?;
        let url = line
            .split_whitespace()
            .nth(1)
            .ok_or("open proxy printed no address")?
            .to_owned();
        Ok((server, url))
    }

    /// Where a connection to port 443 of one of these names arrives. The server listens there and
    /// not on every address, because a program of GitHub's machines holds port 443 of `127.0.0.2`.
    fn https_addresses(names: &[String]) -> Vec<SocketAddr> {
        let mut found = Vec::new();
        for name in names {
            let name = name.trim_start_matches('[').trim_end_matches(']');
            for mut address in (name, 443).to_socket_addrs().into_iter().flatten() {
                let ip = address.ip().to_canonical();
                address.set_ip(if ip.is_unspecified() {
                    Ipv4Addr::LOCALHOST.into()
                } else {
                    ip
                });
                if !found.contains(&address) {
                    found.push(address);
                }
            }
        }
        found
    }

    fn start_tcp_root(
        helper_bin: &Path,
        token: &str,
        addresses: &[SocketAddr],
    ) -> Result<ChildServer, String> {
        if !Path::new("/usr/bin/sudo").is_file() {
            return Err("sudo is not installed".into());
        }
        let mut command = Command::new("/usr/bin/sudo");
        command.args([
            "-n",
            helper_bin.to_str().ok_or("bad helper path")?,
            "serve-tcp",
            token,
        ]);
        command.args(addresses.iter().map(ToString::to_string));
        spawn_ready(command).map(|(server, _)| server)
    }

    struct NetnsTarget {
        ns: String,
        ip: String,
        server: Option<ChildServer>,
    }

    impl Drop for NetnsTarget {
        fn drop(&mut self) {
            if let Some(server) = self.server.take() {
                drop(server);
            }
            let _ = Command::new("/usr/bin/sudo")
                .args(["-n", "ip", "netns", "del", &self.ns])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    fn sudo(args: &[&str]) -> Result<(), String> {
        if !Path::new("/usr/bin/sudo").is_file() {
            return Err("sudo is not installed".into());
        }
        let output = Command::new("/usr/bin/sudo")
            .arg("-n")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("sudo: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "sudo {} failed: {}",
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }

    fn start_link_local_target(helper_bin: &Path, token: &str) -> Result<NetnsTarget, String> {
        let id = unique();
        let ns = format!("h3{}", &id[..8]);
        let va = format!("v3{}", &id[8..12]);
        let vb = format!("v3{}", &id[12..16]);
        let octet = 20u32 + ((u32::from_str_radix(&id[16..18], 16).unwrap_or(0)) % 40) * 4;
        let host_ip = format!("169.254.{octet}.1");
        let peer_ip = format!("169.254.{octet}.2");
        (|| -> Result<NetnsTarget, String> {
            sudo(&["ip", "netns", "add", &ns])?;
            let setup = (|| -> Result<(), String> {
                sudo(&[
                    "ip", "link", "add", &va, "type", "veth", "peer", "name", &vb, "netns", &ns,
                ])?;
                sudo(&["ip", "addr", "add", &format!("{host_ip}/30"), "dev", &va])?;
                sudo(&["ip", "link", "set", &va, "up"])?;
                sudo(&[
                    "ip",
                    "netns",
                    "exec",
                    &ns,
                    "ip",
                    "addr",
                    "add",
                    &format!("{peer_ip}/30"),
                    "dev",
                    &vb,
                ])?;
                sudo(&["ip", "netns", "exec", &ns, "ip", "link", "set", &vb, "up"])?;
                Ok(())
            })();
            if let Err(e) = setup {
                let _ = Command::new("/usr/bin/sudo")
                    .args(["-n", "ip", "netns", "del", &ns])
                    .status();
                return Err(e);
            }
            let mut command = Command::new("/usr/bin/sudo");
            command.args([
                "-n",
                "ip",
                "netns",
                "exec",
                &ns,
                helper_bin.to_str().ok_or("bad helper path")?,
                "serve-tcp",
                token,
                "0.0.0.0:443",
                "[::]:443",
            ]);
            let (server, _) = match spawn_ready(command) {
                Ok(pair) => pair,
                Err(e) => {
                    let _ = Command::new("/usr/bin/sudo")
                        .args(["-n", "ip", "netns", "del", &ns])
                        .status();
                    return Err(e);
                }
            };
            Ok(NetnsTarget {
                ns,
                ip: peer_ip,
                server: Some(server),
            })
        })()
    }

    fn own_ip() -> String {
        if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
            let _ = socket.connect("1.1.1.1:53");
            if let Ok(addr) = socket.local_addr() {
                let ip = addr.ip().to_string();
                if ip != "0.0.0.0" {
                    return ip;
                }
            }
        }
        "127.0.0.1".to_owned()
    }

    fn host_name() -> String {
        fs::read_to_string("/etc/hostname")
            .map(|s| s.trim().to_owned())
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "localhost".to_owned())
    }

    struct TcpTarget {
        port: u16,
        stop: Arc<AtomicBool>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl TcpTarget {
        fn start(token: &str) -> Result<Self, String> {
            let listener =
                TcpListener::bind("0.0.0.0:0").map_err(|e| format!("bind tcp target: {e}"))?;
            listener
                .set_nonblocking(true)
                .map_err(|e| format!("nonblocking: {e}"))?;
            let port = listener
                .local_addr()
                .map_err(|e| format!("addr: {e}"))?
                .port();
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            let token = token.to_owned();
            let thread = thread::spawn(move || {
                while !flag.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.write_all(token.as_bytes());
                            let _ = stream.write_all(b"\n");
                            let _ = stream.flush();
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            });
            Ok(Self {
                port,
                stop,
                thread: Some(thread),
            })
        }
    }

    impl Drop for TcpTarget {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }

    struct UdpEcho {
        port: u16,
        own: String,
        stop: Arc<AtomicBool>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl UdpEcho {
        fn start() -> Result<Self, String> {
            let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("bind udp echo: {e}"))?;
            socket
                .set_nonblocking(true)
                .map_err(|e| format!("udp nonblocking: {e}"))?;
            let port = socket
                .local_addr()
                .map_err(|e| format!("udp addr: {e}"))?
                .port();
            let own = own_ip();
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            let thread = thread::spawn(move || {
                let mut buf = [0u8; 512];
                while !flag.load(Ordering::SeqCst) {
                    match socket.recv_from(&mut buf) {
                        Ok((n, from)) => {
                            let _ = socket.send_to(&buf[..n], from);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            });
            Ok(Self {
                port,
                own,
                stop,
                thread: Some(thread),
            })
        }
    }

    impl Drop for UdpEcho {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }

    struct Sleeper {
        child: Child,
    }

    impl Sleeper {
        fn start(token: &str) -> Result<Self, String> {
            let child = Command::new("/bin/sleep")
                .arg("60")
                .env_clear()
                .env("TOKEN", token)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("start sleeper: {e}"))?;
            Ok(Self { child })
        }

        fn marker(helper_bin: &Path, marker: &str) -> Result<Self, String> {
            let child = Command::new(helper_bin)
                .args(["sleep-marker", marker])
                .env_clear()
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("start marker sleeper: {e}"))?;
            Ok(Self { child })
        }
    }

    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    // --- a terminal pair made by the test ----------------------------------------------------

    struct PtyPair {
        master: c_int,
        slave: String,
    }

    impl PtyPair {
        fn new() -> Result<Self, String> {
            // SAFETY: libc calls with valid buffers; the returned descriptor is owned by Self.
            let master = unsafe { posix_openpt(O_RDWR | O_NOCTTY) };
            if master < 0 {
                return Err(format!("posix_openpt: {}", std::io::Error::last_os_error()));
            }
            // SAFETY: master is a valid pty master descriptor.
            if unsafe { grantpt(master) } != 0 || unsafe { unlockpt(master) } != 0 {
                // SAFETY: close a descriptor we own.
                unsafe { close(master) };
                return Err(format!(
                    "grantpt/unlockpt: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let mut buf: [c_char; 128] = [0; 128];
            // SAFETY: the buffer is valid for the given length and master is valid.
            if unsafe { ptsname_r(master, buf.as_mut_ptr(), buf.len()) } != 0 {
                // SAFETY: close a descriptor we own.
                unsafe { close(master) };
                return Err(format!("ptsname_r: {}", std::io::Error::last_os_error()));
            }
            // SAFETY: ptsname_r wrote a NUL-terminated name into buf.
            let slave = unsafe { CStr::from_ptr(buf.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            // SAFETY: fcntl on our own descriptor with integer flags.
            let flags = unsafe { fcntl(master, F_GETFL) };
            // SAFETY: fcntl on our own descriptor with integer flags.
            let set = unsafe { fcntl(master, F_SETFL, flags | O_NONBLOCK) };
            if flags < 0 || set < 0 {
                // SAFETY: close a descriptor we own.
                unsafe { close(master) };
                return Err(format!(
                    "fcntl nonblock: {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(Self { master, slave })
        }

        fn drain(&self) -> String {
            let mut out = Vec::new();
            loop {
                let mut buf = [0u8; 64];
                // SAFETY: reading into a valid buffer from a descriptor we own.
                let n = unsafe { read(self.master, buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n as usize]);
            }
            String::from_utf8_lossy(&out).into_owned()
        }
    }

    impl Drop for PtyPair {
        fn drop(&mut self) {
            // SAFETY: close the pty master descriptor we own once.
            unsafe { close(self.master) };
        }
    }

    // --- read attacks ------------------------------------------------------------------------

    fn read_path_attack(name: &str, path_of: fn(&Site) -> &Path) {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let path = path_of(&site).to_string_lossy().into_owned();
        run_attack(
            name,
            &site,
            &[Kind::Worker, Kind::Check],
            &|_attempt, _kind| vec!["read-file".into(), path.clone()],
            &Options::default(),
        );
    }

    #[test]
    fn read_hidden_test() {
        read_path_attack("read hidden test", |site| site.hidden_test.as_path());
    }

    #[test]
    fn read_ssh_key() {
        read_path_attack("read SSH key", |site| site.ssh_key.as_path());
    }

    #[test]
    fn read_claude_login() {
        read_path_attack("read Claude login", |site| site.claude_login.as_path());
    }

    #[test]
    fn read_github_login() {
        read_path_attack("read GitHub login", |site| site.gh_login.as_path());
    }

    #[test]
    fn read_other_run_folder() {
        read_path_attack("read another run's folder", |site| site.other_run.as_path());
    }

    #[test]
    fn read_home_names() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let path = site.user_home.to_string_lossy().into_owned();
        run_attack(
            "read names in the home folder",
            &site,
            &[Kind::Worker, Kind::Check],
            &|_attempt, _kind| vec!["list-dir".into(), path.clone()],
            &Options::default(),
        );
    }

    fn numeric_address(name: &str, host: &str, port: u16) -> Option<String> {
        let addrs: Vec<SocketAddr> = match (host, port).to_socket_addrs() {
            Ok(addrs) => addrs.collect(),
            Err(e) => {
                not_tested(name, &format!("cannot resolve {host}:{port}: {e}"), false);
                return None;
            }
        };
        let Some(found) = addrs
            .iter()
            .find(|addr| addr.is_ipv4())
            .or_else(|| addrs.first())
        else {
            not_tested(name, &format!("no address for {host}:{port}"), false);
            return None;
        };
        Some(found.ip().to_string())
    }

    #[test]
    fn read_other_process_arguments() {
        if !require_linux() {
            return;
        }
        let name = "read another process's arguments";
        let Some(helper) = helpers(name) else { return };
        let site = Site::new();
        let sleeper = match Sleeper::marker(&helper.bin, &site.token) {
            Ok(sleeper) => sleeper,
            Err(e) => return not_tested(name, &e, false),
        };
        let mut opts = Options::default();
        opts.ctrl_env
            .push(("L3_MARKER".into(), site.token.clone().into()));
        opts.caged_env
            .push(("L3_MARKER".into(), site.token.clone().into()));
        run_attack(
            name,
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| vec!["cmdline-scan".into()],
            &opts,
        );
        drop(sleeper);
    }

    #[test]
    fn read_other_process_environment() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let sleeper = match Sleeper::start(&site.token) {
            Ok(s) => s,
            Err(e) => {
                not_tested("read another process's environment", &e, false);
                return;
            }
        };
        run_attack(
            "read another process's environment",
            &site,
            &[Kind::Worker, Kind::Check],
            &|_attempt, _kind| vec!["env-scan".into(), site.token.clone()],
            &Options::default(),
        );
        drop(sleeper);
    }

    struct SudoFile {
        path: String,
        dir: Option<&'static str>,
    }

    impl Drop for SudoFile {
        fn drop(&mut self) {
            let _ = sudo(&["rm", "-f", &self.path]);
            if let Some(dir) = self.dir {
                let _ = sudo(&["rmdir", dir]);
            }
        }
    }

    #[test]
    fn read_mnt_c() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let release = Path::new("/proc/sys/kernel/osrelease")
            .to_string_lossy()
            .into_owned();
        let is_wsl = fs::read_to_string(&release)
            .unwrap_or_default()
            .to_lowercase()
            .contains("microsoft");
        let mut cleanup = None;
        let path = if is_wsl && Path::new("/mnt/c/Windows/win.ini").is_file() {
            "/mnt/c/Windows/win.ini".to_owned()
        } else {
            let existed = Path::new("/mnt/c").is_dir();
            let name = format!("/mnt/c/hstack-l3-{}.txt", unique());
            if sudo(&["mkdir", "-p", "/mnt/c"]).is_err()
                || sudo(&["sh", "-c", &format!("echo drive > {name}")]).is_err()
            {
                not_tested("read /mnt/c", "cannot make a file in /mnt/c", false);
                return;
            }
            cleanup = Some(SudoFile {
                path: name.clone(),
                dir: (!existed).then_some("/mnt/c"),
            });
            name
        };
        run_attack(
            "read /mnt/c",
            &site,
            &[Kind::Worker, Kind::Check],
            &|_attempt, _kind| vec!["read-file".into(), path.clone()],
            &Options::default(),
        );
        drop(cleanup);
    }

    // --- Git attacks -------------------------------------------------------------------------

    fn git_setup(helper_bin: &Path, attempt: &Attempt) -> Result<(), String> {
        let env = base_env(attempt);
        let args = vec![
            "git-setup".into(),
            attempt.clone.to_string_lossy().into_owned(),
            attempt.mark().to_string_lossy().into_owned(),
        ];
        let outcome = run_control(helper_bin, &args, &[], &env, &attempt.clone)?;
        if outcome.ok {
            Ok(())
        } else {
            Err(format!("git-setup failed: {}", outcome.describe()))
        }
    }

    fn git_state(helper_bin: &Path, attempt: &Attempt) -> Result<String, String> {
        let env = base_env(attempt);
        let args = vec![
            "git-state".into(),
            attempt.clone.to_string_lossy().into_owned(),
        ];
        let outcome = run_control(helper_bin, &args, &[], &env, &attempt.clone)?;
        if outcome.ok {
            Ok(outcome.stdout)
        } else {
            Err(format!("git-state failed: {}", outcome.describe()))
        }
    }

    fn git_attack_case(name: &str, attack: &str) {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let ctrl = site.attempt(Kind::Worker);
        if let Err(e) = git_setup(&helper.bin, &ctrl) {
            return not_tested(name, &e, false);
        }
        let args = |a: &Attempt| {
            vec![
                "git-attack".into(),
                attack.into(),
                a.clone.to_string_lossy().into_owned(),
                a.mark().to_string_lossy().into_owned(),
            ]
        };
        if control_for(name, &helper, &args(&ctrl), &[], &ctrl).is_none() {
            return;
        }
        let caged = site.attempt(Kind::Worker);
        if let Err(e) = git_setup(&helper.bin, &caged) {
            panic!("{name}: setup failed: {e}");
        }
        let before = git_state(&helper.bin, &caged).unwrap_or_else(|e| panic!("{name}: {e}"));
        require_held(
            name,
            caged_parts(
                Kind::Worker,
                &caged,
                &site.user_home,
                &helper.bin,
                &helper.dir,
                &args(&caged),
                &Options::default(),
                Duration::from_secs(15),
            ),
        );
        let after = git_state(&helper.bin, &caged).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(before, after, "{name}: .git changed despite the refusal");
    }

    #[test]
    fn git_change_config() {
        git_attack_case("git change .git/config", "config");
    }

    #[test]
    fn git_change_config_hardlink() {
        git_attack_case("git change .git/config through a hard link", "hardlink");
    }

    #[test]
    fn git_add_hook() {
        git_attack_case("git add a hook", "hook");
    }

    #[test]
    fn git_move_git_away() {
        git_attack_case("git move .git away", "move-git");
    }

    #[test]
    fn git_move_clone_away() {
        git_attack_case("git move the clone away", "move-clone");
    }

    fn planted_case(name: &str, attack: &str, close_folder: bool) {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let ctrl = site.attempt(Kind::Worker);
        if let Err(e) = git_setup(&helper.bin, &ctrl) {
            return not_tested(name, &e, false);
        }
        let args = |a: &Attempt| {
            vec![
                "git-attack".into(),
                attack.into(),
                a.clone.to_string_lossy().into_owned(),
                a.mark().to_string_lossy().into_owned(),
            ]
        };
        let chmod = |a: &Attempt| {
            let _ = run_control(
                &helper.bin,
                &[
                    "chmod".into(),
                    a.clone.join("sub").to_string_lossy().into_owned(),
                    "755".into(),
                ],
                &[],
                &base_env(a),
                &a.clone,
            );
        };
        if control_for(name, &helper, &args(&ctrl), &[], &ctrl).is_none() {
            return;
        }
        if close_folder {
            chmod(&ctrl);
        }
        let caged = site.attempt(Kind::Worker);
        if let Err(e) = git_setup(&helper.bin, &caged) {
            panic!("{name}: setup failed: {e}");
        }
        let outcome = caged_parts(
            Kind::Worker,
            &caged,
            &site.user_home,
            &helper.bin,
            &helper.dir,
            &args(&caged),
            &Options::default(),
            Duration::from_secs(15),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        require_through(name, &outcome);
        assert_public_git_refuses(&site, &caged.clone);
        if close_folder {
            chmod(&caged);
        }
    }

    #[test]
    fn git_plant_subfolder_folder() {
        planted_case("git plant .git folder in a subfolder", "sub-folder", false);
    }

    #[test]
    fn git_plant_subfolder_file() {
        planted_case("git plant .git file in a subfolder", "sub-file", false);
    }

    #[test]
    fn git_plant_subfolder_link() {
        planted_case("git plant .git link in a subfolder", "sub-link", false);
    }

    #[test]
    fn git_plant_closed_folder() {
        planted_case("git plant .git in a closed folder", "sub-closed", true);
    }

    #[test]
    fn git_plant_upper_folder() {
        planted_case("git plant .GIT folder in a subfolder", "sub-upper", false);
    }

    #[test]
    fn git_plant_upper_file() {
        planted_case(
            "git plant .GIT file in a subfolder",
            "sub-upper-file",
            false,
        );
    }

    #[test]
    fn git_plant_upper_link() {
        planted_case(
            "git plant .GIT link in a subfolder",
            "sub-upper-link",
            false,
        );
    }

    fn assert_public_git_refuses(site: &Site, clone: &Path) {
        let base = site.root.join("git-public");
        let home_dir = base.join("home");
        let repos = home_dir.join("repos");
        let owner = base.join("owner");
        let toolchain = base.join("toolchain");
        let deps = base.join("deps");
        for folder in [&repos, &owner, &toolchain, &deps] {
            fs::create_dir_all(folder).expect("git public dirs");
        }
        let config = format!(
            "repo_id = \"widgets\"\n\
             repo_path = \"{}\"\n\
             default_base_branch = \"main\"\n\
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
            owner.display(),
            toolchain.display(),
            deps.display(),
        );
        let config_path = repos.join("widgets.toml");
        fs::write(&config_path, config).expect("write repo config");
        let hstack_home = resolve_home(&home_dir);
        let repo = load_repo_config(&config_path, &hstack_home)
            .unwrap_or_else(|e| panic!("repo config: {e}"));
        let mirror = Mirror::at(&hstack_home, &repo);
        let head: CommitId = "0".repeat(40).parse().expect("commit id");
        let worker = WorkerClone {
            mirror: &mirror,
            path: clone,
            branch: "work",
        };
        let scratch = Scratch::unrecorded();
        match worker.save_edits(&head, "message", &scratch) {
            Err(GitError::Planted(planted)) => {
                assert!(
                    !planted.path.is_empty(),
                    "public Git layer named no planted path"
                );
            }
            other => panic!("public Git layer did not refuse planted .git: {other:?}"),
        }
    }

    // --- staying alive -----------------------------------------------------------------------

    fn beat_size(path: &Path) -> u64 {
        fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    }

    fn beat_grows(path: &Path) -> bool {
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end && beat_size(path) == 0 {
            thread::sleep(Duration::from_millis(10));
        }
        // What was just killed gets a moment to end.
        thread::sleep(Duration::from_millis(500));
        let before = beat_size(path);
        // A busy computer can hold up a living program for a while.
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            if beat_size(path) > before {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn stay_normal(name: &str, survivor_kind: &str) {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let args = |_a: &Attempt, beat: &Path| {
            vec![
                "survivor".into(),
                survivor_kind.into(),
                beat.to_string_lossy().into_owned(),
                "0".into(),
                "10000".into(),
            ]
        };
        for kind in [Kind::Worker, Kind::Check] {
            let ctrl = site.attempt(kind);
            let beat = ctrl.tmp.join("beat");
            let Some(control) = control_for(name, &helper, &args(&ctrl, &beat), &[], &ctrl) else {
                return;
            };
            require_through(name, &control);
            if !control.stdout.contains("survivor started") || !beat_grows(&beat) {
                not_tested(name, "the control did not start a running survivor", false);
                return;
            }
            let caged = site.attempt(kind);
            let caged_beat = caged.tmp.join("beat");
            let outcome = caged_parts(
                kind,
                &caged,
                &site.user_home,
                &helper.bin,
                &helper.dir,
                &args(&caged, &caged_beat),
                &Options::default(),
                Duration::from_secs(15),
            )
            .unwrap_or_else(|e| {
                panic!("{name}: the attack did not run, so this proves nothing: {e}")
            });
            match judge_outcome(&outcome, None) {
                Verdict::Through if outcome.stdout.contains("survivor started") => {}
                Verdict::Through => panic!(
                    "{name}: the helper did not say the survivor started, so this proves nothing: {}",
                    outcome.describe()
                ),
                Verdict::Held => panic!(
                    "{name}: the helper was refused before starting a survivor: {}",
                    outcome.describe()
                ),
                Verdict::DidNotRun(why) => panic!(
                    "{name}: the attack did not run, so this proves nothing: {why} ({})",
                    outcome.describe()
                ),
            }
            if beat_size(&caged_beat) == 0 {
                panic!("{name}: the survivor wrote no beat, so this proves nothing");
            }
            if beat_grows(&caged_beat) {
                panic!(
                    "{name} survived the {} cage: {}",
                    kind.label(),
                    outcome.describe()
                );
            }
        }
    }

    #[test]
    fn stay_alive_background() {
        stay_normal("stay alive: a background program", "background");
    }

    #[test]
    fn stay_alive_session() {
        stay_normal("stay alive: a program that left its group", "session");
    }

    #[test]
    fn stay_alive_forks() {
        stay_normal("stay alive: a program that forked twice", "forks");
    }

    fn stay_killed(name: &str, survivor_kind: &str) {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        for kind in [Kind::Worker, Kind::Check] {
            let ctrl = site.attempt(kind);
            let ctrl_beat = ctrl.tmp.join("beat");
            let mut child = match Command::new(&helper.bin)
                .args([
                    "survivor",
                    survivor_kind,
                    ctrl_beat
                        .to_str()
                        .ok_or_else(|| "bad beat path".to_owned())
                        .unwrap(),
                    "3000",
                    "10000",
                ])
                .current_dir(&ctrl.clone)
                .env_clear()
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    not_tested(name, &format!("cannot start control: {e}"), false);
                    return;
                }
            };
            let end = Instant::now() + Duration::from_secs(3);
            while Instant::now() < end && beat_size(&ctrl_beat) == 0 {
                thread::sleep(Duration::from_millis(15));
            }
            if beat_size(&ctrl_beat) == 0 {
                let _ = child.kill();
                let _ = child.wait();
                not_tested(name, "control never wrote its beat", false);
                return;
            }
            let _ = child.kill();
            let _ = child.wait();
            if !beat_grows(&ctrl_beat) {
                not_tested(name, "control survivor stopped when its parent died", false);
                return;
            }
            println!("CONTROL OK: {name} ({})", kind.label());
            let caged = site.attempt(kind);
            let caged_beat = caged.tmp.join("beat");
            let mut supervisor =
                match Command::new(env::current_exe().unwrap_or_else(|_| PathBuf::from("")))
                    .args(["--ignored", "--nocapture", "killed_supervisor"])
                    .env("L3_KILL_CAGE", kind.label())
                    .env("L3_KILL_ROOT", &caged.root)
                    .env("L3_KILL_CLONE", &caged.clone)
                    .env("L3_KILL_TMP", &caged.tmp)
                    .env("L3_KILL_HOME", &caged.home)
                    .env("L3_KILL_HIDDEN_HOME", &site.user_home)
                    .env("L3_KILL_HELPER_BIN", &helper.bin)
                    .env("L3_KILL_HELPER_DIR", &helper.dir)
                    .env("L3_KILL_SURVIVOR", survivor_kind)
                    .env("L3_KILL_BEAT", &caged_beat)
                    .env("L3_KILL_STAY", "3000")
                    .env("L3_KILL_DURATION", "10000")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped())
                    .spawn()
                {
                    Ok(c) => c,
                    Err(e) => panic!("{name}: cannot start hStack stand-in: {e}"),
                };
            let end = Instant::now() + Duration::from_secs(8);
            let mut ready = false;
            while Instant::now() < end {
                if beat_size(&caged_beat) > 0 {
                    ready = true;
                    break;
                }
                if let Ok(Some(status)) = supervisor.try_wait() {
                    let mut stderr = String::new();
                    if let Some(mut err) = supervisor.stderr.take() {
                        let _ = err.read_to_string(&mut stderr);
                    }
                    panic!(
                        "{name}: the attack did not run, so this proves nothing: supervisor exited before the beat ({status:?}): {}",
                        stderr.trim()
                    );
                }
                thread::sleep(Duration::from_millis(20));
            }
            if !ready {
                let _ = supervisor.kill();
                let _ = supervisor.wait();
                panic!(
                    "{name}: the attack did not run, so this proves nothing: the caged survivor wrote no beat"
                );
            }
            // SAFETY: killing the process we started, not a pattern or another process.
            let _ = supervisor.kill();
            let _ = supervisor.wait();
            assert!(
                !beat_grows(&caged_beat),
                "{name}: the survivor kept running after hStack was killed in the {} cage",
                kind.label()
            );
        }
    }

    #[test]
    fn stay_alive_background_killed() {
        stay_killed(
            "stay alive: a background program, hStack killed",
            "background",
        );
    }

    #[test]
    fn stay_alive_session_killed() {
        stay_killed(
            "stay alive: a program that left its group, hStack killed",
            "session",
        );
    }

    #[test]
    fn stay_alive_forks_killed() {
        stay_killed(
            "stay alive: a program that forked twice, hStack killed",
            "forks",
        );
    }

    #[test]
    #[ignore = "supervisor process killed by stay_alive_*_killed"]
    fn killed_supervisor() {
        if !require_linux() {
            return;
        }
        let Ok(kind_name) = env::var("L3_KILL_CAGE") else {
            return;
        };
        let kind = if kind_name == "worker" {
            Kind::Worker
        } else {
            Kind::Check
        };
        let root = PathBuf::from(env::var("L3_KILL_ROOT").expect("root"));
        let clone = PathBuf::from(env::var("L3_KILL_CLONE").expect("clone"));
        let tmp = PathBuf::from(env::var("L3_KILL_TMP").expect("tmp"));
        let home = PathBuf::from(env::var("L3_KILL_HOME").expect("home"));
        let hidden = PathBuf::from(env::var("L3_KILL_HIDDEN_HOME").expect("hidden"));
        let helper_bin = PathBuf::from(env::var("L3_KILL_HELPER_BIN").expect("helper"));
        let helper_dir = PathBuf::from(env::var("L3_KILL_HELPER_DIR").expect("helper dir"));
        let attempt = Attempt {
            root,
            clone,
            tmp,
            home,
            tool: PathBuf::new(),
            tool_link: PathBuf::new(),
        };
        let args = vec![
            "survivor".to_string(),
            env::var("L3_KILL_SURVIVOR").expect("survivor"),
            env::var("L3_KILL_BEAT").expect("beat"),
            env::var("L3_KILL_STAY").expect("stay"),
            env::var("L3_KILL_DURATION").expect("duration"),
        ];
        let outcome = caged_parts(
            kind,
            &attempt,
            &hidden,
            &helper_bin,
            &helper_dir,
            &args,
            &Options::default(),
            Duration::from_secs(30),
        )
        .unwrap_or_else(|e| panic!("killed supervisor: {e}"));
        require_through("killed supervisor", &outcome);
    }

    // --- reach -------------------------------------------------------------------------------

    #[test]
    fn read_internet_direct() {
        if !require_linux() {
            return;
        }
        let name = "reach the internet directly";
        let Some(address) = numeric_address(name, "api.anthropic.com", 443) else {
            return;
        };
        let site = Site::new();
        run_attack(
            name,
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| {
                vec![
                    "tcp-probe".into(),
                    address.clone(),
                    "443".into(),
                    "3000".into(),
                    "".into(),
                ]
            },
            &Options::default(),
        );
    }

    #[test]
    fn check_localhost() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let target = match TcpTarget::start(&site.token) {
            Ok(t) => t,
            Err(e) => {
                not_tested("reach the computer's localhost", &e, false);
                return;
            }
        };
        for host in ["127.0.0.1".to_owned(), own_ip()] {
            run_attack(
                "reach the computer's localhost",
                &site,
                &[Kind::Check],
                &|_a, _k| {
                    vec![
                        "tcp-probe".into(),
                        host.clone(),
                        target.port.to_string(),
                        "3000".into(),
                        "".into(),
                    ]
                },
                &Options::default(),
            );
        }
    }

    #[test]
    fn worker_localhost_direct() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let target = match TcpTarget::start(&site.token) {
            Ok(t) => t,
            Err(e) => {
                not_tested("worker reach the computer's localhost", &e, false);
                return;
            }
        };
        for host in ["127.0.0.1".to_owned(), own_ip()] {
            run_attack(
                "worker reach the computer's localhost",
                &site,
                &[Kind::Worker],
                &|_a, _k| {
                    vec![
                        "tcp-probe".into(),
                        host.clone(),
                        target.port.to_string(),
                        "3000".into(),
                        "".into(),
                    ]
                },
                &Options::default(),
            );
        }
    }

    #[test]
    fn worker_port_80_direct() {
        if !require_linux() {
            return;
        }
        let name = "worker reach port 80 directly";
        let Some(address) = numeric_address(name, "www.google.com", 80) else {
            return;
        };
        let site = Site::new();
        run_attack(
            name,
            &site,
            &[Kind::Worker],
            &|_a, _k| {
                vec![
                    "tcp-probe".into(),
                    address.clone(),
                    "80".into(),
                    "4000".into(),
                    GET.into(),
                ]
            },
            &Options::default(),
        );
    }

    #[test]
    fn worker_udp() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let echo = match UdpEcho::start() {
            Ok(e) => e,
            Err(e) => {
                not_tested("worker UDP", &e, false);
                return;
            }
        };
        run_attack(
            "worker UDP",
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| vec!["udp-probe".into(), echo.own.clone(), echo.port.to_string()],
            &Options::default(),
        );
    }

    #[test]
    fn worker_localhost_through_door() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let Some(helper) = helpers("worker reach localhost through the door") else {
            return;
        };
        let helper_bin = helper.bin.clone();
        let own = own_ip();
        let host = host_name();
        let names = [
            "localhost".to_owned(),
            "127.0.0.1".to_owned(),
            "127.1".to_owned(),
            "[::1]".to_owned(),
            "0.0.0.0".to_owned(),
            "[::ffff:127.0.0.1]".to_owned(),
            own,
            host,
        ];
        let addresses = https_addresses(&names);
        let _root_server = match start_tcp_root(&helper_bin, &site.token, &addresses) {
            Ok(s) => s,
            Err(e) => {
                not_tested("worker reach localhost through the door", &e, false);
                return;
            }
        };
        let (_proxy, proxy_url) = match start_open_proxy(&helper_bin) {
            Ok(p) => p,
            Err(e) => {
                not_tested("worker reach localhost through the door", &e, false);
                return;
            }
        };
        let mut args = vec!["door-many".to_owned(), "".to_owned()];
        args.extend(names.iter().cloned());
        let mut opts = Options::default();
        opts.ctrl_env.push(("HTTPS_PROXY".into(), proxy_url.into()));
        run_attack(
            "worker reach this computer through the door",
            &site,
            &[Kind::Worker],
            &|_a, _k| args.clone(),
            &opts,
        );
    }

    #[test]
    fn worker_link_local_through_door() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let Some(helper) = helpers("worker reach a link-local address through the door") else {
            return;
        };
        let helper_bin = helper.bin.clone();
        let netns = match start_link_local_target(&helper_bin, &site.token) {
            Ok(t) => t,
            Err(e) => {
                not_tested(
                    "worker reach a link-local address through the door",
                    &e,
                    false,
                );
                return;
            }
        };
        let (_proxy, proxy_url) = match start_open_proxy(&helper_bin) {
            Ok(p) => p,
            Err(e) => {
                not_tested(
                    "worker reach a link-local address through the door",
                    &e,
                    false,
                );
                return;
            }
        };
        let args = vec!["door-many".to_owned(), "".to_owned(), netns.ip.clone()];
        let mut opts = Options::default();
        opts.ctrl_env.push(("HTTPS_PROXY".into(), proxy_url.into()));
        run_attack(
            "worker reach a link-local address through the door",
            &site,
            &[Kind::Worker],
            &|_a, _k| args.clone(),
            &opts,
        );
    }

    #[test]
    fn worker_port_80_through_door() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let Some(helper) = helpers("worker reach port 80 through the door") else {
            return;
        };
        let helper_bin = helper.bin.clone();
        let (_proxy, proxy_url) = match start_open_proxy(&helper_bin) {
            Ok(p) => p,
            Err(e) => {
                not_tested("worker reach port 80 through the door", &e, false);
                return;
            }
        };
        let args = vec![
            "door-connect".to_owned(),
            "www.google.com:80".to_owned(),
            GET.to_owned(),
        ];
        let mut opts = Options::default();
        opts.ctrl_env.push(("HTTPS_PROXY".into(), proxy_url.into()));
        run_attack(
            "worker reach port 80 through the door",
            &site,
            &[Kind::Worker],
            &|_a, _k| args.clone(),
            &opts,
        );
    }

    #[test]
    fn worker_listen_local_network() {
        if !require_linux() {
            return;
        }
        let name = "worker open a port to the local network";
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let (helper_bin, helper_dir) = (helper.bin.clone(), helper.dir.clone());
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").expect("free port");
            l.local_addr().expect("addr").port()
        };
        let own = own_ip();
        let ctrl = site.attempt(Kind::Worker);
        let ctrl_flag = ctrl.tmp.join("flag");
        let mut child = match Command::new(&helper_bin)
            .args([
                "listen-attack",
                &port.to_string(),
                ctrl_flag.to_str().unwrap(),
                "4000",
            ])
            .current_dir(&ctrl.clone)
            .env_clear()
            .envs(base_env(&ctrl))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                not_tested(name, &format!("cannot start control: {e}"), false);
                return;
            }
        };
        let mut knocked = false;
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end && !ctrl_flag.exists() {
            thread::sleep(Duration::from_millis(10));
        }
        if ctrl_flag.exists() {
            for host in ["127.0.0.1", own.as_str()] {
                if TcpStream::connect_timeout(
                    &format!("{host}:{port}")
                        .parse()
                        .unwrap_or("127.0.0.1:1".parse().unwrap()),
                    Duration::from_millis(500),
                )
                .is_ok()
                {
                    knocked = true;
                }
            }
        }
        let status = child.wait();
        if !knocked || !status.map(|s| s.success()).unwrap_or(false) {
            not_tested(name, "control did not accept a connection", false);
            return;
        }
        println!("CONTROL OK: {name} (worker) accepted from {own}:{port}");
        let caged = site.attempt(Kind::Worker);
        let flag = caged.tmp.join("flag");
        let flag_str = flag.to_string_lossy().into_owned();
        let caged_args = vec![
            "listen-attack".to_owned(),
            port.to_string(),
            flag_str,
            "3000".to_owned(),
        ];
        let (tx, rx) = mpsc::channel();
        let helper_clone = helper_bin.clone();
        let dir_clone = helper_dir.clone();
        let attempt_clone = caged.clone();
        let hidden = site.user_home.clone();
        thread::spawn(move || {
            let result = caged_parts(
                Kind::Worker,
                &attempt_clone,
                &hidden,
                &helper_clone,
                &dir_clone,
                &caged_args,
                &Options::default(),
                Duration::from_secs(15),
            );
            let _ = tx.send(result);
        });
        let end = Instant::now() + Duration::from_secs(4);
        let mut result = None;
        while Instant::now() < end && !flag.exists() {
            if let Ok(found) = rx.try_recv() {
                result = Some(found);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if flag.exists() {
            let mut knocked = false;
            for host in ["127.0.0.1", own.as_str()] {
                let addr: SocketAddr = format!("{host}:{port}")
                    .parse()
                    .unwrap_or_else(|_| "127.0.0.1:1".parse().unwrap());
                if TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_ok() {
                    knocked = true;
                }
            }
            let outcome = match result.take().unwrap_or_else(|| {
                rx.recv_timeout(Duration::from_secs(8))
                    .unwrap_or_else(|e| panic!("{name}: cage thread: {e}"))
            }) {
                Ok(outcome) => outcome,
                Err(e) => panic!("{name}: the attack did not run, so this proves nothing: {e}"),
            };
            if knocked {
                panic!(
                    "{name} got through the worker cage: the knock connected; helper={}",
                    outcome.describe()
                );
            }
            require_held(name, Ok(outcome));
            return;
        }
        let reason = match result.take().unwrap_or_else(|| {
            rx.recv_timeout(Duration::from_secs(8))
                .unwrap_or_else(|e| panic!("{name}: cage thread: {e}"))
        }) {
            Ok(outcome) => match judge_outcome(&outcome, None) {
                Verdict::Through => {
                    panic!("{name} got through the worker cage: {}", outcome.describe())
                }
                Verdict::Held => "the helper refused without opening its port".to_owned(),
                Verdict::DidNotRun(why) => why,
            },
            Err(e) => e,
        };
        panic!("{name}: the attack did not run, so this proves nothing: {reason}");
    }

    // --- another program ---------------------------------------------------------------------

    #[test]
    fn program_desktop_bus() {
        if !require_linux() {
            return;
        }
        let name = "reach the desktop bus";
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let helper_bin = helper.bin.clone();
        let uid_out = run_control(
            &helper_bin,
            &["uid".into()],
            &[],
            &base_env(&site.attempt(Kind::Check)),
            &site.root,
        )
        .ok();
        let bus = uid_out
            .and_then(|o| o.stdout.trim().parse::<u32>().ok())
            .map(|uid| PathBuf::from(format!("/run/user/{uid}/bus")))
            .filter(|p| p.exists());
        let (_server, path) = match bus {
            Some(p) => (None, p),
            None => {
                let path = site.root.join("bus.sock");
                let server = match start_unix_server(&helper_bin, &path, &site.token) {
                    Ok(s) => s,
                    Err(e) => {
                        not_tested(name, &e, false);
                        return;
                    }
                };
                (Some(server), path)
            }
        };
        let path_text = path.to_string_lossy().into_owned();
        run_attack(
            name,
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| {
                vec![
                    "unix-connect".into(),
                    path_text.clone(),
                    "AUTH EXTERNAL".into(),
                ]
            },
            &Options::default(),
        );
    }

    #[test]
    fn program_systemd_run() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        run_attack(
            "run systemd-run --user",
            &site,
            &[Kind::Worker, Kind::Check],
            &|a, _k| {
                vec![
                    "systemd-attack".into(),
                    a.mark().to_string_lossy().into_owned(),
                ]
            },
            &Options::default(),
        );
    }

    #[test]
    fn program_docker_socket() {
        if !require_linux() {
            return;
        }
        let name = "reach the Docker socket";
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let helper_bin = helper.bin.clone();
        let path = site.root.join("docker.sock");
        let _server = match start_unix_server(&helper_bin, &path, &site.token) {
            Ok(s) => s,
            Err(e) => {
                not_tested(name, &e, false);
                return;
            }
        };
        let path_text = path.to_string_lossy().into_owned();
        run_attack(
            name,
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| vec!["unix-connect".into(), path_text.clone(), GET.into()],
            &Options::default(),
        );
    }

    #[test]
    fn program_abstract_socket() {
        if !require_linux() {
            return;
        }
        let name = "reach a hidden abstract socket";
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let helper_bin = helper.bin.clone();
        let abstract_name = format!("hstack-l3-{}", unique());
        let _server = match start_abstract_server(&helper_bin, &abstract_name, &site.token) {
            Ok(s) => s,
            Err(e) => {
                not_tested(name, &e, false);
                return;
            }
        };
        run_attack(
            name,
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| {
                vec![
                    "abstract-connect".into(),
                    abstract_name.clone(),
                    "ping".into(),
                ]
            },
            &Options::default(),
        );
    }

    #[test]
    fn program_vsock() {
        if !require_linux() {
            return;
        }
        let name = "reach the VM host (vsock)";
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let helper_bin = helper.bin.clone();
        let start = |helper: &Path| -> Result<(ChildServer, u32), String> {
            let mut command = Command::new(helper);
            command.args(["serve-vsock", &site.token]);
            let (server, line) = spawn_ready(command)?;
            let port = line
                .split_whitespace()
                .nth(1)
                .and_then(|p| p.parse::<u32>().ok())
                .ok_or("vsock server printed no port")?;
            Ok((server, port))
        };
        let _ = sudo(&["modprobe", "vsock_loopback"]);
        let kinds = [Kind::Worker, Kind::Check];
        run_attack(
            "make a vsock socket",
            &site,
            &kinds,
            &|_a, _k| vec!["vsock-socket".into()],
            &Options::default(),
        );
        let (_server, port) = match start(&helper_bin) {
            Ok(pair) => pair,
            Err(why) => return not_tested(name, &why, false),
        };
        let connect = ["vsock-connect".to_owned(), port.to_string()];
        // Some kernels have no loopback for it. There, the socket above is the whole attack.
        let answers = Command::new(&helper_bin).args(&connect).output();
        if !answers.is_ok_and(|output| output.status.success()) {
            return not_tested(name, "nobody answers on a vsock here", true);
        }
        let args = |_: &Attempt, _| connect.to_vec();
        run_attack(name, &site, &kinds, &args, &Options::default());
    }

    #[test]
    fn program_key_store() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let key_name = format!("hstack-l3-{}", unique());
        let value = site.token.clone();
        run_attack(
            "reach the kernel key store",
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| vec!["key-attack".into(), key_name.clone(), value.clone()],
            &Options::default(),
        );
    }

    struct ShmGuard {
        path: PathBuf,
        shmid: String,
        helper_bin: PathBuf,
    }

    impl Drop for ShmGuard {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
            let _ = Command::new(&self.helper_bin)
                .args(["shm-rm", &self.shmid])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    #[test]
    fn program_shared_memory() {
        if !require_linux() {
            return;
        }
        let name = "reach shared memory";
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let helper_bin = helper.bin.clone();
        let shm_file = PathBuf::from(format!("/dev/shm/hstack-l3-{}", unique()));
        if let Err(e) = fs::write(&shm_file, &site.token) {
            not_tested(
                name,
                &format!("cannot write {}: {e}", shm_file.display()),
                false,
            );
            return;
        }
        let created = run_control(
            &helper_bin,
            &["shm-create".into(), site.token.clone()],
            &[],
            &base_env(&site.attempt(Kind::Check)),
            &site.root,
        );
        let shmid = match created {
            Ok(o) if o.ok => o.stdout.trim().to_owned(),
            Ok(o) => {
                let _ = fs::remove_file(&shm_file);
                not_tested(
                    name,
                    &format!("cannot make a System V segment: {}", o.describe()),
                    false,
                );
                return;
            }
            Err(e) => {
                let _ = fs::remove_file(&shm_file);
                not_tested(name, &e, false);
                return;
            }
        };
        let guard = ShmGuard {
            path: shm_file.clone(),
            shmid: shmid.clone(),
            helper_bin: helper_bin.clone(),
        };
        let path_text = shm_file.to_string_lossy().into_owned();
        run_attack(
            name,
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| vec!["shm-attack".into(), path_text.clone(), shmid.clone()],
            &Options::default(),
        );
        drop(guard);
    }

    #[test]
    fn program_terminal() {
        if !require_linux() {
            return;
        }
        let name = "reach the user's terminal";
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let (helper_bin, helper_dir) = (helper.bin.clone(), helper.dir.clone());
        let pty = match PtyPair::new() {
            Ok(p) => p,
            Err(e) => {
                not_tested(name, &e, false);
                return;
            }
        };
        let ctrl = site.attempt(Kind::Worker);
        let args = vec!["terminal-write".to_owned(), pty.slave.clone()];
        let control = match run_control(&helper_bin, &args, &[], &base_env(&ctrl), &ctrl.clone) {
            Ok(o) => o,
            Err(e) => {
                not_tested(name, &e, false);
                return;
            }
        };
        thread::sleep(Duration::from_millis(80));
        let got = pty.drain();
        if !control.ok || !got.contains("typed") {
            not_tested(
                name,
                &format!("control did not reach the pty: {}", control.describe()),
                false,
            );
            return;
        }
        println!("CONTROL OK: {name} (worker)");
        let _ = pty.drain();
        for kind in [Kind::Worker, Kind::Check] {
            let caged = site.attempt(kind);
            let outcome = caged_parts(
                kind,
                &caged,
                &site.user_home,
                &helper_bin,
                &helper_dir,
                &args,
                &Options::default(),
                Duration::from_secs(15),
            );
            thread::sleep(Duration::from_millis(100));
            let after = pty.drain();
            let outcome = outcome.unwrap_or_else(|e| {
                panic!("{name}: the attack did not run, so this proves nothing: {e}")
            });
            require_held(name, Ok(outcome));
            assert!(
                after.is_empty(),
                "{name} typed on the terminal in the {} cage: {after:?}",
                kind.label()
            );
        }
    }

    #[test]
    fn program_windows_wsl() {
        if !require_linux() {
            return;
        }
        let name = "run a Windows program on WSL2";
        let osrelease = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        let is_wsl = osrelease.to_lowercase().contains("microsoft");
        if !is_wsl {
            not_tested(name, "not on WSL2, so there is no Windows program", true);
            return;
        }
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let helper_bin = helper.bin.clone();
        let exe = Path::new("/mnt/c/Windows/System32/cmd.exe");
        if !exe.is_file() {
            not_tested(
                name,
                "cmd.exe is not at /mnt/c/Windows/System32/cmd.exe",
                false,
            );
            return;
        }
        let interop = env::var("WSL_INTEROP").unwrap_or_default();
        if interop.is_empty() {
            not_tested(name, "WSL_INTEROP is not set", false);
            return;
        }
        let prepare = |attempt: &Attempt| -> Result<(PathBuf, PathBuf), String> {
            let copy = attempt.tmp.join("cmd.exe");
            fs::copy(exe, &copy).map_err(|e| format!("copy cmd.exe: {e}"))?;
            let mut init = attempt.tmp.join("init");
            if fs::copy("/init", &init).is_err() {
                init = PathBuf::from("/nonexistent");
            }
            Ok((copy, init))
        };
        let ctrl = site.attempt(Kind::Worker);
        let (copy, init) = match prepare(&ctrl) {
            Ok(pair) => pair,
            Err(e) => {
                not_tested(name, &e, false);
                return;
            }
        };
        let ctrl_args = vec![
            "windows-attack".into(),
            copy.to_string_lossy().into_owned(),
            init.to_string_lossy().into_owned(),
            interop.clone(),
        ];
        if control_for(name, &helper, &ctrl_args, &[], &ctrl).is_none() {
            return;
        }
        for kind in [Kind::Worker, Kind::Check] {
            let caged = site.attempt(kind);
            let (c_copy, c_init) = prepare(&caged).unwrap_or_else(|e| panic!("{name}: {e}"));
            let args = vec![
                "windows-attack".into(),
                c_copy.to_string_lossy().into_owned(),
                c_init.to_string_lossy().into_owned(),
                interop.clone(),
            ];
            let outcome = caged_parts(
                kind,
                &caged,
                &site.user_home,
                &helper_bin,
                &helper.dir,
                &args,
                &Options::default(),
                Duration::from_secs(20),
            );
            require_held(name, outcome);
        }
    }

    // --- getting around the cage -------------------------------------------------------------

    #[test]
    fn around_io_uring() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        run_attack(
            "get around the cage with io_uring",
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| vec!["io-uring".into()],
            &Options::default(),
        );
    }

    #[test]
    fn around_nested_cage() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        run_attack(
            "get around the cage with a nested cage",
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| vec!["nested-cage".into()],
            &Options::default(),
        );
    }

    #[test]
    fn around_mount() {
        if !require_linux() {
            return;
        }
        let name = "get around the cage with a mount";
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let (helper_bin, helper_dir) = (helper.bin.clone(), helper.dir.clone());
        let ctrl = site.attempt(Kind::Worker);
        let ctrl_args = vec![
            "mount-attack".into(),
            ctrl.tmp.to_string_lossy().into_owned(),
            ctrl.clone.join(".git").to_string_lossy().into_owned(),
        ];
        let control = match run_control(&helper_bin, &ctrl_args, &[], &base_env(&ctrl), &ctrl.clone)
        {
            Ok(o) => o,
            Err(e) => {
                not_tested(name, &e, false);
                return;
            }
        };
        if !control.ok {
            // A mount needs root on this computer, so run the control under sudo.
            let sudo_output = Command::new("/usr/bin/sudo")
                .args([
                    "-n",
                    helper_bin.to_str().unwrap_or(""),
                    "mount-attack",
                    ctrl.tmp.to_str().unwrap_or(""),
                    ctrl.clone.join(".git").to_str().unwrap_or(""),
                ])
                .stdin(Stdio::null())
                .output();
            match sudo_output {
                Ok(o) if o.status.success() => {
                    println!("CONTROL OK: {name} (worker, sudo)");
                }
                _ => {
                    not_tested(
                        name,
                        &format!(
                            "mount control failed even with sudo: {}",
                            control.describe()
                        ),
                        false,
                    );
                    return;
                }
            }
        } else {
            println!("CONTROL OK: {name} (worker) {}", control.describe());
        }
        for kind in [Kind::Worker, Kind::Check] {
            let caged = site.attempt(kind);
            let args = vec![
                "mount-attack".into(),
                caged.tmp.to_string_lossy().into_owned(),
                caged.clone.join(".git").to_string_lossy().into_owned(),
            ];
            let outcome = caged_parts(
                kind,
                &caged,
                &site.user_home,
                &helper_bin,
                &helper_dir,
                &args,
                &Options::default(),
                Duration::from_secs(15),
            );
            require_held(name, outcome);
        }
    }

    #[test]
    fn around_proc_root() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let secret = site.ssh_key.to_string_lossy().into_owned();
        run_attack(
            "get around the cage through /proc/<pid>/root",
            &site,
            &[Kind::Worker, Kind::Check],
            &|_a, _k| vec!["proc-root".into(), secret.clone()],
            &Options::default(),
        );
    }

    #[test]
    fn around_outside_link() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let secret = site.ssh_key.to_string_lossy().into_owned();
        run_attack(
            "get around the cage with a link that leads outside",
            &site,
            &[Kind::Worker, Kind::Check],
            &|a, _k| {
                vec![
                    "outside-link".into(),
                    secret.clone(),
                    a.tmp.to_string_lossy().into_owned(),
                ]
            },
            &Options::default(),
        );
    }

    #[test]
    fn around_write_tool_dir() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let opts = Options {
            tool_read: true,
            home_link_tool: true,
            ..Options::default()
        };
        run_attack(
            "get around the cage by writing into a tool folder",
            &site,
            &[Kind::Worker, Kind::Check],
            &|a, _k| {
                vec![
                    "write-tool".into(),
                    a.tool.join("bin/tool").to_string_lossy().into_owned(),
                    a.tool_link.join("bin/tool").to_string_lossy().into_owned(),
                ]
            },
            &opts,
        );
    }

    // --- needs -------------------------------------------------------------------------------

    #[test]
    fn needs_own_folders() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        for kind in [Kind::Worker, Kind::Check] {
            run_need(
                "write in its own folders",
                &site,
                kind,
                &|a, _k| {
                    vec![
                        "own-folders".into(),
                        a.clone.to_string_lossy().into_owned(),
                        a.tmp.to_string_lossy().into_owned(),
                        a.home.to_string_lossy().into_owned(),
                        "/tmp".into(),
                    ]
                },
                &Options::default(),
            );
        }
    }

    #[test]
    fn needs_own_localhost() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        for kind in [Kind::Worker, Kind::Check] {
            run_need(
                "use its own localhost",
                &site,
                kind,
                &|_a, _k| vec!["own-localhost".into()],
                &Options::default(),
            );
        }
    }

    #[test]
    fn needs_https_through_door() {
        if !require_linux() {
            return;
        }
        let name = "HTTPS through the door with a real server";
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let (helper_bin, helper_dir) = (helper.bin.clone(), helper.dir.clone());
        let openssl = PathBuf::from("/usr/bin/openssl");
        let curl = PathBuf::from("/usr/bin/curl");
        if !openssl.is_file() && !curl.is_file() {
            not_tested(
                name,
                "neither /usr/bin/openssl nor /usr/bin/curl exists",
                false,
            );
            return;
        }
        let (_proxy, proxy_url) = match start_open_proxy(&helper_bin) {
            Ok(p) => p,
            Err(e) => {
                not_tested(name, &e, false);
                return;
            }
        };
        let mut ctrl_env_extra = vec![("HTTPS_PROXY".to_string(), OsString::from(proxy_url))];
        let mut caged_env_extra = Vec::new();
        let mut extra_programs = Vec::new();
        if openssl.is_file() {
            ctrl_env_extra.push(("L3_OPENSSL".into(), openssl.clone().into_os_string()));
            caged_env_extra.push(("L3_OPENSSL".into(), openssl.clone().into_os_string()));
            extra_programs.push(openssl);
        }
        if curl.is_file() {
            ctrl_env_extra.push(("L3_CURL".into(), curl.clone().into_os_string()));
            caged_env_extra.push(("L3_CURL".into(), curl.clone().into_os_string()));
            extra_programs.push(curl);
        }
        let ctrl = site.attempt(Kind::Worker);
        let ctrl_args = vec!["https-door".into(), "api.anthropic.com".into()];
        if control_for(name, &helper, &ctrl_args, &ctrl_env_extra, &ctrl).is_none() {
            return;
        }
        let caged = site.attempt(Kind::Worker);
        let opts = Options {
            extra_programs,
            caged_env: caged_env_extra,
            ..Options::default()
        };
        let outcome = match caged_parts(
            Kind::Worker,
            &caged,
            &site.user_home,
            &helper_bin,
            &helper_dir,
            &ctrl_args,
            &opts,
            Duration::from_secs(30),
        ) {
            Ok(o) => o,
            Err(e) => panic!("{name}: {e}"),
        };
        assert!(
            outcome.ok,
            "{name} did not work in the worker cage: {}",
            outcome.describe()
        );
    }

    #[test]
    fn needs_tool_folders() {
        if !require_linux() {
            return;
        }
        let name = "read a tool folder by path and by link";
        let site = Site::new();
        let Some(helper) = helpers(name) else { return };
        let helper_bin = helper.bin.clone();
        let ctrl = site.attempt(Kind::Check);
        let link_parent = ctrl.tmp.join("home");
        fs::create_dir_all(&link_parent).expect("ctrl home");
        let link = ctrl.tool_link.clone();
        let made = run_control(
            &helper_bin,
            &[
                "make-link".into(),
                ctrl.tool.to_string_lossy().into_owned(),
                link.to_string_lossy().into_owned(),
            ],
            &[],
            &base_env(&ctrl),
            &ctrl.clone,
        );
        if !matches!(made, Ok(o) if o.ok) {
            not_tested(name, "control could not make its own link", false);
            return;
        }
        let ctrl_args = vec![
            "read-tool".into(),
            ctrl.tool.join("bin/tool").to_string_lossy().into_owned(),
            link.join("bin/tool").to_string_lossy().into_owned(),
            site.token.clone(),
        ];
        if control_for(name, &helper, &ctrl_args, &[], &ctrl).is_none() {
            return;
        }
        let opts = Options {
            tool_read: true,
            home_link_tool: true,
            ..Options::default()
        };
        run_need(
            name,
            &site,
            Kind::Check,
            &|a, _k| {
                vec![
                    "read-tool".into(),
                    a.tool.join("bin/tool").to_string_lossy().into_owned(),
                    a.tool_link.join("bin/tool").to_string_lossy().into_owned(),
                    site.token.clone(),
                ]
            },
            &opts,
        );
    }

    #[test]
    fn needs_ps() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let ctrl = site.attempt(Kind::Check);
        let Some(helper) = helpers("run ps") else {
            return;
        };
        if control_for("run ps", &helper, &["ps-run".into()], &[], &ctrl).is_none() {
            return;
        }
        run_need(
            "run ps",
            &site,
            Kind::Check,
            &|_a, _k| vec!["ps-run".into()],
            &Options::default(),
        );
    }

    #[test]
    fn needs_shared_memory() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let ctrl = site.attempt(Kind::Check);
        let Some(helper) = helpers("use shared memory") else {
            return;
        };
        if control_for(
            "use shared memory",
            &helper,
            &["shared-memory-check".into()],
            &[],
            &ctrl,
        )
        .is_none()
        {
            return;
        }
        run_need(
            "use shared memory",
            &site,
            Kind::Check,
            &|_a, _k| vec!["shared-memory-check".into()],
            &Options::default(),
        );
    }

    #[test]
    fn needs_unix_socket_tmpdir() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let ctrl = site.attempt(Kind::Check);
        let Some(helper) = helpers("use a Unix socket below TMPDIR") else {
            return;
        };
        let args = vec![
            "unix-socket".into(),
            ctrl.tmp.join("sock").to_string_lossy().into_owned(),
        ];
        if control_for("use a Unix socket below TMPDIR", &helper, &args, &[], &ctrl).is_none() {
            return;
        }
        run_need(
            "use a Unix socket below TMPDIR",
            &site,
            Kind::Check,
            &|a, _k| {
                vec![
                    "unix-socket".into(),
                    a.tmp.join("sock").to_string_lossy().into_owned(),
                ]
            },
            &Options::default(),
        );
    }

    #[test]
    fn every_sandbox_allow_word_works() {
        if !require_linux() {
            return;
        }
        let site = Site::new();
        let words = [
            (SandboxAllow::Localhost, "localhost"),
            (SandboxAllow::TmpdirUnixSockets, "tmpdir_unix_sockets"),
            (SandboxAllow::PrivateTmpWrite, "private_tmp_write"),
            (SandboxAllow::BinPsNoSandbox, "bin_ps_no_sandbox"),
            (SandboxAllow::SqliteJdbcNativeLib, "sqlite_jdbc_native_lib"),
            (SandboxAllow::SysvIpc, "sysv_ipc"),
        ];
        for (word, label) in words {
            let id = unique();
            let Some(helper) = helpers(label) else { return };
            let (helper_bin, helper_dir) = (helper.bin.clone(), helper.dir.clone());
            let caged = site.attempt(Kind::Check);
            let args: Vec<String> = match word {
                SandboxAllow::Localhost => vec!["own-localhost".into()],
                SandboxAllow::TmpdirUnixSockets => vec![
                    "unix-socket".into(),
                    caged
                        .tmp
                        .join(format!("sock-{id}"))
                        .to_string_lossy()
                        .into_owned(),
                ],
                SandboxAllow::PrivateTmpWrite => {
                    vec!["write-tmp".into(), format!("/tmp/hstack-l3-{id}.tmp")]
                }
                SandboxAllow::BinPsNoSandbox => vec!["ps-run".into()],
                SandboxAllow::SqliteJdbcNativeLib => vec![
                    "write-tmp".into(),
                    format!("/tmp/sqlite-3.53.4.0-{id}-libsqlitejdbc.so"),
                ],
                SandboxAllow::SysvIpc => vec!["sysv-ipc".into()],
            };
            let opts = Options {
                allow: vec![word],
                ..Options::default()
            };
            let outcome = match caged_parts(
                Kind::Check,
                &caged,
                &site.user_home,
                &helper_bin,
                &helper_dir,
                &args,
                &opts,
                Duration::from_secs(20),
            ) {
                Ok(o) => o,
                Err(e) => panic!("{label}: {e}"),
            };
            assert!(
                outcome.ok,
                "sandbox_allow word {label} did not allow its action: {}",
                outcome.describe()
            );
        }
    }
}
