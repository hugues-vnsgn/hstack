use std::env;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::draft;
use crate::forge::ForgeError;
use crate::git::{ForgeRemote, Git, GitError, Mirror};
use crate::os::fs::{Readers, create_file};
use crate::os::process::{
    Command, Env, ProcessError, SystemTools, Until, find_program, run, search_path,
};
use crate::os::user;
use crate::pystr::{self, repr, strip};
use crate::scratch::{Scratch, TempFolder};
use crate::text::json;
use crate::text::private_paths::PathHider;
use crate::text::redact::{MASK, redact_secrets};
use crate::types::{
    CommitId, Ended, ForgeToken, GitHubIssue, GithubLogin, GithubRepo, PrDraft, PrInfo, PrState,
    PullRequest, RepoConfig, RunRecord, RunState,
};

/// How long a call of `gh` may take.
const LIMIT: Duration = Duration::from_secs(120);

/// The variables of hStack that `gh` gets too, when it looks for the login of the user. A token in
/// hStack's own environment is not among them, because it may be of another account.
const OWN_LOGIN: [&str; 6] = ["HOME", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL"];

/// Where `gh` looks for the login of the user, and nowhere for a token of hStack.
const AUTH_CONFIG: [&str; 2] = ["XDG_CONFIG_HOME", "GH_CONFIG_DIR"];

/// How many characters an error shows of what `gh` said.
const TAIL: usize = 500;

/// What hStack asks about a pull request.
const PR_FIELDS: &str = "--json=number,url,state,headRefOid,baseRefName,isCrossRepository";
/// Without it `gh` lists the 30 newest, and those of forks could hide the one of the run.
const PR_LIMIT: &str = "--limit=1000";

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
    let said = run_gh(
        LIMIT,
        &["auth", "token", "--user", account],
        Some(toolchain),
        None,
        None,
        Mode::Read,
    )?;
    if said.code != 0 {
        let (code, said) = (said.code, tail(&said.stderr, None));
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
    if run.state != RunState::Verified {
        return refused(format!(
            "run {} is {}, not VERIFIED; refusing to publish",
            run.run_id, run.state
        ));
    }
    if run.head_sha.as_ref() != Some(commit) {
        return refused(format!(
            "--sha {commit} does not match run {} head_sha {}",
            run.run_id,
            shown_sha(run.head_sha.as_ref())
        ));
    }
    Ok(())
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
    check_publishable(run, commit)?;
    check_repo(run, repo)?;
    if let Some(problem) = draft::private_draft_text(&run.run_id, draft, hider) {
        return refused(problem);
    }
    let toolchain = &repo.toolchain_path;
    let wrapped =
        |error: GitError| git_wrapped(error, format!("refusing to publish run {}", run.run_id));
    Git::new(toolchain)
        .check_branch(&run.base_branch)
        .map_err(wrapped)?;
    let mirror_sha = mirror.branch(&run.branch_name).map_err(wrapped)?;
    let origin_url = mirror.origin_url().map_err(wrapped)?;
    let messages = mirror
        .commit_messages(&run.base_sha, commit)
        .map_err(wrapped)?;
    if mirror_sha != *commit {
        return refused(format!(
            "mirror refs/heads/{} is {mirror_sha}, not {commit}; refusing to publish a drifted branch",
            run.branch_name
        ));
    }
    if hider.hide(&messages) != messages {
        return refused(format!(
            "run {} commit message holds a private path; refusing to publish. Run `hstack close {}`, fix the spec and start a new run",
            run.run_id, run.run_id
        ));
    }
    parse_github_repo(&origin_url)
}

/// Checks everything about a merge that needs no login, and gives the repository that `origin` of
/// the owner's checkout names now.
///
/// # Errors
///
/// If the run is not PR_OPENED, has no pull request, or `commit` is not its last one.
pub fn verify_merge_preconditions(
    run: &RunRecord,
    repo: &RepoConfig,
    commit: &CommitId,
) -> Result<GithubRepo, ForgeError> {
    if run.state != RunState::PrOpened {
        return refused(format!(
            "run {} is {}, not PR_OPENED; refusing to merge",
            run.run_id, run.state
        ));
    }
    let (Some(number), Some(_)) = (run.pr_number, run.pr_url.as_ref()) else {
        return refused(format!(
            "run {} has no pull request recorded; refusing to merge",
            run.run_id
        ));
    };
    require_number(number, "PR")?;
    if run.head_sha.as_ref() != Some(commit) {
        return refused(format!(
            "--sha {commit} does not match run {} head_sha {}",
            run.run_id,
            shown_sha(run.head_sha.as_ref())
        ));
    }
    check_repo(run, repo)?;
    let origin_url = Git::new(&repo.toolchain_path)
        .origin_url(&repo.repo_path)
        .map_err(|error| git_wrapped(error, format!("refusing to merge run {}", run.run_id)))?;
    parse_github_repo(&origin_url)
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
        Ok(Self::with_token(config, repo, scratch, token))
    }

    /// A login for a token that the caller already read.
    pub fn with_token(
        config: &'a RepoConfig,
        repo: GithubRepo,
        scratch: &'a Scratch,
        token: ForgeToken,
    ) -> Self {
        let remote = ForgeRemote {
            url: repo.https_url(),
            token,
        };
        Self {
            repo,
            remote,
            config,
            scratch,
        }
    }

    /// Runs `gh` in a temporary folder, or in `folder`, and refuses a call that failed.
    ///
    /// A failed write is [`ForgeError::Unknown`]; a failed read is [`ForgeError::Refused`].
    fn gh(
        &self,
        args: &[&str],
        mode: Mode,
        folder: Option<TempFolder<'_>>,
    ) -> Result<Answer, ForgeError> {
        let folder = match folder {
            Some(folder) => folder,
            None => self.scratch.temp_folder("hstack-gh-")?,
        };
        let token = self.remote.token.expose();
        let said = run_gh(
            LIMIT,
            args,
            Some(&self.config.toolchain_path),
            Some(token),
            Some(folder.path()),
            mode,
        );
        drop(folder);
        let said = said?;
        if said.code != 0 {
            let message = format!(
                "{} failed with exit {}: {}",
                gh_what(args),
                said.code,
                tail(stderr_or_stdout(&said), Some(token))
            );
            return Err(failed(mode, message));
        }
        Ok(said)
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
        check_publishable(run, commit)?;
        check_repo(run, self.config)?;
        require_branch(&self.config.toolchain_path, &run.branch_name)?;
        check_branch_not_base(run)?;
        let token = self.remote.token.expose();
        mirror
            .push(commit, &run.branch_name, &self.remote)
            .map_err(|error| match error {
                GitError::Stopped(stopped) => ForgeError::Stopped(stopped),
                other => ForgeError::Unknown(format!(
                    "push of {} failed: {}",
                    run.branch_name,
                    scrub(&other.to_string(), Some(token))
                )),
            })?;
        Ok(())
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
        check_publishable(run, commit)?;
        check_repo(run, self.config)?;
        require_branch(&self.config.toolchain_path, &run.base_branch)?;
        require_branch(&self.config.toolchain_path, &run.branch_name)?;
        check_branch_not_base(run)?;
        if let Some(problem) = draft::private_draft_text(&run.run_id, draft, hider) {
            return refused(problem);
        }
        let token = self.remote.token.expose();
        let repo = self.repo.to_string();
        let folder = self.scratch.temp_folder("hstack-pr-")?;
        let body_file = folder.path().join("body.md");
        create_file(&body_file, draft.body().as_bytes(), Readers::Owner)?;
        let repo_arg = format!("--repo={repo}");
        let base_arg = format!("--base={}", run.base_branch);
        let head_arg = format!("--head={}", run.branch_name);
        let title_arg = format!("--title={}", draft.title());
        let body_arg = format!("--body-file={}", body_file.display());
        let args = [
            "pr", "create", &repo_arg, &base_arg, &head_arg, &title_arg, &body_arg,
        ];
        let said = self.gh(&args, Mode::Write, Some(folder))?;
        let stdout = String::from_utf8_lossy(&said.stdout);
        let (number, url) = pr_url(&stdout, &repo, token)?;
        Ok(PullRequest {
            number,
            url,
            head_sha: commit.clone(),
            branch_name: run.branch_name.clone(),
        })
    }

    /// The pull request of a branch, open or not. `None` if there is none.
    ///
    /// Anyone can open one from a fork with a branch of the same name, so those do not count.
    ///
    /// # Errors
    ///
    /// If `gh` fails, and if there is more than one.
    pub fn find_pr_for_branch(&self, branch: &str) -> Result<Option<PrInfo>, ForgeError> {
        require_branch(&self.config.toolchain_path, branch)?;
        let token = self.remote.token.expose();
        let repo = self.repo.to_string();
        let repo_arg = format!("--repo={repo}");
        let head_arg = format!("--head={branch}");
        let args = [
            "pr",
            "list",
            &repo_arg,
            &head_arg,
            "--state=all",
            PR_LIMIT,
            PR_FIELDS,
        ];
        let said = self.gh(&args, Mode::Read, None)?;
        let raw = parse_gh_json(&said.stdout, "gh pr list", token)?;
        let Value::Array(items) = raw else {
            return refused("gh pr list returned non-array JSON".to_owned());
        };
        let parse = |item| parse_pr_info(item, &repo, "gh pr list", token);
        let mut own = items.iter().map(parse).collect::<Result<Vec<_>, _>>()?;
        own.retain(|info| !info.is_from_fork);
        if own.len() > 1 {
            return refused(format!(
                "gh pr list returned {} pull requests for branch {branch}; refusing to guess",
                own.len()
            ));
        }
        match own.pop() {
            Some(info) if !info.repo.is_same_as(&self.repo) => refused(other_url(
                "gh pr list",
                &info.url,
                &repo,
                info.number,
                token,
            )),
            found => Ok(found),
        }
    }

    /// What GitHub says about the pull request at `url`, which the ledger has for a run.
    ///
    /// GitHub leads the address of a renamed repository to the new one.
    ///
    /// # Errors
    ///
    /// If `gh` fails or answers with something else, and if the pull request is in another
    /// repository than this one.
    pub fn inspect_pr(&self, number: u64, url: &str) -> Result<PrInfo, ForgeError> {
        require_number(number, "PR")?;
        let token = self.remote.token.expose();
        let repo = self.repo.to_string();
        // `gh` would take anything else as a branch or an option.
        if parse_pr_url(url).is_none_or(|(_, recorded)| recorded != number.to_string()) {
            return refused(format!(
                "the recorded URL {} is not the address of PR #{number} on GitHub",
                quoted(url, token)
            ));
        }
        let args = ["pr", "view", url, PR_FIELDS];
        let said = self.gh(&args, Mode::Read, None)?;
        let raw = parse_gh_json(&said.stdout, "gh pr view", token)?;
        let info = parse_pr_info(&raw, &repo, "gh pr view", token)?;
        if info.number != number {
            return refused(format!(
                "gh pr view returned PR #{}, expected #{number}",
                info.number
            ));
        }
        if !info.repo.is_same_as(&self.repo) {
            let there = &info.repo;
            return refused(format!(
                "PR #{number} is in {there}, but `origin` names {repo}. Set `origin` to {there} and \
                 try again"
            ));
        }
        Ok(info)
    }

    /// Whether the checks of a pull request let it be merged. No checks at all is a refusal.
    ///
    /// # Errors
    ///
    /// If there are no checks at all, or if one failed, was canceled or still runs. The message names each of them.
    pub fn check_pr_checks(&self, number: u64) -> Result<(), ForgeError> {
        require_number(number, "PR")?;
        let token = self.remote.token.expose();
        let repo = self.repo.to_string();
        let number_text = number.to_string();
        let repo_arg = format!("--repo={repo}");
        let args = [
            "pr",
            "checks",
            &number_text,
            &repo_arg,
            "--json=name,bucket",
        ];
        let said = self.gh(&args, Mode::Read, None)?;
        let raw = parse_gh_json(&said.stdout, "gh pr checks", token)?;
        let checks = parse_pr_checks(&raw, token)?;
        let mut refusing: Vec<(usize, &PrCheck)> = checks
            .iter()
            .filter_map(|check| check.bucket.refusal_rank().map(|rank| (rank, check)))
            .collect();
        refusing.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.1.name.cmp(&right.1.name))
        });
        if !refusing.is_empty() {
            let names = refusing
                .iter()
                .map(|(_, check)| {
                    format!("{} ({})", quoted(&check.name, token), check.bucket.as_str())
                })
                .collect::<Vec<_>>()
                .join(", ");
            let names: String = names.chars().take(TAIL).collect();
            return refused(format!(
                "gh pr checks: {} of {} checks did not pass: {names}",
                refusing.len(),
                checks.len()
            ));
        }
        Ok(())
    }

    /// Asks GitHub to squash-merge a pull request, only if its last commit is still `head_sha`.
    ///
    /// It can be open after that, because a merge queue takes it first.
    ///
    /// # Errors
    ///
    /// A `gh` that failed is [`ForgeError::Unknown`].
    pub fn execute_pr_merge(&self, pr: &PullRequest) -> Result<(), ForgeError> {
        require_number(pr.number, "PR")?;
        let repo = self.repo.to_string();
        let number_text = pr.number.to_string();
        let repo_arg = format!("--repo={repo}");
        let commit_arg = format!("--match-head-commit={}", pr.head_sha);
        let args = [
            "pr",
            "merge",
            &number_text,
            &repo_arg,
            "--squash",
            &commit_arg,
        ];
        self.gh(&args, Mode::Write, None)?;
        Ok(())
    }

    /// Reads an issue. Checks its form, but not who wrote it.
    ///
    /// # Errors
    ///
    /// If `gh` fails or answers with something else.
    pub fn fetch_issue(&self, number: u64) -> Result<GitHubIssue, ForgeError> {
        require_number(number, "issue")?;
        let token = self.remote.token.expose();
        let repo = self.repo.to_string();
        let endpoint = format!("repos/{repo}/issues/{number}");
        let args = ["api", &endpoint];
        let said = self.gh(&args, Mode::Read, None)?;
        let what = format!("gh api {endpoint}");
        let raw = parse_gh_json(&said.stdout, &what, token)?;
        parse_github_issue(&raw, number, &what, token)
    }
}

fn refused<T>(text: String) -> Result<T, ForgeError> {
    Err(ForgeError::Refused(text))
}

fn gh_what(args: &[&str]) -> String {
    format!(
        "gh {}",
        args.iter().take(2).copied().collect::<Vec<_>>().join(" ")
    )
}

#[derive(Debug, Clone, Copy)]
enum Mode {
    Read,
    Write,
}

fn failed(mode: Mode, message: String) -> ForgeError {
    match mode {
        Mode::Write => ForgeError::Unknown(message),
        Mode::Read => ForgeError::Refused(message),
    }
}

fn shown_sha(sha: Option<&CommitId>) -> String {
    sha.map_or_else(|| "None".to_owned(), ToString::to_string)
}

fn check_repo(run: &RunRecord, repo: &RepoConfig) -> Result<(), ForgeError> {
    if run.repo_id != repo.repo_id {
        return refused(format!(
            "run {} belongs to repo {}, not {}",
            run.run_id, run.repo_id, repo.repo_id
        ));
    }
    Ok(())
}

fn git_wrapped(error: GitError, prefix: String) -> ForgeError {
    match error {
        GitError::Stopped(stopped) => ForgeError::Stopped(stopped),
        other => ForgeError::Refused(format!("{prefix}: {other}")),
    }
}

fn require_branch(toolchain: &Path, branch: &str) -> Result<(), ForgeError> {
    match Git::new(toolchain).check_branch(branch) {
        Ok(()) => Ok(()),
        Err(GitError::Stopped(stopped)) => Err(ForgeError::Stopped(stopped)),
        Err(error) => Err(ForgeError::Refused(error.to_string())),
    }
}

fn require_number(number: u64, what: &str) -> Result<(), ForgeError> {
    if number < 1 {
        refused(format!("invalid {what} number {number}"))
    } else {
        Ok(())
    }
}

fn check_branch_not_base(run: &RunRecord) -> Result<(), ForgeError> {
    if run.branch_name == run.base_branch {
        return refused(format!(
            "run {} branch {} is its base branch; refusing to publish",
            run.run_id, run.branch_name
        ));
    }
    Ok(())
}

/// What `gh` said, and its exit code.
#[derive(Debug)]
struct Answer {
    code: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn stderr_or_stdout(said: &Answer) -> &[u8] {
    if said.stderr.is_empty() {
        &said.stdout
    } else {
        &said.stderr
    }
}

/// Runs `gh` with the login of the user, whatever its exit code.
fn run_gh(
    limit: Duration,
    args: &[&str],
    toolchain: Option<&Path>,
    token: Option<&str>,
    cwd: Option<&Path>,
    mode: Mode,
) -> Result<Answer, ForgeError> {
    let env = gh_env(toolchain, token)?;
    let Some(gh) = find_program("gh", &env) else {
        let path = env["PATH"].to_string_lossy();
        return refused(format!("gh not found on PATH {path}"));
    };
    let what = gh_what(args);
    let mut command = Command::new(gh, &env, limit)
        .args(args)
        .until(Until::OutputEnds);
    if let Some(folder) = cwd {
        command = command.cwd(folder);
    }
    let exit = match run(&command) {
        Ok(exit) => exit,
        Err(ProcessError::Stopped(stopped)) => return Err(ForgeError::Stopped(stopped)),
        Err(ProcessError::Start(error)) => {
            let error = scrub(&error.to_string(), token);
            return refused(format!("cannot start {what}: {error}"));
        }
        Err(error @ ProcessError::Lost(_)) => {
            let error = scrub(&error.to_string(), token);
            return Err(failed(mode, format!("{what}: {error}")));
        }
    };
    match exit.end {
        Ended::Exited(code) => Ok(Answer {
            code,
            stdout: exit.stdout,
            stderr: exit.stderr,
        }),
        Ended::TimedOut => Err(failed(
            mode,
            format!("{what} timed out after {}s", limit.as_secs()),
        )),
    }
}

/// All variables that `gh` gets. `token` is `None` only when `gh` looks for the login of the user.
fn gh_env(toolchain: Option<&Path>, token: Option<&str>) -> Result<Env, ForgeError> {
    let home =
        user::home().or_else(|error| refused(format!("cannot find the home folder: {error}")))?;
    let own_tools = home.join(".local").join("bin");
    let mut first: Vec<&Path> = Vec::new();
    if let Some(folder) = toolchain {
        first.push(folder);
    }
    first.push(&own_tools);
    let path = search_path(&first, SystemTools::WithPackages)
        .or_else(|error| refused(format!("toolchain_path {error}")))?;
    let mut keys: Vec<&str> = OWN_LOGIN.to_vec();
    if token.is_none() {
        keys.extend(AUTH_CONFIG);
    }
    let mut env: Env = keys
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), env::var_os(name)?)))
        .collect();
    env.insert("PATH".to_owned(), path);
    for name in ["GH_PROMPT_DISABLED", "GH_NO_UPDATE_NOTIFIER", "NO_COLOR"] {
        env.insert(name.to_owned(), "1".into());
    }
    if let Some(token) = token {
        env.insert("GH_TOKEN".to_owned(), token.into());
    }
    Ok(env)
}

fn scrub(text: &str, token: Option<&str>) -> String {
    let text = match token {
        Some(token) => text.replace(token, MASK),
        None => text.to_owned(),
    };
    redact_secrets(&text)
}

fn quoted(text: &str, token: &str) -> String {
    repr(&scrub(text, Some(token)))
}

fn last_chars(text: &str, count: usize) -> &str {
    let total = text.chars().count();
    if total <= count {
        return text;
    }
    let at = text
        .char_indices()
        .nth(total - count)
        .map_or(text.len(), |(at, _)| at);
    &text[at..]
}

/// The end of what `gh` said, without secrets. They go first, because half of one that a cut
/// leaves looks like none.
fn tail(output: &[u8], token: Option<&str>) -> String {
    let decoded = String::from_utf8_lossy(output);
    let hidden = scrub(&decoded, token);
    let hidden = strip(&hidden);
    last_chars(hidden, TAIL).to_owned()
}

fn parse_gh_json(stdout: &[u8], what: &str, token: &str) -> Result<Value, ForgeError> {
    let text = String::from_utf8_lossy(stdout);
    match json::parse(text.as_bytes()) {
        Ok(value) => Ok(value),
        Err(_) => {
            let hidden = scrub(&text, Some(token));
            let shown = strip(&hidden);
            let shown = last_chars(shown, TAIL);
            refused(format!("{what} returned malformed JSON: {shown}"))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckBucket {
    Pass,
    Skipping,
    Cancel,
    Fail,
    Pending,
}

impl CheckBucket {
    const ALL: [Self; 5] = [
        Self::Pass,
        Self::Skipping,
        Self::Cancel,
        Self::Fail,
        Self::Pending,
    ];

    /// The buckets that refuse a merge, in the order in which the message names them.
    const REFUSING: [Self; 3] = [Self::Cancel, Self::Fail, Self::Pending];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Skipping => "skipping",
            Self::Cancel => "cancel",
            Self::Fail => "fail",
            Self::Pending => "pending",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|bucket| bucket.as_str() == text)
    }

    fn refusal_rank(self) -> Option<usize> {
        Self::REFUSING.iter().position(|bucket| *bucket == self)
    }
}

struct PrCheck {
    name: String,
    bucket: CheckBucket,
}

fn parse_pr_checks(raw: &Value, token: &str) -> Result<Vec<PrCheck>, ForgeError> {
    let Value::Array(items) = raw else {
        return refused("gh pr checks returned non-array JSON".to_owned());
    };
    if items.is_empty() {
        return refused("gh pr checks returned an empty list of checks".to_owned());
    }
    let mut checks = Vec::with_capacity(items.len());
    for entry in items {
        let Value::Object(entry) = entry else {
            return refused("gh pr checks returned a non-object check".to_owned());
        };
        let Some(Value::String(name)) = entry.get("name") else {
            return refused("gh pr checks returned a check without a text name".to_owned());
        };
        let Some(Value::String(bucket_text)) = entry.get("bucket") else {
            let name: String = quoted(name, token).chars().take(TAIL).collect();
            return refused(format!(
                "gh pr checks returned no text bucket for check {name}"
            ));
        };
        let Some(bucket) = CheckBucket::parse(bucket_text) else {
            let bucket_shown: String = quoted(bucket_text, token).chars().take(TAIL).collect();
            let name_shown: String = quoted(name, token).chars().take(TAIL).collect();
            return refused(format!(
                "gh pr checks returned unknown bucket {bucket_shown} for check {name_shown}"
            ));
        };
        checks.push(PrCheck {
            name: name.clone(),
            bucket,
        });
    }
    Ok(checks)
}

fn parse_pr_url(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("https://github.com/")?;
    let (repo, number) = rest.split_once("/pull/")?;
    let mut parts = repo.split('/');
    let first = parts.next()?;
    let second = parts.next()?;
    let is_repo = parts.next().is_none()
        && !first.is_empty()
        && !second.is_empty()
        && !first.chars().any(pystr::is_space)
        && !second.chars().any(pystr::is_space);
    let is_number = !number.is_empty()
        && !number.starts_with('0')
        && number.bytes().all(|byte| byte.is_ascii_digit());
    (is_repo && is_number).then_some((repo, number))
}

fn pr_url(stdout: &str, owner_repo: &str, token: &str) -> Result<(u64, String), ForgeError> {
    for line in pystr::lines(stdout).into_iter().rev() {
        let trimmed = strip(line);
        if let Some((repo, number)) = parse_pr_url(trimmed)
            && repo.to_lowercase() == owner_repo.to_lowercase()
            && let Ok(number) = number.parse::<u64>()
        {
            return Ok((number, trimmed.to_owned()));
        }
    }
    let printed = scrub(stdout, Some(token));
    let printed = last_chars(&printed, TAIL);
    Err(ForgeError::Unknown(format!(
        "gh pr create printed no {owner_repo} pull request URL: {printed}"
    )))
}

fn scrubbed_repr(value: Option<&Value>, token: &str) -> String {
    let null = Value::Null;
    let value = value.unwrap_or(&null);
    scrub(&json::repr(value), Some(token))
}

fn other_url(what: &str, url: &str, owner_repo: &str, number: u64, token: &str) -> String {
    let url = quoted(url, token);
    format!("{what} returned PR URL {url} not matching {owner_repo}#{number}")
}

/// Reads a pull request of any repository. `owner_repo` is only for the message about a bad URL.
fn parse_pr_info(
    raw: &Value,
    owner_repo: &str,
    what: &str,
    token: &str,
) -> Result<PrInfo, ForgeError> {
    let Value::Object(raw) = raw else {
        return refused(format!("{what} returned non-object PR payload"));
    };
    let number = match raw.get("number") {
        Some(Value::Number(number)) => number.as_u64().filter(|number| *number >= 1),
        _ => None,
    };
    let Some(number) = number else {
        return refused(format!(
            "{what} returned invalid PR number {}",
            scrubbed_repr(raw.get("number"), token)
        ));
    };
    let Some(Value::String(url)) = raw.get("url") else {
        return refused(format!("{what} returned invalid PR URL"));
    };
    let repo = parse_pr_url(url).and_then(|(repo, found)| {
        let (owner, name) = repo.split_once('/')?;
        GithubRepo::new(owner, name).filter(|_| found == number.to_string())
    });
    let Some(repo) = repo else {
        return refused(other_url(what, url, owner_repo, number, token));
    };
    let state = match raw.get("state") {
        Some(Value::String(state)) => match state.as_str() {
            "OPEN" => Some(PrState::Open),
            "MERGED" => Some(PrState::Merged),
            "CLOSED" => Some(PrState::Closed),
            _ => None,
        },
        _ => None,
    };
    let Some(state) = state else {
        return refused(format!(
            "{what} returned invalid PR state {}",
            scrubbed_repr(raw.get("state"), token)
        ));
    };
    let head_ref_oid = match raw.get("headRefOid") {
        Some(Value::String(oid)) => oid.parse::<CommitId>().ok(),
        _ => None,
    };
    let Some(head_ref_oid) = head_ref_oid else {
        return refused(format!(
            "{what} returned invalid headRefOid {}",
            scrubbed_repr(raw.get("headRefOid"), token)
        ));
    };
    let base_ref_name = match raw.get("baseRefName") {
        Some(Value::String(name)) if !name.is_empty() => name.clone(),
        other => {
            return refused(format!(
                "{what} returned invalid baseRefName {}",
                scrubbed_repr(other, token)
            ));
        }
    };
    let is_from_fork = match raw.get("isCrossRepository") {
        Some(Value::Bool(is_from_fork)) => *is_from_fork,
        other => {
            return refused(format!(
                "{what} returned invalid isCrossRepository {}",
                scrubbed_repr(other, token)
            ));
        }
    };
    Ok(PrInfo {
        number,
        url: url.clone(),
        repo,
        state,
        head_ref_oid,
        base_ref_name,
        is_from_fork,
    })
}

fn parse_github_issue(
    raw: &Value,
    expected_number: u64,
    what: &str,
    token: &str,
) -> Result<GitHubIssue, ForgeError> {
    let Value::Object(raw) = raw else {
        return refused(format!("{what} returned non-object issue payload"));
    };
    let number = match raw.get("number") {
        Some(Value::Number(number)) => number.as_u64().filter(|number| *number >= 1),
        _ => None,
    };
    let Some(number) = number else {
        return refused(format!(
            "{what} returned invalid issue number {}",
            scrubbed_repr(raw.get("number"), token)
        ));
    };
    if number != expected_number {
        return refused(format!(
            "{what} returned issue #{number}, expected #{expected_number}"
        ));
    }
    let Some(Value::String(title)) = raw.get("title") else {
        return refused(format!("{what} returned invalid issue title"));
    };
    let body = match raw.get("body") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(body)) => body.clone(),
        Some(_) => return refused(format!("{what} returned invalid issue body")),
    };
    let user = match raw.get("user") {
        None | Some(Value::Null) => {
            return refused(format!("{what} returned missing issue author"));
        }
        Some(Value::Object(user)) => user,
        Some(_) => return refused(format!("{what} returned invalid issue author")),
    };
    let Some(Value::String(login)) = user.get("login") else {
        return refused(format!("{what} returned invalid issue author"));
    };
    let state = match raw.get("state") {
        Some(Value::String(state)) if !state.is_empty() => state.clone(),
        _ => {
            return refused(format!(
                "{what} returned invalid issue state {}",
                scrubbed_repr(raw.get("state"), token)
            ));
        }
    };
    let html_url = match raw.get("html_url") {
        Some(Value::String(url)) if !url.is_empty() => url.clone(),
        _ => return refused(format!("{what} returned invalid issue html_url")),
    };
    let updated_at = match raw.get("updated_at") {
        Some(Value::String(at)) if !at.is_empty() && !at.contains('\0') => at.clone(),
        _ => return refused(format!("{what} returned invalid issue updated_at")),
    };
    Ok(GitHubIssue {
        number,
        title: title.clone(),
        body,
        author_login: login.clone(),
        state,
        html_url,
        updated_at,
        is_pull_request: raw.contains_key("pull_request"),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;

    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::os::stop;
    use crate::os::testing::{Signal, another_hstack, send, soon, write_program};
    use crate::types::{
        AttemptRole, BudgetsConfig, DriverName, DriversConfig, EffortLevel, EnvTemplates,
        HstackHome, SetupConfig, Slug, Timestamp, TrustedAuthors, Vendor, VerificationConfig,
        WorkerConfig,
    };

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
        let limit = Duration::from_secs(1);
        let asked = ["auth", "token", "--user", "octo"];
        let read = run_gh(
            limit,
            &asked,
            Some(toolchain.path()),
            None,
            None,
            Mode::Read,
        )
        .unwrap_err();
        assert!(matches!(read, ForgeError::Refused(_)), "{read}");
        assert_eq!(read.to_string(), "gh auth token timed out after 1s");
        let write = run_gh(
            limit,
            &["pr", "merge", "42"],
            Some(toolchain.path()),
            Some(TOKEN),
            None,
            Mode::Write,
        )
        .unwrap_err();
        assert!(matches!(write, ForgeError::Unknown(_)), "{write}");
        assert_eq!(write.to_string(), "gh pr merge timed out after 1s");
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
        let shown = tail(said.as_bytes(), None);
        assert!(!shown.contains("a1"), "{shown}");
        assert_eq!(tail("é".repeat(600).as_bytes(), None).chars().count(), TAIL);
    }

    const BRANCH: &str = "hstack/run-1";
    const TOKEN: &str = "opaque_secret_token_9876543210";
    const BODY: &str = "## Why\n\nThe greeting is too short.\n";

    struct Site {
        _folder: TempDir,
        root: PathBuf,
        home: HstackHome,
        config: RepoConfig,
        run: RunRecord,
        mirror: Mirror,
        base: CommitId,
        head: CommitId,
        origin: PathBuf,
        toolchain: PathBuf,
        hider: PathHider,
        marker: PathBuf,
    }

    fn git_program() -> PathBuf {
        let path = search_path(&[], SystemTools::Base).unwrap();
        let env = Env::from([("PATH".to_owned(), path)]);
        find_program("git", &env).expect("the system has git")
    }

    fn git_at(folder: &Path, args: &[&str]) -> String {
        let path = search_path(&[], SystemTools::Base).unwrap();
        let done = std::process::Command::new(git_program())
            .args(args)
            .current_dir(folder)
            .env_clear()
            .env("PATH", path)
            .env("HOME", folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .envs([
                ("GIT_AUTHOR_NAME", "Owner"),
                ("GIT_AUTHOR_EMAIL", "owner@example.invalid"),
                ("GIT_COMMITTER_NAME", "Owner"),
                ("GIT_COMMITTER_EMAIL", "owner@example.invalid"),
                ("GIT_AUTHOR_DATE", "1766900000 +0000"),
                ("GIT_COMMITTER_DATE", "1766900000 +0000"),
            ])
            .output()
            .expect("git starts");
        let complaint = String::from_utf8_lossy(&done.stderr);
        assert!(done.status.success(), "git {args:?}: {complaint}");
        String::from_utf8_lossy(&done.stdout).trim().to_owned()
    }

    fn write_file(folder: &Path, name: &str, text: &str) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn commit(folder: &Path, message: &str) -> CommitId {
        git_at(folder, &["add", "-A"]);
        git_at(folder, &["commit", "-q", "--no-verify", "-m", message]);
        git_at(folder, &["rev-parse", "HEAD"]).parse().unwrap()
    }

    fn repo_config(root: &Path, owner: &Path, toolchain: &Path) -> RepoConfig {
        let worker = |role, driver, model| {
            WorkerConfig::new(role, driver, model, EffortLevel::High).unwrap()
        };
        RepoConfig {
            repo_id: "widgets".parse().unwrap(),
            repo_path: owner.to_owned(),
            default_base_branch: "main".to_owned(),
            forge_account: "octo".to_owned(),
            toolchain_path: toolchain.to_owned(),
            tool_dirs: Vec::new(),
            drivers: DriversConfig::new(
                worker(AttemptRole::Builder, DriverName::Claude, "claude-opus-5-5"),
                worker(AttemptRole::Verifier, DriverName::Agy, "gemini-4-neon"),
                false,
                Vec::new(),
            )
            .unwrap(),
            budgets: BudgetsConfig::new(2, 30, 5.0, 600).unwrap(),
            setup: SetupConfig {
                deps_cache_dir: root.join("deps"),
                lockfiles: Vec::new(),
                install_commands: Vec::new(),
                cache_dirs: Vec::new(),
                env: EnvTemplates::default(),
            },
            verification: VerificationConfig {
                tier1_commands: Vec::new(),
                protected_paths: Vec::new(),
                test_paths: Vec::new(),
                protected_existing_paths: Vec::new(),
                protected_package_json_keys: Vec::new(),
                sandbox_allow: Vec::new(),
                format_commands: Vec::new(),
            },
            trusted_authors: TrustedAuthors::Listed(vec!["octo".parse().unwrap()]),
            skills: None,
        }
    }

    impl Site {
        fn new() -> Self {
            let folder = tempdir().unwrap();
            let root = crate::os::fs::resolve(folder.path());
            let toolchain = root.join("toolchain");
            fs::create_dir_all(&toolchain).unwrap();
            let home = HstackHome::new(root.join("home"));
            let repo_id: Slug = "widgets".parse().unwrap();
            let mirror_path = home.mirror(&repo_id);
            fs::create_dir_all(mirror_path.parent().unwrap()).unwrap();
            git_at(
                &root,
                &[
                    "init",
                    "-q",
                    "--bare",
                    "-b",
                    "main",
                    mirror_path.to_str().unwrap(),
                ],
            );
            let owner = root.join("owner");
            fs::create_dir_all(&owner).unwrap();
            git_at(&owner, &["init", "-q", "-b", "main"]);
            write_file(&owner, "src/app.txt", "hello\n");
            let base = commit(&owner, "base");
            write_file(&owner, "src/app.txt", "hello world\n");
            let head = commit(&owner, "greet the world");
            git_at(
                &mirror_path,
                &[
                    "config",
                    "remote.origin.url",
                    "https://github.com/acme/widgets.git",
                ],
            );
            git_at(
                &owner,
                &[
                    "push",
                    "-q",
                    mirror_path.to_str().unwrap(),
                    &format!("{}:refs/heads/main", base.as_str()),
                ],
            );
            git_at(
                &owner,
                &[
                    "push",
                    "-q",
                    mirror_path.to_str().unwrap(),
                    &format!("{}:refs/heads/{BRANCH}", head.as_str()),
                ],
            );
            let origin = root.join("origin.git");
            git_at(
                &root,
                &[
                    "init",
                    "-q",
                    "--bare",
                    "-b",
                    "main",
                    origin.to_str().unwrap(),
                ],
            );
            let config = repo_config(&root, &owner, &toolchain);
            let mirror = Mirror::at(&home, &config);
            let stamp: Timestamp = "2026-12-18T10:00:00.000000+00:00".parse().unwrap();
            let run = RunRecord {
                run_id: "run00001".parse().unwrap(),
                work_item_id: "wi-1".parse().unwrap(),
                repo_id: "widgets".parse().unwrap(),
                spec_path: "/specs/wi-1.md".to_owned(),
                spec_sha256: "0".repeat(64),
                base_branch: "main".to_owned(),
                base_sha: base.clone(),
                branch_name: BRANCH.to_owned(),
                clone_path: "/clone".to_owned(),
                head_sha: Some(head.clone()),
                builder_vendor: Vendor::Anthropic,
                verifier_vendor: Vendor::Google,
                state: RunState::Verified,
                block_reason: None,
                pending_action: None,
                fix_rounds_used: 0,
                override_sha: None,
                pr_number: None,
                pr_url: None,
                created_at: stamp.clone(),
                updated_at: stamp,
                allow_same_vendor_verifier: false,
                progress: None,
            };
            let hider = PathHider::for_folders(
                Path::new("/home/owner"),
                home.root(),
                Some(Path::new("/tmp/hstack-forge-test")),
            );
            let marker = root.join("gh-called");
            Self {
                _folder: folder,
                root,
                home,
                config,
                run,
                mirror,
                base,
                head,
                origin,
                toolchain,
                hider,
                marker,
            }
        }

        fn write_gh(&self, script: &str) {
            write_program(
                &self.toolchain.join("gh"),
                &format!("#!/bin/sh\n{script}\n"),
            );
        }

        fn marker_gh(&self) {
            self.write_gh(&format!(
                "echo called > '{}'\necho https://github.com/acme/widgets/pull/42",
                self.marker.display()
            ));
        }

        fn forge<'a>(&'a self, scratch: &'a Scratch, token: &str) -> Forge<'a> {
            Forge {
                repo: GithubRepo::new("acme", "widgets").unwrap(),
                remote: ForgeRemote {
                    url: self.origin.to_string_lossy().into_owned(),
                    token: ForgeToken::new(token.to_owned()).unwrap(),
                },
                config: &self.config,
                scratch,
            }
        }

        fn draft(&self, title: &str, body: &str) -> PrDraft {
            PrDraft::new(title.to_owned(), body.to_owned()).unwrap()
        }
    }

    fn merge_ready_run(site: &Site) -> RunRecord {
        let mut run = site.run.clone();
        run.state = RunState::PrOpened;
        run.pr_number = Some(42);
        run.pr_url = Some("https://github.com/acme/widgets/pull/42".to_owned());
        run
    }

    #[test]
    fn merge_refuses_a_run_that_is_not_pr_opened() {
        let site = Site::new();
        let mut run = merge_ready_run(&site);
        run.state = RunState::Verified;
        let error = verify_merge_preconditions(&run, &site.config, &site.head).unwrap_err();
        assert!(matches!(error, ForgeError::Refused(_)), "{error}");
        assert!(error.to_string().contains("not PR_OPENED"), "{error}");
    }

    #[test]
    fn merge_refuses_a_commit_that_is_not_the_head() {
        let site = Site::new();
        let run = merge_ready_run(&site);
        let error = verify_merge_preconditions(&run, &site.config, &site.base).unwrap_err();
        assert!(matches!(error, ForgeError::Refused(_)), "{error}");
        assert!(error.to_string().contains("does not match"), "{error}");
    }

    #[test]
    fn merge_refuses_a_run_of_another_repo() {
        let site = Site::new();
        let run = merge_ready_run(&site);
        let mut config = site.config.clone();
        config.repo_id = "other".parse().unwrap();
        let error = verify_merge_preconditions(&run, &config, &site.head).unwrap_err();
        assert!(matches!(error, ForgeError::Refused(_)), "{error}");
        assert!(
            error
                .to_string()
                .contains("belongs to repo widgets, not other"),
            "{error}"
        );
    }

    #[test]
    fn publish_refuses_a_branch_that_is_its_base_branch() {
        let site = Site::new();
        site.marker_gh();
        let mut run = site.run.clone();
        run.branch_name = run.base_branch.clone();
        let scratch = Scratch::unrecorded();
        let forge = site.forge(&scratch, TOKEN);
        let error = forge
            .push_verified_branch(&run, &site.mirror, &site.head)
            .unwrap_err();
        assert!(matches!(error, ForgeError::Refused(_)), "{error}");
        assert!(error.to_string().contains("is its base branch"), "{error}");
        let error = forge
            .open_verified_pr(&run, &site.head, &site.draft("Greet", BODY), &site.hider)
            .unwrap_err();
        assert!(matches!(error, ForgeError::Refused(_)), "{error}");
        assert!(error.to_string().contains("is its base branch"), "{error}");
        assert!(!site.marker.exists());
        let pushed = git_at(
            &site.origin,
            &["for-each-ref", "--format=%(objectname)", "refs/heads/main"],
        );
        assert_eq!(pushed, "");
    }

    #[test]
    fn publish_refuses_before_touching_the_forge() {
        let site = Site::new();
        site.marker_gh();
        let draft = site.draft("Greet the whole world", BODY);
        let check = |run: &RunRecord, config: &RepoConfig, expected: &str| {
            let error = verify_publish_preconditions(
                run,
                config,
                &site.mirror,
                &site.head,
                &draft,
                &site.hider,
            )
            .unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
            assert!(matches!(error, ForgeError::Refused(_)), "{error}");
        };
        let mut run = site.run.clone();
        run.state = RunState::PrOpened;
        check(&run, &site.config, "not VERIFIED");
        let mut run = site.run.clone();
        run.head_sha = None;
        check(&run, &site.config, "does not match");
        let mut run = site.run.clone();
        run.state = RunState::FailedWorker;
        check(&run, &site.config, "not VERIFIED");
        let mut config = site.config.clone();
        config.repo_id = "other".parse().unwrap();
        check(&site.run, &config, "belongs to repo widgets, not other");
        for (title, body, expected) in [
            (" ", "body", "needs a non-empty title and body"),
            ("title", "\n", "needs a non-empty title and body"),
            (
                "one\ntwo",
                "body",
                "title must be one line with no NUL byte",
            ),
            ("title\0", "body", "title must be one line with no NUL byte"),
            ("title", "bo\0dy", "body must not contain a NUL byte"),
        ] {
            let error = PrDraft::new(title.to_owned(), body.to_owned()).unwrap_err();
            assert_eq!(error.to_string(), expected);
        }
        assert!(!site.marker.exists());
    }

    #[test]
    fn publish_checks_the_base_branch_like_the_head_branch() {
        let site = Site::new();
        site.marker_gh();
        for base in ["-main", "main..x", "main.lock", "ma in", "main~1"] {
            let mut run = site.run.clone();
            run.base_branch = base.to_owned();
            let error = verify_publish_preconditions(
                &run,
                &site.config,
                &site.mirror,
                &site.head,
                &site.draft("Title", "Body"),
                &site.hider,
            )
            .unwrap_err();
            assert!(error.to_string().contains("invalid branch name"), "{error}");
            let scratch = Scratch::unrecorded();
            let forge = site.forge(&scratch, TOKEN);
            let error = forge
                .open_verified_pr(&run, &site.head, &site.draft("Title", "Body"), &site.hider)
                .unwrap_err();
            assert!(matches!(error, ForgeError::Refused(_)), "{error}");
            assert!(error.to_string().contains("invalid branch name"), "{error}");
        }
        let mut run = site.run.clone();
        run.branch_name = "main..evil".to_owned();
        let error = verify_publish_preconditions(
            &run,
            &site.config,
            &site.mirror,
            &site.head,
            &site.draft("Title", "Body"),
            &site.hider,
        )
        .unwrap_err();
        assert!(error.to_string().contains("invalid branch name"), "{error}");
        let scratch = Scratch::unrecorded();
        let error = site
            .forge(&scratch, TOKEN)
            .push_verified_branch(&run, &site.mirror, &site.head)
            .unwrap_err();
        assert!(matches!(error, ForgeError::Refused(_)), "{error}");
        assert!(error.to_string().contains("invalid branch name"), "{error}");
        assert!(!site.marker.exists());
    }

    #[test]
    fn publish_refuses_a_drifted_mirror_branch() {
        let site = Site::new();
        site.marker_gh();
        let mirror_path = site.home.mirror(&"widgets".parse().unwrap());
        let reference = format!("refs/heads/{BRANCH}");
        git_at(
            &mirror_path,
            &["update-ref", &reference, site.base.as_str()],
        );
        let draft = site.draft("Greet", BODY);
        let error = verify_publish_preconditions(
            &site.run,
            &site.config,
            &site.mirror,
            &site.head,
            &draft,
            &site.hider,
        )
        .unwrap_err();
        assert!(error.to_string().contains("drifted"), "{error}");
        git_at(&mirror_path, &["update-ref", "-d", &reference]);
        let error = verify_publish_preconditions(
            &site.run,
            &site.config,
            &site.mirror,
            &site.head,
            &draft,
            &site.hider,
        )
        .unwrap_err();
        assert!(error.to_string().contains("has no branch"), "{error}");
        assert!(!site.marker.exists());
    }

    #[test]
    fn publish_refuses_a_non_github_origin() {
        let site = Site::new();
        site.marker_gh();
        let mirror_path = site.home.mirror(&"widgets".parse().unwrap());
        git_at(
            &mirror_path,
            &[
                "config",
                "remote.origin.url",
                "https://gitlab.com/acme/widgets.git",
            ],
        );
        let error = verify_publish_preconditions(
            &site.run,
            &site.config,
            &site.mirror,
            &site.head,
            &site.draft("Greet", BODY),
            &site.hider,
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("is not https://github.com"),
            "{error}"
        );
        assert!(!site.marker.exists());
    }

    #[test]
    fn publish_refuses_private_paths_in_the_draft_and_commits() {
        let site = Site::new();
        site.marker_gh();
        let scratch = Scratch::unrecorded();
        for (title, body, expected) in [
            (
                "Move /home/owner/secret.md",
                BODY,
                "PR draft title holds a private path",
            ),
            (
                "Greet",
                "## Why\n\nSee /home/owner/secret.md.\n",
                "PR draft body line 3 holds a private path",
            ),
        ] {
            let draft = site.draft(title, body);
            let error = verify_publish_preconditions(
                &site.run,
                &site.config,
                &site.mirror,
                &site.head,
                &draft,
                &site.hider,
            )
            .unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
            let error = site
                .forge(&scratch, TOKEN)
                .open_verified_pr(&site.run, &site.head, &draft, &site.hider)
                .unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
            assert!(matches!(error, ForgeError::Refused(_)), "{error}");
        }
        assert!(!site.marker.exists());
        write_file(&site.config.repo_path, "src/app.txt", "private\n");
        let dirty = commit(&site.config.repo_path, "see /home/owner/secret.md");
        let mirror_path = site.home.mirror(&"widgets".parse().unwrap());
        git_at(
            &site.config.repo_path,
            &[
                "push",
                "-q",
                mirror_path.to_str().unwrap(),
                &format!("{}:refs/heads/{BRANCH}", dirty.as_str()),
            ],
        );
        let mut run = site.run.clone();
        run.head_sha = Some(dirty.clone());
        let error = verify_publish_preconditions(
            &run,
            &site.config,
            &site.mirror,
            &dirty,
            &site.draft("Greet", BODY),
            &site.hider,
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("commit message holds a private path"),
            "{error}"
        );
        assert!(!site.marker.exists());
    }

    #[test]
    fn a_failed_push_is_unknown() {
        let site = Site::new();
        let hook = site.origin.join("hooks/pre-receive");
        write_program(&hook, "#!/bin/sh\necho rejected >&2\nexit 1\n");
        let scratch = Scratch::unrecorded();
        let error = site
            .forge(&scratch, TOKEN)
            .push_verified_branch(&site.run, &site.mirror, &site.head)
            .unwrap_err();
        assert!(matches!(error, ForgeError::Unknown(_)), "{error}");
        let message = error.to_string();
        assert!(message.contains("push of hstack/run-1 failed"), "{message}");
        assert!(!message.contains(TOKEN), "{message}");
    }

    #[test]
    #[ignore = "another test starts it as a process of its own"]
    fn pushes_until_stopped() {
        let Ok(marker) = env::var("HSTACK_TEST_MARKER") else {
            return;
        };
        let site = Site::new();
        let hook = site.origin.join("hooks/pre-receive");
        write_program(
            &hook,
            &format!("#!/bin/sh\necho started > '{marker}'\nsleep 60\n"),
        );
        stop::listen().unwrap();
        let scratch = Scratch::unrecorded();
        let error = site
            .forge(&scratch, TOKEN)
            .push_verified_branch(&site.run, &site.mirror, &site.head)
            .unwrap_err();
        assert!(matches!(error, ForgeError::Stopped(_)), "{error}");
    }

    #[test]
    fn a_push_stopped_by_a_signal_is_stopped() {
        let folder = tempdir().unwrap();
        let marker = folder.path().join("push-started");
        let mut hstack = another_hstack(module_path!(), "pushes_until_stopped")
            .env("HSTACK_TEST_MARKER", &marker)
            .spawn()
            .unwrap();
        if !soon(|| marker.exists()) {
            let _ = hstack.kill();
            let _ = hstack.wait();
            panic!("the push did not start");
        }
        send(Signal::TERM, &hstack);
        assert!(
            hstack.wait().unwrap().success(),
            "the stopped push did not end as ForgeError::Stopped"
        );
    }

    #[test]
    #[ignore = "another test starts it as a process of its own"]
    fn merges_until_stopped() {
        let Ok(marker) = env::var("HSTACK_TEST_MARKER") else {
            return;
        };
        let site = Site::new();
        site.write_gh(&format!("echo started > '{marker}'\nsleep 60\nexit 0"));
        stop::listen().unwrap();
        let scratch = Scratch::unrecorded();
        let pr = PullRequest {
            number: 42,
            url: "https://github.com/acme/widgets/pull/42".to_owned(),
            head_sha: site.head.clone(),
            branch_name: BRANCH.to_owned(),
        };
        let error = site
            .forge(&scratch, TOKEN)
            .execute_pr_merge(&pr)
            .unwrap_err();
        assert!(matches!(error, ForgeError::Stopped(_)), "{error}");
    }

    #[test]
    fn a_merge_stopped_by_a_signal_is_stopped() {
        let folder = tempdir().unwrap();
        let marker = folder.path().join("merge-started");
        let mut hstack = another_hstack(module_path!(), "merges_until_stopped")
            .env("HSTACK_TEST_MARKER", &marker)
            .spawn()
            .unwrap();
        if !soon(|| marker.exists()) {
            let _ = hstack.kill();
            let _ = hstack.wait();
            panic!("gh pr merge did not start");
        }
        send(Signal::TERM, &hstack);
        assert!(
            hstack.wait().unwrap().success(),
            "the stopped gh merge did not end as ForgeError::Stopped"
        );
    }

    #[test]
    fn publish_pr_failure_never_leaks_the_token() {
        let site = Site::new();
        site.write_gh("echo \"HTTP 422 for token $GH_TOKEN\" >&2\nexit 1");
        let scratch = Scratch::unrecorded();
        let error = site
            .forge(&scratch, TOKEN)
            .open_verified_pr(
                &site.run,
                &site.head,
                &site.draft("Greet the whole world", BODY),
                &site.hider,
            )
            .unwrap_err();
        assert!(matches!(error, ForgeError::Unknown(_)), "{error}");
        let message = error.to_string();
        assert!(message.contains("gh pr create failed"), "{message}");
        assert!(!message.contains(TOKEN), "{message}");
        assert!(message.contains("[REDACTED]"), "{message}");
    }

    #[test]
    fn an_unstartable_gh_is_a_scrubbed_safe_output_error() {
        let site = Site::new();
        let token = "opaque-broken-gh-token-9876543210";
        let folder = site.root.join(token);
        fs::create_dir_all(&folder).unwrap();
        write_program(&folder.join("gh"), "#!/no/such/interpreter\n");
        let mut config = site.config.clone();
        config.toolchain_path = folder;
        let scratch = Scratch::unrecorded();
        let forge = Forge {
            repo: GithubRepo::new("acme", "widgets").unwrap(),
            remote: ForgeRemote {
                url: "https://github.com/acme/widgets.git".to_owned(),
                token: ForgeToken::new(token.to_owned()).unwrap(),
            },
            config: &config,
            scratch: &scratch,
        };
        let error = forge
            .open_verified_pr(
                &site.run,
                &site.head,
                &site.draft("Greet the whole world", BODY),
                &site.hider,
            )
            .unwrap_err();
        assert!(matches!(error, ForgeError::Refused(_)), "{error}");
        let message = error.to_string();
        assert!(message.contains("cannot start gh pr create"), "{message}");
        assert!(!message.contains(token), "{message}");
        assert!(message.contains("[REDACTED]"), "{message}");
    }

    #[test]
    fn a_toolchain_path_with_a_colon_is_refused_before_gh_runs() {
        let site = Site::new();
        site.marker_gh();
        let toolchain = Path::new("/a:/b");
        let error = read_token("octo", toolchain).unwrap_err();
        assert_eq!(
            error.to_string(),
            "toolchain_path /a:/b must not contain ':'"
        );
        let mut config = site.config.clone();
        config.toolchain_path = toolchain.to_owned();
        let error = verify_publish_preconditions(
            &site.run,
            &config,
            &site.mirror,
            &site.head,
            &site.draft("Greet", BODY),
            &site.hider,
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("must not contain ':'"),
            "{error}"
        );
        let scratch = Scratch::unrecorded();
        let forge = Forge {
            repo: GithubRepo::new("acme", "widgets").unwrap(),
            remote: ForgeRemote {
                url: site.origin.to_string_lossy().into_owned(),
                token: ForgeToken::new(TOKEN.to_owned()).unwrap(),
            },
            config: &config,
            scratch: &scratch,
        };
        let error = forge
            .open_verified_pr(
                &site.run,
                &site.head,
                &site.draft("Greet", BODY),
                &site.hider,
            )
            .unwrap_err();
        assert!(
            error.to_string().contains("must not contain ':'"),
            "{error}"
        );
        assert!(!site.marker.exists());
        // A push checks the branch through Git, whose PATH refuses the colon too.
        let error = forge
            .push_verified_branch(&site.run, &site.mirror, &site.head)
            .unwrap_err();
        assert!(
            error.to_string().contains("must not contain ':'"),
            "{error}"
        );
    }

    #[test]
    fn split_publish_primitives_push_and_open_pr() {
        let site = Site::new();
        let body_copy = site.root.join("body-copy");
        let cwd_copy = site.root.join("gh-cwd");
        site.write_gh(&format!(
            "pwd -P > '{}'\nfor arg in \"$@\"; do\n  case \"$arg\" in\n    --body-file=*) cp \"${{arg#--body-file=}}\" '{}' ;;\n  esac\ndone\necho https://github.com/acme/widgets/pull/42",
            cwd_copy.display(),
            body_copy.display()
        ));
        let draft = site.draft("Greet the whole world", BODY);
        let repo = verify_publish_preconditions(
            &site.run,
            &site.config,
            &site.mirror,
            &site.head,
            &draft,
            &site.hider,
        )
        .unwrap();
        assert_eq!(repo.to_string(), "acme/widgets");
        let scratch = Scratch::unrecorded();
        let forge = site.forge(&scratch, TOKEN);
        forge
            .push_verified_branch(&site.run, &site.mirror, &site.head)
            .unwrap();
        assert_eq!(
            git_at(
                &site.origin,
                &["rev-parse", &format!("refs/heads/{BRANCH}")]
            ),
            site.head.as_str()
        );
        let opened = forge
            .open_verified_pr(&site.run, &site.head, &draft, &site.hider)
            .unwrap();
        assert_eq!(opened.number, 42);
        assert_eq!(opened.url, "https://github.com/acme/widgets/pull/42");
        assert_eq!(opened.head_sha, site.head);
        assert_eq!(opened.branch_name, BRANCH);
        assert_eq!(fs::read_to_string(&body_copy).unwrap(), BODY);
        assert_eq!(crate::os::testing::mode_of(&body_copy), 0o600);
        let cwd = fs::read_to_string(&cwd_copy).unwrap();
        let cwd = cwd.trim_end();
        assert!(cwd.contains("hstack-pr-"), "{cwd}");
        assert!(
            !Path::new(cwd).exists(),
            "the temporary folder of gh stayed: {cwd}"
        );
    }

    #[test]
    fn standalone_publish_primitives_enforce_state_and_repo_before_io() {
        let site = Site::new();
        site.marker_gh();
        let scratch = Scratch::unrecorded();
        for (run, config, expected) in [
            (
                {
                    let mut run = site.run.clone();
                    run.state = RunState::FailedWorker;
                    run
                },
                site.config.clone(),
                "not VERIFIED",
            ),
            (
                site.run.clone(),
                {
                    let mut config = site.config.clone();
                    config.repo_id = "other".parse().unwrap();
                    config
                },
                "belongs to repo",
            ),
        ] {
            let push_forge = Forge {
                repo: GithubRepo::new("acme", "widgets").unwrap(),
                remote: ForgeRemote {
                    url: site.origin.to_string_lossy().into_owned(),
                    token: ForgeToken::new(TOKEN.to_owned()).unwrap(),
                },
                config: &config,
                scratch: &scratch,
            };
            let error = push_forge
                .push_verified_branch(&run, &site.mirror, &site.head)
                .unwrap_err();
            assert!(matches!(error, ForgeError::Refused(_)), "{error}");
            assert!(error.to_string().contains(expected), "{error}");
            let error = push_forge
                .open_verified_pr(&run, &site.head, &site.draft("Greet", BODY), &site.hider)
                .unwrap_err();
            assert!(matches!(error, ForgeError::Refused(_)), "{error}");
            assert!(error.to_string().contains(expected), "{error}");
        }
        assert!(!site.marker.exists());
        let asked = git_at(
            &site.origin,
            &[
                "for-each-ref",
                "--format=%(objectname)",
                &format!("refs/heads/{BRANCH}"),
            ],
        );
        assert_eq!(asked, "");
    }

    #[test]
    fn ambiguous_write_outcomes_raise_safe_output_unknown_error() {
        let site = Site::new();
        let draft = site.draft("Greet", BODY);
        let scratch = Scratch::unrecorded();
        let forge = site.forge(&scratch, TOKEN);
        site.write_gh("echo \"HTTP 502 $GH_TOKEN\" >&2\nexit 1");
        let error = forge
            .open_verified_pr(&site.run, &site.head, &draft, &site.hider)
            .unwrap_err();
        assert!(matches!(error, ForgeError::Unknown(_)), "{error}");
        assert!(error.to_string().contains("gh pr create failed"), "{error}");
        assert!(!error.to_string().contains(TOKEN), "{error}");
        site.write_gh("echo 'not a pr url'");
        let error = forge
            .open_verified_pr(&site.run, &site.head, &draft, &site.hider)
            .unwrap_err();
        assert!(matches!(error, ForgeError::Unknown(_)), "{error}");
        assert!(
            error
                .to_string()
                .contains("no acme/widgets pull request URL"),
            "{error}"
        );
        let pr = PullRequest {
            number: 42,
            url: "https://github.com/acme/widgets/pull/42".to_owned(),
            head_sha: site.head.clone(),
            branch_name: BRANCH.to_owned(),
        };
        site.write_gh("echo bad >&2\nexit 1");
        let error = forge.execute_pr_merge(&pr).unwrap_err();
        assert!(matches!(error, ForgeError::Unknown(_)), "{error}");
        assert!(error.to_string().contains("gh pr merge failed"), "{error}");
        // A read that fails is refused, not unknown.
        site.write_gh("echo bad >&2\nexit 1");
        let error = forge.find_pr_for_branch(BRANCH).unwrap_err();
        assert!(matches!(error, ForgeError::Refused(_)), "{error}");
    }

    /// `gh` would take it as an option or a branch.
    #[test]
    fn a_recorded_url_that_is_no_pull_request_of_github_never_reaches_gh() {
        let site = Site::new();
        site.marker_gh();
        let scratch = Scratch::unrecorded();
        let forge = site.forge(&scratch, TOKEN);
        for url in [
            "--web",
            "main",
            "",
            "https://example.com/acme/widgets/pull/42",
            "https://github.com/acme/widgets/pull/43",
        ] {
            let error = forge.inspect_pr(42, url).unwrap_err();
            assert!(matches!(error, ForgeError::Refused(_)), "{error}");
            assert_eq!(
                error.to_string(),
                format!("the recorded URL '{url}' is not the address of PR #42 on GitHub")
            );
        }
        assert!(!site.marker.exists());
    }

    #[test]
    fn a_token_call_gets_the_token_and_no_config_of_hstack() {
        let toolchain = tempdir().unwrap();
        let out = toolchain.path().join("env");
        let asked = another_hstack(module_path!(), "writes_token_env")
            .env("HSTACK_TEST_FILE", toolchain.path())
            .env("HSTACK_TEST_OUT", &out)
            .envs([("GH_TOKEN", "other"), ("GITHUB_TOKEN", "other")])
            .envs([("GH_CONFIG_DIR", "/gh"), ("XDG_CONFIG_HOME", "/xdg")])
            .status()
            .unwrap();
        assert!(asked.success());
        let given = fs::read_to_string(out).unwrap();
        let given: BTreeMap<&str, &str> = given
            .lines()
            .filter_map(|line| line.split_once('='))
            .collect();
        for name in ["GH_PROMPT_DISABLED", "GH_NO_UPDATE_NOTIFIER", "NO_COLOR"] {
            assert_eq!(given.get(name), Some(&"1"), "{name}");
        }
        assert_eq!(given.get("GH_TOKEN"), Some(&"gho_abc"));
        for name in ["GH_CONFIG_DIR", "XDG_CONFIG_HOME", "GITHUB_TOKEN"] {
            assert_eq!(given.get(name), None, "{name}");
        }
        let path = given["PATH"];
        assert!(path.starts_with(toolchain.path().to_str().unwrap()));
        assert!(
            !path
                .split(':')
                .collect::<Vec<_>>()
                .windows(2)
                .any(|pair| pair[0] == pair[1])
        );
    }

    #[test]
    #[ignore = "another test starts it as a process of its own"]
    fn writes_token_env() {
        if let Some(toolchain) = env::var_os("HSTACK_TEST_FILE")
            && let Some(out) = env::var_os("HSTACK_TEST_OUT")
        {
            let env = gh_env(Some(Path::new(&toolchain)), Some("gho_abc")).unwrap();
            let text: String = env
                .iter()
                .map(|(name, value)| format!("{name}={}\n", value.to_string_lossy()))
                .collect();
            fs::write(out, text).unwrap();
        }
    }
}
