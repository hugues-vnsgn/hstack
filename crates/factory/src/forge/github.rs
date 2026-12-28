use std::env;
use std::path::Path;
use std::time::Duration;

use crate::forge::ForgeError;
use crate::git::{ForgeRemote, Mirror};
use crate::os::process::{
    Command, Env, ProcessError, SystemTools, Until, find_program, run, search_path,
};
use crate::os::user;
use crate::pystr::{repr, strip};
use crate::scratch::Scratch;
use crate::text::private_paths::PathHider;
use crate::text::redact::redact_secrets;
use crate::types::{
    CommitId, Ended, ForgeToken, GitHubIssue, GithubLogin, GithubRepo, PrDraft, PrInfo,
    PullRequest, RepoConfig, RunRecord,
};

/// How long a call of `gh` may take.
const LIMIT: Duration = Duration::from_mins(2);

/// The variables of hStack that `gh` gets too, when it looks for the login of the user. A token in
/// hStack's own environment is not among them, because it may be of another account.
const OWN_LOGIN: [&str; 8] = [
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "XDG_CONFIG_HOME",
    "GH_CONFIG_DIR",
];

/// How many characters an error shows of what `gh` said.
const TAIL: usize = 500;

/// Finds the repository on GitHub that an `origin` names, with `https` or with `git@`.
///
/// # Errors
///
/// If it is on another host, or no repository can have this name.
pub fn parse_github_repo(origin_url: &str) -> Result<GithubRepo, ForgeError> {
    let after_host = |start: &str, end: char| {
        let (host, path) = origin_url.strip_prefix(start)?.split_once(end)?;
        host.eq_ignore_ascii_case("github.com").then_some(path)
    };
    let parse = || {
        let path = after_host("https://", '/').or_else(|| after_host("git@", ':'))?;
        let path = path.strip_suffix('/').unwrap_or(path);
        let (owner, name) = path.split_once('/')?;
        GithubRepo::new(owner, name.strip_suffix(".git").unwrap_or(name))
    };
    parse().ok_or_else(|| {
        ForgeError::Refused(format!(
            "origin {} is not https://github.com/<owner>/<repo> or git@github.com:<owner>/<repo>",
            repr(&redact_secrets(origin_url))
        ))
    })
}

/// Asks `gh` for the token of an account. `hstack doctor` only wants to know that there is one.
///
/// # Errors
///
/// If the account is no login, if `gh` does not know it, and if the answer is no token.
pub fn read_token(account: &str, toolchain: &Path) -> Result<ForgeToken, ForgeError> {
    if account.parse::<GithubLogin>().is_err() {
        let account = repr(account);
        return refused(format!("forge_account {account} is not a GitHub login"));
    }
    let command = format!("`gh auth token --user {account}`");
    let said = run_gh(LIMIT, &["auth", "token", "--user", account], toolchain)?;
    if said.code != 0 {
        let (code, said) = (said.code, tail(&said.stderr));
        return refused(format!("{command} failed with exit {code}: {said}"));
    }
    let token = said.stdout.strip_suffix(b"\n").unwrap_or(&said.stdout);
    let Some(token) = str::from_utf8(token).ok().filter(|text| text.is_ascii()) else {
        return refused(format!("{command} printed a token that is not ASCII"));
    };
    ForgeToken::new(token.to_owned())
        .or_else(|_| refused(format!("{command} printed an empty or multi-line token")))
}

/// # Errors
///
/// If the run is not VERIFIED, or `commit` is not its last one.
pub fn check_publishable(run: &RunRecord, commit: &CommitId) -> Result<(), ForgeError> {
    let _ = (run, commit);
    todo!()
}

/// Checks everything about a pull request that needs no login, and gives the repository for it.
///
/// # Errors
///
/// As [`check_publishable`], if the mirror's branch is another commit by now, and if the draft or a
/// commit message shows a private path.
pub fn verify_publish_preconditions(
    run: &RunRecord,
    repo: &RepoConfig,
    mirror: &Mirror,
    commit: &CommitId,
    draft: &PrDraft,
    hider: &PathHider,
) -> Result<GithubRepo, ForgeError> {
    let _ = (run, repo, mirror, commit, draft, hider);
    todo!()
}

/// Checks everything about a merge that needs no login, and gives the repository for it.
///
/// # Errors
///
/// If the run is not PR_OPENED, has no pull request, or `commit` is not its last one.
pub fn verify_merge_preconditions(
    run: &RunRecord,
    repo: &RepoConfig,
    mirror: &Mirror,
    commit: &CommitId,
) -> Result<GithubRepo, ForgeError> {
    let _ = (run, repo, mirror, commit);
    todo!()
}

/// One repository on GitHub, with the login of its forge account.
///
/// Each call starts `gh` in an empty folder of its own, so no config of a repo has a say.
#[derive(Debug)]
pub struct Forge<'a> {
    repo: GithubRepo,
    remote: ForgeRemote,
    config: &'a RepoConfig,
    scratch: &'a Scratch,
}

impl<'a> Forge<'a> {
    /// Reads the token of the repo's forge account.
    ///
    /// # Errors
    ///
    /// As [`read_token`].
    pub fn login(
        config: &'a RepoConfig,
        repo: GithubRepo,
        scratch: &'a Scratch,
    ) -> Result<Self, ForgeError> {
        let token = read_token(&config.forge_account, &config.toolchain_path)?;
        let remote = ForgeRemote {
            url: repo.https_url(),
            token,
        };
        Ok(Self {
            repo,
            remote,
            config,
            scratch,
        })
    }

    pub fn repo(&self) -> &GithubRepo {
        &self.repo
    }

    /// Where Git fetches from and pushes to, with the same login.
    pub fn remote(&self) -> &ForgeRemote {
        &self.remote
    }

    /// Pushes the commit of a VERIFIED run to its branch.
    ///
    /// # Errors
    ///
    /// As [`check_publishable`], and if the run is of another repo. A push that failed is [`ForgeError::Unknown`].
    pub fn push_verified_branch(
        &self,
        run: &RunRecord,
        mirror: &Mirror,
        commit: &CommitId,
    ) -> Result<(), ForgeError> {
        let _ = (run, mirror, commit);
        todo!()
    }

    /// Opens the pull request of a VERIFIED run whose branch is on GitHub.
    ///
    /// # Errors
    ///
    /// As [`check_publishable`], and if the draft shows a private path. A `gh` that failed is
    /// [`ForgeError::Unknown`].
    pub fn open_verified_pr(
        &self,
        run: &RunRecord,
        commit: &CommitId,
        draft: &PrDraft,
        hider: &PathHider,
    ) -> Result<PullRequest, ForgeError> {
        let _ = (run, commit, draft, hider, self.config, self.scratch);
        todo!()
    }

    /// The pull request of a branch, open or not. `None` if there is none.
    ///
    /// # Errors
    ///
    /// If `gh` fails, and if there is more than one.
    pub fn find_pr_for_branch(&self, branch: &str) -> Result<Option<PrInfo>, ForgeError> {
        let _ = branch;
        todo!()
    }

    /// # Errors
    ///
    /// If `gh` fails or answers with something else.
    pub fn inspect_pr(&self, number: u64) -> Result<PrInfo, ForgeError> {
        let _ = number;
        todo!()
    }

    /// Whether the checks of a pull request let it be merged. None at all is fine.
    ///
    /// # Errors
    ///
    /// If one failed, was canceled or still runs. The message names each of them.
    pub fn check_pr_checks(&self, number: u64) -> Result<(), ForgeError> {
        let _ = number;
        todo!()
    }

    /// Squash-merges a pull request, only if its last commit is still `head_sha`.
    ///
    /// Gives `pr` back, which is merged now.
    ///
    /// # Errors
    ///
    /// A `gh` that failed is [`ForgeError::Unknown`].
    pub fn execute_pr_merge(&self, pr: PullRequest) -> Result<PullRequest, ForgeError> {
        let _ = pr;
        todo!()
    }

    /// Reads an issue. Checks its form, but not who wrote it.
    ///
    /// # Errors
    ///
    /// If `gh` fails or answers with something else.
    pub fn fetch_issue(&self, number: u64) -> Result<GitHubIssue, ForgeError> {
        let _ = number;
        todo!()
    }
}

fn refused<T>(text: String) -> Result<T, ForgeError> {
    Err(ForgeError::Refused(text))
}

/// What `gh` said, and its exit code.
struct Answer {
    code: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// Runs `gh` with the login of the user, whatever its exit code.
fn run_gh(limit: Duration, args: &[&str], toolchain: &Path) -> Result<Answer, ForgeError> {
    let env = own_login(toolchain)?;
    let Some(gh) = find_program("gh", &env) else {
        let path = env["PATH"].to_string_lossy();
        return refused(format!("gh not found on PATH {path}"));
    };
    let what = format!("gh {}", args[..2].join(" "));
    let command = Command::new(gh, &env, limit)
        .args(args)
        .until(Until::OutputEnds);
    let exit = run(&command).or_else(|error| match error {
        ProcessError::Stopped(stopped) => Err(stopped.into()),
        ProcessError::Start(error) => {
            let error = redact_secrets(&error.to_string());
            refused(format!("cannot start {what}: {error}"))
        }
    })?;
    match exit.end {
        Ended::Exited(code) => Ok(Answer {
            code,
            stdout: exit.stdout,
            stderr: exit.stderr,
        }),
        Ended::TimedOut => refused(format!("{what} timed out after {}s", limit.as_secs())),
    }
}

/// All variables that `gh` gets to find the login of the user.
fn own_login(toolchain: &Path) -> Result<Env, ForgeError> {
    let home =
        user::home().or_else(|error| refused(format!("cannot find the home folder: {error}")))?;
    let own_tools = home.join(".local").join("bin");
    let path = search_path(&[toolchain, &own_tools], SystemTools::WithPackages)
        .or_else(|error| refused(format!("toolchain_path {error}")))?;
    let mut env: Env = OWN_LOGIN
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), env::var_os(name)?)))
        .collect();
    env.insert("PATH".to_owned(), path);
    for name in ["GH_PROMPT_DISABLED", "GH_NO_UPDATE_NOTIFIER", "NO_COLOR"] {
        env.insert(name.to_owned(), "1".into());
    }
    Ok(env)
}

/// The end of what `gh` said, without secrets. They go first, because half of one that a cut
/// leaves looks like none.
fn tail(output: &[u8]) -> String {
    let hidden = redact_secrets(&String::from_utf8_lossy(output));
    let hidden = strip(&hidden);
    let start = hidden.char_indices().rev().nth(TAIL - 1);
    hidden[start.map_or(0, |(at, _)| at)..].to_owned()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::os::testing::{another_hstack, write_program};

    fn gh(script: &str) -> TempDir {
        let toolchain = tempdir().unwrap();
        write_program(
            &toolchain.path().join("gh"),
            &format!("#!/bin/sh\n{script}\n"),
        );
        toolchain
    }

    /// Asks for a token with the variables that the test below gave it.
    #[test]
    #[ignore = "another test starts it as a process of its own"]
    fn asks_for_a_token() {
        if let Some(toolchain) = env::var_os("HSTACK_TEST_FILE") {
            let token = read_token("octo", Path::new(&toolchain)).unwrap();
            assert_eq!(token.expose(), "gho_abc");
        }
    }

    #[test]
    fn gh_gets_the_login_of_the_user_and_no_token_of_hstack() {
        let toolchain = gh("env > \"${0%/*}/env\"; echo gho_abc");
        let asked = another_hstack(module_path!(), "asks_for_a_token")
            .env("HSTACK_TEST_FILE", toolchain.path())
            .envs([("GH_TOKEN", "other"), ("GITHUB_TOKEN", "other")])
            .envs([("GH_CONFIG_DIR", "/gh"), ("XDG_CONFIG_HOME", "/xdg")])
            .status()
            .unwrap();
        assert!(asked.success());
        let given = fs::read_to_string(toolchain.path().join("env")).unwrap();
        let given: BTreeMap<&str, &str> = given
            .lines()
            .filter_map(|line| line.split_once('='))
            .collect();
        for name in ["GH_PROMPT_DISABLED", "GH_NO_UPDATE_NOTIFIER", "NO_COLOR"] {
            assert_eq!(given.get(name), Some(&"1"), "{name}");
        }
        assert_eq!(given["GH_CONFIG_DIR"], "/gh");
        assert_eq!(given["XDG_CONFIG_HOME"], "/xdg");
        assert!(given.contains_key("HOME") && given.contains_key("PATH"));
        for name in ["GH_TOKEN", "GITHUB_TOKEN", "HSTACK_TEST_FILE"] {
            assert_eq!(given.get(name), None, "{name}");
        }
    }

    #[test]
    fn a_gh_that_does_not_answer_is_stopped() {
        let toolchain = gh("sleep 60");
        let asked = ["auth", "token", "--user", "octo"];
        let refused = run_gh(Duration::from_secs(1), &asked, toolchain.path()).err();
        assert_eq!(
            refused.unwrap().to_string(),
            "gh auth token timed out after 1s"
        );
    }

    #[test]
    fn a_toolchain_that_no_path_can_hold_is_refused_before_gh_starts() {
        let toolchain = Path::new("/a:/b");
        let refused = read_token("octo", toolchain).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "toolchain_path /a:/b must not contain ':'"
        );
    }

    #[test]
    fn a_long_complaint_is_cut_after_its_secrets_are_hidden() {
        let secret = format!("gho_{}", "a1".repeat(18));
        let said = format!("{secret}{}", " x".repeat(TAIL / 2 - 10));
        let shown = tail(said.as_bytes());
        assert!(!shown.contains("a1"), "{shown}");
        assert_eq!(tail("é".repeat(600).as_bytes()).chars().count(), TAIL);
    }
}
