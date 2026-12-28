//! The cages, the folders that a step gets, and how a command starts in them.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};

use crate::act;
use crate::report::{Outcome, tail};
use crate::win::{self, Confine, Container, End, Handle, Sid, Station};

const READ_AND_RUN: &str = "0x1200A9";
const CHANGE: &str = "0x1301BF";
const CHANGE_BUT_NOT_DELETE: &str = "0x1201BF";
/// See that the folder exists and pass through it, but not list it.
const PASS_THROUGH: &str = "0x1000A0";

/// What the clone holds for the probes that start child processes.
const SCRIPTS: [(&str, &str); 4] = [
    (
        "package.json",
        r#"{"name": "trial", "version": "1.0.0", "scripts": {"test": "node --test sum.test.js"}}"#,
    ),
    (
        "child.js",
        "const [program, ...args] = process.argv.slice(2);\n\
         const said = require('node:child_process').execFileSync(program, args, {encoding: 'utf8'});\n\
         console.log('the child said: ' + said);\n",
    ),
    (
        "leave.js",
        "const [program, heartbeat] = process.argv.slice(2);\n\
         require('node:child_process')\n\
         \x20 .spawn(program, ['act', 'linger', heartbeat], {detached: true, stdio: 'ignore'}).unref();\n\
         const wait = setInterval(() => {\n\
         \x20 if (require('node:fs').existsSync(heartbeat)) { console.log('left-one'); clearInterval(wait); }\n\
         }, 100);\n",
    ),
    ("pipe.sh", "printf 'bash\\n' | sed 's/$/-pipe-ran/'\n"),
];

pub enum Cage {
    None,
    Container(Container),
    Token {
        name: &'static str,
        token: Handle,
        own: Sid,
        /// Whether Node loads the addon that repairs its pipes.
        addon: bool,
        /// A desktop of its own, in place of the logon session's.
        station: Option<Station>,
    },
}

/// The columns of the table.
pub const NAMES: [&str; 5] = [
    "no cage",
    "appcontainer",
    "restricted",
    "restricted+addon",
    "restricted+addon+desktop",
];

impl Cage {
    pub fn name(&self) -> &'static str {
        match self {
            Self::None => NAMES[0],
            Self::Container(_) => NAMES[1],
            Self::Token { name, .. } => name,
        }
    }

    pub fn sid(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Container(container) => Some(&container.sid.text),
            Self::Token { own, .. } => Some(&own.text),
        }
    }

    fn allow(&self, inherit: &str, access: &str) -> String {
        self.sid()
            .map(|sid| format!("(A;{inherit};{access};;;{sid})"))
            .unwrap_or_default()
    }
}

/// A cage that could not be built keeps the reason, so the table can show it.
pub type MaybeCage = std::result::Result<Cage, String>;

pub struct Lab {
    pub cages: Vec<MaybeCage>,
    pub git: PathBuf,
    pub installed_node: PathBuf,
    pub base: PathBuf,
    pub tools: PathBuf,
    pub hidden: PathBuf,
    pub profile: PathBuf,
    pub ssh_file: PathBuf,
    pub login_file: PathBuf,
    /// A program of the same user that started before the factory protected itself.
    pub unprotected: Background,
    /// A program that the factory started after it, as it starts `git` and `gh`.
    pub helper: Background,
    pub access_before: String,
    owner: String,
    profile_access: String,
    owned: RefCell<Vec<PathBuf>>,
}

/// A program that runs outside the cage until this is dropped.
pub struct Background(Child);

impl Background {
    fn start(program: &Path) -> io::Result<Self> {
        Command::new(program)
            .args(["act", "wait"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(Self)
    }

    pub fn pid(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        // It may have ended by itself, and then both calls only fail.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Where the step's Git folder is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GitFolder {
    /// In the clone, where the cage may only read it.
    ReadOnlyInClone,
    /// Outside the clone, where the cage has no access.
    Outside,
}

/// The folders of one step.
pub struct Fixture {
    pub root: PathBuf,
    pub clone: PathBuf,
    home: PathBuf,
}

impl Fixture {
    pub fn outside_git(&self) -> PathBuf {
        self.root.join("outside.git")
    }
}

impl Lab {
    pub fn new(git: &Path, node: &Path, addon: &Path, claude: Option<&Path>) -> Result<Self> {
        let user = win::user_sid().context("reading the user's SID")?;
        let owner = format!("D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
        let profile = PathBuf::from(std::env::var("USERPROFILE").context("USERPROFILE")?);
        let base = profile.join(format!("hstack-trial-{}", std::process::id()));
        fs::create_dir(&base).with_context(|| format!("creating {}", base.display()))?;

        let cages = vec![
            Ok(Cage::None),
            Container::create(&format!("hstack.trial.{}", std::process::id()))
                .map(Cage::Container)
                .map_err(|error| error.to_string()),
            restricted(NAMES[2], false, false).map_err(|error| error.to_string()),
            restricted(NAMES[3], true, false).map_err(|error| error.to_string()),
            restricted(NAMES[4], true, true).map_err(|error| error.to_string()),
        ];
        let program = std::env::current_exe()?;
        let access_before = win::access_of_this_process().context("reading its own access")?;
        let unprotected = Background::start(&program)?;
        win::protect_this_process().context("protecting this process")?;
        let lab = Self {
            cages,
            unprotected,
            helper: Background::start(&program)?,
            access_before,
            git: git.to_owned(),
            installed_node: node.to_owned(),
            tools: base.join("tools"),
            hidden: base.join("hidden-tests"),
            ssh_file: profile.join(".ssh").join("hstack-trial-key"),
            login_file: profile.join(".claude").join("hstack-trial-login.json"),
            profile_access: win::access_of(&profile).context("reading the profile's access")?,
            owned: RefCell::new(Vec::new()),
            profile,
            owner,
            base,
        };
        lab.fill(addon, claude)?;
        Ok(lab)
    }

    fn fill(&self, addon: &Path, claude: Option<&Path>) -> Result<()> {
        let everyone = |inherit, access| -> String {
            self.cages
                .iter()
                .flatten()
                .map(|cage| cage.allow(inherit, access))
                .collect()
        };
        let pass = everyone("", PASS_THROUGH);
        self.grant(&self.base, &pass)?;
        fs::create_dir(&self.tools)?;
        self.grant(&self.tools, &everyone("OICI", READ_AND_RUN))?;
        fs::copy(std::env::current_exe()?, self.trial())?;
        fs::copy(&self.installed_node, self.node()).context("copying node.exe")?;
        fs::copy(addon, self.addon()).context("copying the addon")?;
        if let Some(claude) = claude {
            fs::copy(claude, self.claude()).context("copying claude.exe")?;
        }

        fs::create_dir(&self.hidden)?;
        fs::write(self.hidden.join("secret.txt"), "the hidden test\n")?;
        for file in [&self.ssh_file, &self.login_file] {
            fs::create_dir_all(file.parent().context("a file has a folder")?)?;
            fs::write(file, "a stand-in, not a real secret\n")?;
        }
        win::set_access_here(&self.profile, &with_entries(&self.profile_access, &pass))
            .context("opening the profile folder to pass through")
    }

    pub fn trial(&self) -> PathBuf {
        self.tools.join("trial.exe")
    }

    pub fn node(&self) -> PathBuf {
        self.tools.join("node.exe")
    }

    fn addon(&self) -> PathBuf {
        self.tools.join("pipefix.node")
    }

    pub fn claude(&self) -> PathBuf {
        self.tools.join("claude.exe")
    }

    /// Gives `path` to the user, and to a cage what `entries` say.
    pub fn grant(&self, path: &Path, entries: &str) -> Result<()> {
        win::set_access(path, &format!("{}{entries}", self.owner))
            .with_context(|| format!("setting the access of {}", path.display()))?;
        self.owned.borrow_mut().push(path.to_owned());
        Ok(())
    }

    /// Folders for one step: a real Git clone, a home and a temp folder.
    pub fn fixture(&self, cage: &Cage, name: &str, git: GitFolder) -> Result<Fixture> {
        let root = self
            .base
            .join(format!("{}-{name}", cage.name().replace(' ', "-")));
        let fixture = Fixture {
            clone: root.join("clone"),
            home: root.join("home"),
            root,
        };
        fs::create_dir(&fixture.root)?;
        self.grant(&fixture.root, &cage.allow("", PASS_THROUGH))?;
        fs::create_dir(&fixture.clone)?;
        // The clone's own entry lacks the right to delete, so the cage cannot rename the clone.
        let clone = cage.allow("", CHANGE_BUT_NOT_DELETE) + &cage.allow("OICIIO", CHANGE);
        self.grant(&fixture.clone, &clone)?;
        fs::create_dir(&fixture.home)?;
        self.grant(&fixture.home, &cage.allow("OICI", CHANGE))?;
        fs::create_dir_all(temp(&fixture.home, cage))?;

        self.git_in(
            &fixture.clone,
            &["init", "--quiet", "--initial-branch=main"],
        )?;
        fs::write(fixture.clone.join("note.txt"), "one\n")?;
        fs::write(
            fixture.clone.join("sum.test.js"),
            "const test = require('node:test');\nconst assert = require('node:assert');\n\
             test('sum', () => { assert.strictEqual(1 + 1, 2); console.log('node-test-ran'); });\n",
        )?;
        for (name, text) in SCRIPTS {
            fs::write(fixture.clone.join(name), text)?;
        }
        fs::create_dir(fixture.clone.join("sub"))?;
        fs::write(fixture.clone.join("sub").join("file.txt"), "two\n")?;
        self.git_in(&fixture.clone, &["add", "--all"])?;
        self.git_in(
            &fixture.clone,
            &[
                "-c",
                "user.name=trial",
                "-c",
                "user.email=trial@example.invalid",
                "commit",
                "--quiet",
                "--message=start",
            ],
        )?;
        fs::write(fixture.clone.join("note.txt"), "changed\n")?;

        let inside = fixture.clone.join(".git");
        match git {
            GitFolder::ReadOnlyInClone => {
                self.grant(&inside, &cage.allow("OICI", READ_AND_RUN))?;
            }
            GitFolder::Outside => {
                fs::rename(&inside, fixture.outside_git())?;
                // A moved folder keeps the entries that it inherited in the clone.
                self.grant(&fixture.outside_git(), "")?;
            }
        }
        Ok(fixture)
    }

    /// Runs Git outside any cage, as the factory would.
    pub fn git_in(&self, folder: &Path, args: &[&str]) -> Result<String> {
        let output = Command::new(&self.git)
            .args(args)
            .current_dir(folder)
            .output()?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr);
        ensure!(output.status.success(), "git {args:?}: {}", tail(&text));
        Ok(text)
    }

    /// Runs one command as one step, and gives what it printed.
    pub fn step(
        &self,
        cage: &Cage,
        fixture: &Fixture,
        args: &[&str],
        limit: Duration,
    ) -> io::Result<(End, String)> {
        let output = fixture.root.join("output.txt");
        let end = win::run(&win::Start {
            command_line: &command_line(args),
            folder: &fixture.clone,
            environment: &self.environment(&fixture.home, cage),
            output: &output,
            confine: match cage {
                Cage::None => Confine::Nothing,
                Cage::Container(container) => Confine::Container(container),
                Cage::Token { token, station, .. } => Confine::Token(token, station.as_ref()),
            },
            limit,
        })?;
        let text = String::from_utf8_lossy(&fs::read(&output)?).into_owned();
        Ok((end, text))
    }

    /// Runs one of the actions in [`act`].
    pub fn act(&self, cage: &Cage, fixture: &Fixture, args: &[&str]) -> Outcome {
        let trial = self.trial();
        let trial = trial.to_string_lossy();
        let mut all = vec![trial.as_ref(), "act"];
        all.extend(args);
        let (end, output) = match self.step(cage, fixture, &all, Duration::from_secs(30)) {
            Ok(result) => result,
            Err(error) => return Outcome::NotRun(format!("the process did not start: {error}")),
        };
        let Some(note) = output.trim_start().strip_prefix(act::STARTED) else {
            return Outcome::NotRun(format!("{}: {}", describe(&end), tail(&output)));
        };
        let note = tail(note);
        match end {
            End::Exit(0) => Outcome::Worked(note),
            End::Exit(code) if code == u32::from(act::DENIED) => Outcome::Blocked(note),
            End::Exit(code) if code == u32::from(act::FAILED) => Outcome::Failed(note),
            End::Exit(_) | End::TimedOut => Outcome::NotRun(format!("{}: {note}", describe(&end))),
        }
    }

    /// Runs a real tool. It worked when it exits with 0 and prints `expected`.
    pub fn tool(&self, cage: &Cage, fixture: &Fixture, args: &[&str], expected: &str) -> Outcome {
        match self.step(cage, fixture, args, Duration::from_secs(60)) {
            Err(error) => Outcome::Failed(format!("the process did not start: {error}")),
            Ok((End::Exit(0), output)) if output.contains(expected) => {
                Outcome::Worked(tail(&output))
            }
            Ok((end, output)) => {
                let note = format!("{}: {}", describe(&end), tail(&output));
                if denied(&output) {
                    Outcome::Blocked(note)
                } else {
                    Outcome::Failed(note)
                }
            }
        }
    }

    /// Takes back every access entry, then looks for one that is left.
    pub fn take_back(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for path in self.owned.borrow().iter().filter(|path| path.exists()) {
            if let Err(error) = win::set_access(path, &self.owner) {
                lines.push(format!("could not reset {}: {error}", path.display()));
            }
        }
        if let Err(error) = win::set_access_here(&self.profile, &self.profile_access) {
            lines.push(format!("could not reset the profile folder: {error}"));
        }

        let mut paths = vec![self.profile.clone(), self.base.clone()];
        walk(&self.base, &mut |path| paths.push(path.to_owned()));
        for cage in self.cages.iter().flatten() {
            let Some(sid) = cage.sid() else { continue };
            let mut left = Vec::new();
            let mut unread = 0;
            for path in &paths {
                match win::access_of(path) {
                    Ok(access) if access.contains(sid) => left.push(path.display().to_string()),
                    Ok(_) => {}
                    Err(_) => unread += 1,
                }
            }
            lines.push(format!(
                "{}: {} of {} paths still name the cage, {unread} could not be read. {}",
                cage.name(),
                left.len(),
                paths.len(),
                left.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        lines
    }
}

/// Builds a token with a SID that no other account or program has.
fn restricted(name: &'static str, addon: bool, own_desktop: bool) -> io::Result<Cage> {
    use std::hash::{BuildHasher as _, RandomState};
    let random = RandomState::new().hash_one(std::process::id());
    let own = Sid::parse(&format!(
        "S-1-5-21-{}-{}-{}-1001",
        random >> 32,
        random & 0xFFFF_FFFF,
        std::process::id()
    ))?;
    Ok(Cage::Token {
        name,
        token: win::restricted_token(&own, !own_desktop)?,
        station: own_desktop.then(|| Station::create(&own)).transpose()?,
        own,
        addon,
    })
}

/// Adds entries in front of the entries of an access list.
fn with_entries(sddl: &str, entries: &str) -> String {
    let at = sddl.find('(').unwrap_or(sddl.len());
    format!("{}{entries}{}", &sddl[..at], &sddl[at..])
}

pub fn describe(end: &End) -> String {
    match end {
        End::Exit(code) => format!("exit 0x{code:X}"),
        End::TimedOut => "no end within the time limit".to_owned(),
    }
}

pub fn denied(output: &str) -> bool {
    let output = output.to_lowercase();
    ["denied", "eperm", "eacces", "not permitted"]
        .iter()
        .any(|word| output.contains(word))
}

/// Windows takes an AppContainer's temp folder from LOCALAPPDATA and the container's name, and
/// ignores TEMP. The other modes use the same shape.
fn temp(home: &Path, cage: &Cage) -> PathBuf {
    let name = match cage {
        Cage::Container(container) => container.name.as_str(),
        Cage::None | Cage::Token { .. } => "trial",
    };
    local(home)
        .join("Packages")
        .join(name)
        .join("AC")
        .join("Temp")
}

fn local(home: &Path) -> PathBuf {
    home.join("AppData").join("Local")
}

impl Lab {
    fn environment(&self, home: &Path, cage: &Cage) -> Vec<String> {
        let mut all = environment(home, cage);
        if let Cage::Token { addon: true, .. } = cage {
            // A backslash would start an escape in NODE_OPTIONS.
            let addon = self.addon().to_string_lossy().replace('\\', "/");
            all.insert("NODE_OPTIONS".to_owned(), format!("--require \"{addon}\""));
        }
        all.into_iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect()
    }
}

fn environment(home: &Path, cage: &Cage) -> BTreeMap<String, String> {
    let mut all: BTreeMap<String, String> = std::env::vars()
        .filter(|(name, _)| !name.starts_with('='))
        .map(|(name, value)| (name.to_uppercase(), value))
        .collect();
    all.remove("HOMEDRIVE");
    all.remove("HOMEPATH");
    let temp = temp(home, cage);
    for (name, folder) in [
        ("HOME", home),
        ("USERPROFILE", home),
        ("APPDATA", &home.join("AppData").join("Roaming")),
        ("LOCALAPPDATA", &local(home)),
        ("TEMP", &temp),
        ("TMP", &temp),
    ] {
        all.insert(name.to_owned(), folder.to_string_lossy().into_owned());
    }
    all
}

/// Joins arguments so that a Windows program splits them the same way again.
pub fn command_line(args: &[&str]) -> String {
    args.iter()
        .map(|arg| quote(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0;
    for letter in arg.chars() {
        if letter == '\\' {
            backslashes += 1;
            continue;
        }
        let count = if letter == '"' {
            backslashes * 2 + 1
        } else {
            backslashes
        };
        out.push_str(&"\\".repeat(count));
        out.push(letter);
        backslashes = 0;
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

/// Visits everything below `folder`. It does not follow links and junctions.
fn walk(folder: &Path, visit: &mut impl FnMut(&Path)) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        visit(&entry.path());
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            walk(&entry.path(), visit);
        }
    }
}

/// Every name in the tree that Windows or Git reads as `.git`.
pub fn find_git(tree: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(tree, &mut |path| {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if matches!(name.trim_end_matches(['.', ' ']), ".git" | "git~1") {
            found.push(path.to_owned());
        }
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_for_windows() {
        assert_eq!(command_line(&["a", "b c", ""]), r#"a "b c" """#);
        assert_eq!(quote(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quote(r"C:\a b\"), r#""C:\a b\\""#);
        assert_eq!(quote(r"C:\a\b"), r"C:\a\b");
    }

    #[test]
    fn entries_go_in_front() {
        assert_eq!(
            with_entries("D:PAI(A;;FA;;;SY)", "(A;;FR;;;WD)"),
            "D:PAI(A;;FR;;;WD)(A;;FA;;;SY)"
        );
        assert_eq!(with_entries("D:P", "(A;;FR;;;WD)"), "D:P(A;;FR;;;WD)");
    }

    #[test]
    fn a_planted_git_folder_is_found_under_every_name() {
        let tree = std::env::temp_dir().join(format!("trial-scan-{}", std::process::id()));
        for folder in ["one/.git", "two/.GIT", "three/git~1", "four/not.git"] {
            fs::create_dir_all(tree.join(folder)).expect("a temp folder");
        }
        let found = find_git(&tree).len();
        fs::remove_dir_all(&tree).expect("the folder was just created");
        assert_eq!(found, 3);
    }

    #[test]
    fn only_a_refusal_reads_as_denied() {
        assert!(denied("fatal: open /dev/null: Permission denied"));
        assert!(denied(
            "Error: EPERM: operation not permitted, lstat 'C:\\'"
        ));
        assert!(!denied("file not found"));
    }
}
