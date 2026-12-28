use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use crate::git::{Git, GitError};
use crate::os::process::{
    Command, Env, NULL_DEVICE, ProcessError, SystemTools, Until, find_program, run, search_path,
};
use crate::pystr::strip;
use crate::text::redact::{MASK, redact_secrets};
use crate::types::{Ended, ForgeToken};

/// How long a call may take.
const LIMIT: Duration = Duration::from_mins(2);

/// How long it may take if it moves many files or talks to GitHub.
pub(super) const LONG_LIMIT: Duration = Duration::from_mins(10);

/// The only variables of hStack that Git gets too. Others, such as `GIT_DIR`, could lead it away.
const PASSED_ON: [&str; 5] = ["USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR"];

const AUTHOR: [&str; 2] = [
    "user.name=hStack Control Plane",
    "user.email=hstack-control-plane@local",
];

/// Takes away every helper that Git knows, and adds one that reads the token from the environment.
/// Git asks that one only for a login to `https://github.com`.
const TOKEN_HELPER: [&str; 2] = [
    "credential.helper=",
    concat!(
        r#"credential.https://github.com.helper=!f() { test "$1" = get || exit 0; "#,
        r#"printf 'username=x-access-token\npassword=%s\n' "$GH_TOKEN"; }; f"#,
    ),
];

/// How many characters an error shows of what a program said.
const TAIL: usize = 2000;

/// The arguments of a call, each a text or a path.
macro_rules! args {
    ($($arg:expr),+ $(,)?) => {
        &[$(std::ffi::OsString::from($arg)),+]
    };
}
pub(super) use args;

/// One call of Git, with all that it gets beside the command itself.
pub(super) struct Call<'a> {
    git: &'a Git,
    options: Vec<OsString>,
    place: Vec<OsString>,
    env: Vec<(&'static str, OsString)>,
    token: Option<&'a ForgeToken>,
    stdin: Option<&'a [u8]>,
    limit: Duration,
}

/// What Git said, and its exit code.
pub(super) struct Answer {
    pub(super) code: i32,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
}

impl Git {
    /// A call that needs no repository.
    pub(super) fn call(&self) -> Call<'_> {
        self.call_in(&[])
    }

    /// A call in a checkout. Git reads the `.git` there, so no worker may have written to it.
    pub(super) fn in_checkout(&self, folder: &Path) -> Call<'_> {
        self.call_in(args!["-C", folder])
    }

    /// A call in a bare repository.
    pub(super) fn in_bare(&self, repo: &Path) -> Call<'_> {
        self.call_in(&[option("--git-dir=", repo)])
    }

    /// A call on the files of a folder that reads only the bare repository. What a worker wrote to
    /// a `.git` in the folder has no say.
    pub(super) fn on_files(&self, folder: &Path, repo: &Path) -> Call<'_> {
        self.call_in(args![
            "-C",
            folder,
            option("--git-dir=", repo),
            option("--work-tree=", folder),
        ])
    }

    fn call_in(&self, place: &[OsString]) -> Call<'_> {
        Call {
            git: self,
            options: vec![],
            place: place.to_vec(),
            env: vec![],
            token: None,
            stdin: None,
            limit: LIMIT,
        }
    }
}

fn option(name: &str, path: &Path) -> OsString {
    let mut option = OsString::from(name);
    option.push(path);
    option
}

impl<'a> Call<'a> {
    pub(super) fn config(mut self, setting: &str) -> Self {
        self.options.extend_from_slice(args!["-c", setting]);
        self
    }

    /// Makes hStack the author of the commit that this call makes.
    pub(super) fn by_hstack(self) -> Self {
        AUTHOR.into_iter().fold(self, Self::config)
    }

    /// Lets Git log in to GitHub.
    pub(super) fn login(mut self, token: &'a ForgeToken) -> Self {
        self.token = Some(token);
        TOKEN_HELPER
            .into_iter()
            .fold(self, Self::config)
            .env("GH_TOKEN", token.expose())
    }

    pub(super) fn env(mut self, name: &'static str, value: impl Into<OsString>) -> Self {
        self.env.push((name, value.into()));
        self
    }

    pub(super) fn stdin(mut self, input: &'a [u8]) -> Self {
        self.stdin = Some(input);
        self
    }

    pub(super) fn limit(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }

    /// Runs a command of Git, whatever its exit code.
    pub(super) fn run(&self, args: &[OsString]) -> Result<Answer, GitError> {
        let env = self.variables()?;
        let git = find_program("git", &env).ok_or_else(|| {
            let path = env.get("PATH").map(|path| path.to_string_lossy());
            GitError::NotFound(path.unwrap_or_default().into_owned())
        })?;
        let mut command = Command::new(git, &env, self.limit)
            .args(lockout())
            .args(self.words(args))
            .until(Until::OutputEnds);
        command.stdin = self.stdin;
        let exit = run(&command).map_err(|error| match error {
            ProcessError::Stopped(stopped) => stopped.into(),
            ProcessError::Start(source) | ProcessError::Lost(source) => GitError::NotStarted {
                args: self.shown(args),
                source,
            },
        })?;
        match exit.end {
            Ended::Exited(code) => Ok(Answer {
                code,
                stdout: exit.stdout,
                stderr: exit.stderr,
            }),
            Ended::TimedOut => Err(GitError::TimedOut {
                args: self.shown(args),
                seconds: self.limit.as_secs(),
            }),
        }
    }

    /// Runs a command of Git that has to work.
    pub(super) fn checked(&self, args: &[OsString]) -> Result<Answer, GitError> {
        let answer = self.run(args)?;
        if answer.code == 0 {
            Ok(answer)
        } else {
            Err(self.failed(args, &answer))
        }
    }

    /// The error for a command that gave this answer.
    pub(super) fn failed(&self, args: &[OsString], answer: &Answer) -> GitError {
        GitError::Failed {
            args: self.shown(args),
            code: answer.code,
            stderr: tail(&text_of(&answer.stderr), self.token),
        }
    }

    fn variables(&self) -> Result<Env, GitError> {
        let mut env: Env = PASSED_ON
            .into_iter()
            .filter_map(|name| Some((name.to_owned(), env::var_os(name)?)))
            .collect();
        let path = search_path(&[&self.git.toolchain], SystemTools::Base)?;
        env.insert("PATH".to_owned(), path);
        for (name, value) in [
            ("HOME", NULL_DEVICE),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", NULL_DEVICE),
        ] {
            env.insert(name.to_owned(), value.into());
        }
        let own = self.env.iter().cloned();
        env.extend(own.map(|(name, value)| (name.to_owned(), value)));
        Ok(env)
    }

    /// The words behind the options that every call has.
    fn words<'b>(&'b self, args: &'b [OsString]) -> impl Iterator<Item = &'b OsString> {
        self.options.iter().chain(&self.place).chain(args)
    }

    fn shown(&self, args: &[OsString]) -> String {
        let words: Vec<_> = self
            .words(args)
            .map(|word| word.to_string_lossy())
            .collect();
        hide(&words.join(" "), self.token)
    }
}

impl Answer {
    /// What it printed, as text.
    pub(super) fn text(&self) -> String {
        text_of(&self.stdout)
    }

    /// The single value that it printed.
    pub(super) fn value(&self) -> String {
        strip(&self.text()).to_owned()
    }
}

/// Options that keep the hooks and the file system monitor of every repository from running.
fn lockout() -> Vec<OsString> {
    args![
        "-c",
        format!("core.hooksPath={NULL_DEVICE}"),
        "-c",
        "core.fsmonitor=false",
        "-c",
        "advice.detachedHead=false",
        "-c",
        "init.defaultBranch=hstack-unborn",
    ]
    .to_vec()
}

/// Reads an output as the text mode of Python does, for which each line ends with `\n`.
fn text_of(output: &[u8]) -> String {
    String::from_utf8_lossy(output)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

/// The end of what a program said, without secrets. They go first, because half of one that a cut
/// leaves looks like none.
pub(super) fn tail(output: &str, token: Option<&ForgeToken>) -> String {
    let hidden = hide(output, token);
    let hidden = strip(&hidden);
    let start = hidden.char_indices().rev().nth(TAIL - 1);
    hidden[start.map_or(0, |(at, _)| at)..].to_owned()
}

pub(super) fn hide(text: &str, token: Option<&ForgeToken>) -> String {
    match token {
        Some(token) => redact_secrets(&text.replace(token.expose(), MASK)),
        None => redact_secrets(text),
    }
}
