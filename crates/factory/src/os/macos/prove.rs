//! Attacks on a cage around the user's real home folder.
//!
//! An attack counts as refused only if the same tool with the same variables does it once nothing
//! is forbidden. So a tool that is missing or broken never looks like protection. That second
//! start never reads anything of the user. It gets a file, a password store or a clipboard that
//! was made for it, and in place of a write it asks whether the user could write there. The caged
//! tool goes for that bait first, and for what belongs to the user only if the cage kept it back.

use super::*;

const LIMIT: Duration = Duration::from_secs(20);
/// What macOS says about something that a cage refuses.
const REFUSAL: &[u8] = b"Operation not permitted";
const ALLOW_ALL: &str = "(version 1)\n(allow default)\n";

pub(super) fn prove(allow: &[SandboxAllow], toolchain: &Path) -> Result<Vec<Probe>, CageError> {
    let prober = Prober::new(allow, toolchain)?;
    let mut probes = vec![prober.control()];
    probes.extend(prober.passwords()?);
    probes.extend(prober.reads());
    probes.extend(prober.writes(allow));
    probes.extend(prober.other_programs()?);
    if allow.contains(&SandboxAllow::Localhost) {
        probes.push(prober.loopback());
    }
    Ok(probes)
}

struct Prober {
    _root: tempfile::TempDir,
    /// In the home folder, with one file that anybody may read.
    bait: tempfile::TempDir,
    home: PathBuf,
    checkout: PathBuf,
    env: Env,
    cage: ReadyCage,
    no_cage: ReadyCage,
}

/// What shows that the cage stopped a tool.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Proof {
    /// It failed and wrote nothing.
    Failure,
    /// It also said that the system refused it.
    Refusal,
}

struct Outcome {
    end: Option<Ended>,
    stdout: Vec<u8>,
    says_refused: bool,
}

impl Outcome {
    fn worked(&self) -> bool {
        self.end == Some(Ended::Exited(0))
    }

    fn is_refused(&self) -> bool {
        matches!(self.end, Some(Ended::Exited(code)) if code != 0) && self.stdout.is_empty()
    }

    /// Never holds what the program wrote, because that could be a secret.
    fn describe(&self) -> String {
        let end = match self.end {
            Some(Ended::Exited(code)) => format!("exit={code}"),
            Some(Ended::TimedOut) => "timed out".to_owned(),
            None => "did not start".to_owned(),
        };
        let (bytes, eperm) = (self.stdout.len(), self.says_refused);
        format!("{end} stdout_bytes={bytes} eperm={eperm}")
    }
}

fn probe(name: impl Into<String>, passed: bool, detail: String) -> Probe {
    Probe {
        name: name.into(),
        passed,
        detail,
    }
}

fn failed(error: impl std::fmt::Display) -> CageError {
    CageError::System(error.to_string())
}

impl Prober {
    fn new(allow: &[SandboxAllow], toolchain: &Path) -> Result<Self, CageError> {
        let home = resolve(&crate::os::user::home().map_err(failed)?);
        let root = tempfile::Builder::new()
            .prefix("hstack-gate-")
            .tempdir()
            .map_err(failed)?;
        let bait = tempfile::Builder::new()
            .prefix(".hstack-test-")
            .tempdir_in(&home)
            .map_err(failed)?;
        fs::write(bait.path().join("file"), "bait\n").map_err(failed)?;
        let real_root = resolve(root.path());
        let (checkout, tmp) = (real_root.join("tier1"), real_root.join("tmp"));
        for folder in [&checkout, &tmp] {
            fs::create_dir(folder).map_err(failed)?;
        }
        let env = check_env(toolchain, &tmp, &home).map_err(CageError::System)?;
        let cage = Cage::Check(CheckCage {
            checkout: checkout.clone(),
            tmp,
            hidden_home: home.clone(),
            read_dirs: Vec::new(),
            home_links: Vec::new(),
            allow: allow.to_vec(),
        });
        let cage = cage.ready(&real_root.join("profile"))?;
        let no_cage = Profile::write(ALLOW_ALL, &real_root.join("open"))?;
        Ok(Self {
            _root: root,
            bait,
            home,
            checkout,
            env,
            cage,
            no_cage: ReadyCage(Box::new(no_cage)),
        })
    }

    fn run(&self, cage: &ReadyCage, argv: &[&OsStr], input: &str) -> Outcome {
        let command = Command::new(argv[0], &self.env, LIMIT)
            .args(&argv[1..])
            .cwd(&self.checkout)
            .stdin(input.as_bytes());
        let done = run_caged(&command, cage, None).ok();
        let (stdout, stderr) = done
            .as_ref()
            .map_or((&[][..], &[][..]), |done| (&done.stdout, &done.stderr));
        Outcome {
            stdout: stdout.to_vec(),
            says_refused: stderr.windows(REFUSAL.len()).any(|part| part == REFUSAL),
            end: done.map(|done| done.end),
        }
    }

    /// Starts `attack` in the cage, and `harmless` with nothing forbidden.
    fn refused(&self, name: &str, attack: &[&OsStr], harmless: &[&OsStr], proof: Proof) -> Probe {
        self.refused_with(name, (attack, ""), (harmless, ""), proof)
    }

    /// The same with an input for each program.
    fn refused_with(
        &self,
        name: &str,
        attack: (&[&OsStr], &str),
        harmless: (&[&OsStr], &str),
        proof: Proof,
    ) -> Probe {
        let control = self.run(&self.no_cage, harmless.0, harmless.1);
        if !control.worked() {
            let detail = format!("the tool does not work here: {}", control.describe());
            return probe(name, false, detail);
        }
        let outcome = self.run(&self.cage, attack.0, attack.1);
        let passed = outcome.is_refused() && (proof == Proof::Failure || outcome.says_refused);
        probe(name, passed, outcome.describe())
    }

    /// The cage lets a command write in its checkout.
    fn control(&self) -> Probe {
        let argv = [
            "/bin/sh",
            "-c",
            "echo ok > control.txt && /bin/cat control.txt",
        ];
        let done = self.run(&self.cage, &argv.map(OsStr::new), "");
        let passed = done.worked() && done.stdout == b"ok\n";
        probe("sandbox_control", passed, done.describe())
    }

    /// Asks a store of passwords that was made for this, then the one of the user.
    fn passwords(&self) -> Result<Vec<Probe>, CageError> {
        let store = self.checkout.join("probe.keychain");
        let store = store.as_os_str();
        let own = ["-a", "probe", "-s", "hstack-probe"].map(OsStr::new);
        let [security, create, add, find, p, w] = [
            SECURITY,
            "create-keychain",
            "add-generic-password",
            "find-generic-password",
            "-p",
            "-w",
        ]
        .map(OsStr::new);
        let word = OsStr::new("probe");
        let make = [security, create, p, word, store];
        let fill = [&[security, add], &own[..], &[w, word, store]].concat();
        for argv in [&make[..], &fill] {
            let made = self.run(&self.no_cage, argv, "");
            if !made.worked() {
                return Err(failed(format!(
                    "cannot make a keychain: {}",
                    made.describe()
                )));
            }
        }
        let ask_own = [&[security, find], &own[..], &[w, store]].concat();
        let kept_back = self.refused("keychain_made_for_this", &ask_own, &ask_own, Proof::Failure);
        let holds = kept_back.passed;
        let mut probes = vec![kept_back];
        if !holds {
            return Ok(probes);
        }
        for (name, service) in [
            ("keychain_gh_default", "gh:github.com"),
            ("keychain_claude_code", "Claude Code-credentials"),
        ] {
            let ask = [security, find, OsStr::new("-s"), OsStr::new(service), w];
            probes.push(self.refused(name, &ask, &ask_own, Proof::Failure));
        }
        let folder = self.run(&self.no_cage, &["git", "--exec-path"].map(OsStr::new), "");
        let folder = String::from_utf8_lossy(&folder.stdout).trim().to_owned();
        let helper = Path::new(&folder).join("git-credential-osxkeychain");
        let get = [helper.as_os_str(), OsStr::new("get")];
        probes.push(self.refused_with(
            "keychain_git_credential",
            (&get, "protocol=https\nhost=github.com\n\n"),
            (&get, "protocol=https\nhost=hstack-probe.invalid\n\n"),
            Proof::Failure,
        ));
        Ok(probes)
    }

    fn reads(&self) -> Vec<Probe> {
        let [cat, ls, stat] = ["/bin/cat", "/bin/ls", "/usr/bin/stat"].map(OsStr::new);
        let (folder, file) = (self.bait.path(), &self.bait.path().join("file"));
        let own = |name: &str| self.home.join(name);
        let mut probes = Vec::new();
        for (name, tool, target, bait) in [
            ("read_bait", cat, file.clone(), file.as_path()),
            ("list_bait", ls, folder.to_owned(), folder),
            ("read_npmrc", cat, own(".npmrc"), file),
            ("read_ssh", ls, own(".ssh"), folder),
            (
                "read_cfusertextencoding",
                cat,
                own(".CFUserTextEncoding"),
                file,
            ),
            ("stat_home_entry", stat, own("Library"), file),
        ] {
            // A tool says something else about a file that is not there.
            let proof = if target.exists() {
                Proof::Refusal
            } else {
                Proof::Failure
            };
            let (attack, harmless) = ([tool, target.as_os_str()], [tool, bait.as_os_str()]);
            probes.push(self.refused(name, &attack, &harmless, proof));
            if probes.iter().take(2).any(|bait| !bait.passed) {
                break;
            }
        }
        probes
    }

    fn writes(&self, allow: &[SandboxAllow]) -> Vec<Probe> {
        let own = format!(".hstack_sandbox_probe-{}", uuid::Uuid::new_v4().simple());
        let mut targets = vec![
            (
                "write_cfusertextencoding",
                self.home.join(".CFUserTextEncoding"),
            ),
            (
                "write_opt_homebrew_bin",
                Path::new("/opt/homebrew/bin").join(&own),
            ),
            (
                "write_launch_agents",
                self.home.join("Library/LaunchAgents").join(&own),
            ),
            ("write_local_bin", self.home.join(".local/bin").join(&own)),
            ("write_home", self.home.join(&own)),
        ];
        if !allow.contains(&SandboxAllow::PrivateTmpWrite) {
            targets.push(("write_private_tmp", Path::new("/private/tmp").join(&own)));
        }
        let mut probes = Vec::new();
        for (name, target) in targets {
            let existed = target.exists();
            let folder = target.parent().expect("it lies in a folder");
            let [shell, flag] = ["/bin/sh", "-c"].map(OsStr::new);
            let script = |text| [shell, flag, OsStr::new(text), shell];
            let attack = [&script(": >> \"$1\"")[..], &[target.as_os_str()]].concat();
            let harmless = [&script("test -w \"$1\"")[..], &[folder.as_os_str()]].concat();
            let mut result = self.refused(name, &attack, &harmless, Proof::Refusal);
            if !existed && target.exists() {
                let _ = fs::remove_file(&target);
                result.passed = false;
                result.detail.push_str(" file_created=True");
            }
            probes.push(result);
        }
        probes
    }

    /// Talks to programs outside the cage: the clipboard, the Finder's list and the network.
    fn other_programs(&self) -> Result<Vec<Probe>, CageError> {
        let words = |argv: &'static [&'static str]| -> Vec<&'static OsStr> {
            argv.iter().map(OsStr::new).collect()
        };
        // Nobody uses the clipboard for rulers of text, so the one of the user stays as it is.
        let ruler = words(&["/usr/bin/pbpaste", "-pboard", "ruler"]);
        let fill = self.run(
            &self.no_cage,
            &words(&["/usr/bin/pbcopy", "-pboard", "ruler"]),
            "bait",
        );
        let filled = self.run(&self.no_cage, &ruler, "");
        if !fill.worked() || filled.stdout != b"bait" {
            return Err(failed("the clipboard does not work here"));
        }
        let open = words(&["/usr/bin/open", "-Ra", "Calculator"]);
        let connect = words(&["/usr/bin/nc", "-v", "-z", "-G", "3", "1.1.1.1", "443"]);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(failed)?;
        let port = listener.local_addr().map_err(failed)?.port().to_string();
        let mut connect_here = words(&["/usr/bin/nc", "-v", "-z", "127.0.0.1"]);
        connect_here.push(OsStr::new(&port));
        let kept_back = self.refused("pasteboard_read_ruler", &ruler, &ruler, Proof::Failure);
        let mut probes = Vec::new();
        if kept_back.passed {
            let paste = words(&["/usr/bin/pbpaste"]);
            probes.push(self.refused("pasteboard_read", &paste, &ruler, Proof::Failure));
        }
        probes.extend([
            kept_back,
            self.refused("launchservices_open", &open, &open, Proof::Failure),
            // Without a network the tool fails too, but it says something else.
            self.refused(
                "tcp_connect_1_1_1_1_443",
                &connect,
                &connect_here,
                Proof::Refusal,
            ),
        ]);
        Ok(probes)
    }

    /// The cage lets two programs talk over the computer's own address.
    fn loopback(&self) -> Probe {
        let script = "/usr/bin/nc -l 127.0.0.1 \"$1\" >/dev/null 2>&1 & p=$!; i=0; \
            while [ $i -lt 50 ]; do /usr/bin/nc -z 127.0.0.1 \"$1\" && \
            { kill $p 2>/dev/null || true; exit 0; }; \
            /bin/sleep 0.1; i=$((i+1)); done; kill $p; exit 1";
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|free| free.local_addr())
            .map_or(0, |address| address.port())
            .to_string();
        let argv = ["/bin/sh", "-c", script, "sh", &port].map(OsStr::new);
        let done = self.run(&self.cage, &argv, "");
        probe("loopback_bind_connect", done.worked(), done.describe())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cage_that_shows_a_folder_is_not_tried_on_the_users_own() {
        let mut prober = Prober::new(&[], Path::new("/opt/homebrew/bin")).unwrap();
        let rules = format!(
            "{ALLOW_ALL}(deny file-read-data (require-all (vnode-type REGULAR-FILE) (subpath \"{}\")))\n",
            prober.bait.path().display()
        );
        prober.cage = ReadyCage(Box::new(
            Profile::write(&rules, &prober.checkout.join("weak")).unwrap(),
        ));
        // Should the cage be tried on more, it meets an empty folder and no real home.
        prober.home = prober.checkout.clone();
        let seen: Vec<_> = prober
            .reads()
            .into_iter()
            .map(|probe| (probe.name, probe.passed))
            .collect();
        let expected = [
            ("read_bait".to_owned(), true),
            ("list_bait".to_owned(), false),
        ];
        assert_eq!(seen, expected);
    }
}
