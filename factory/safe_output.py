import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

from factory.clone import (
    CloneError,
    branch_sha,
    commit_messages,
    push_branch,
    read_origin_url,
    require_branch,
)
from factory.drivers import parse_json, redact_secrets
from factory.private_paths import hide_private_paths
from factory.scratch import run_folder
from factory.store import pr_draft_problem
from factory.types import (
    GITHUB_LOGIN,
    GitHubIssue,
    MergeResult,
    PrInfo,
    PrState,
    PublishResult,
    RepoConfig,
    RunRecord,
    RunState,
)

SHA = re.compile(r"[0-9a-f]{40}|[0-9a-f]{64}")
_LOGIN = GITHUB_LOGIN.pattern
_GITHUB_REMOTE = re.compile(
    rf"(?:https://(?i:github\.com)/|git@(?i:github\.com):)(?P<owner>{_LOGIN})/"
    r"(?P<repo>[A-Za-z0-9._-]{1,100}?)(?:\.git)?/?"
)
_PR_URL = re.compile(r"https://github\.com/(?P<repo>[^/\s]+/[^/\s]+)/pull/(?P<number>[1-9][0-9]*)")
_PR_STATES: dict[str, PrState] = {"OPEN": "OPEN", "MERGED": "MERGED", "CLOSED": "CLOSED"}
_PASSING_BUCKETS = ("pass", "skipping")
_REFUSING_BUCKETS = ("cancel", "fail", "pending")  # in the order the error names them
_SYSTEM_PATH = ("/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin")
_GH_PASSTHROUGH = ("HOME", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL")
_GH_AUTH_CONFIG = ("XDG_CONFIG_HOME", "GH_CONFIG_DIR")
_TOKEN_FORBIDDEN = ("\n", "\r", "\x00")
_MASK = "[REDACTED]"
_GH_TIMEOUT_S = 120
_TAIL_CHARS = 500


class SafeOutputError(RuntimeError):
    pass


class SafeOutputUnknownError(SafeOutputError):
    pass


class PrDriftedError(SafeOutputError):
    def __init__(self, expected_sha: str, actual_sha: str, message: str | None = None) -> None:
        self.expected_sha = expected_sha
        self.actual_sha = actual_sha
        super().__init__(
            message
            or f"PR head commit is {actual_sha}, expected {expected_sha}; refusing due to drift"
        )


def parse_github_repo(origin_url: str) -> str:
    match = _GITHUB_REMOTE.fullmatch(origin_url)
    repo = match["repo"] if match else ""
    if not match or ".." in repo or repo.endswith(".") or repo.lower().endswith(".git"):
        raise SafeOutputError(
            f"origin {redact_secrets(origin_url)!r} is not https://github.com/<owner>/<repo> "
            "or git@github.com:<owner>/<repo>"
        )
    return f"{match['owner']}/{repo}"


def check_publishable(run: RunRecord, expected_sha: str) -> str:
    if not SHA.fullmatch(expected_sha):
        raise SafeOutputError(f"--sha {expected_sha!r} is not a full lowercase hex commit sha")
    if run.state is not RunState.VERIFIED:
        raise SafeOutputError(f"run {run.run_id} is {run.state}, not VERIFIED; refusing to publish")
    if run.head_sha is None or run.head_sha != expected_sha:
        raise SafeOutputError(
            f"--sha {expected_sha} does not match run {run.run_id} head_sha {run.head_sha}"
        )
    return run.head_sha


def read_forge_token(
    forge_account: str, *, gh_bin: str = "gh", toolchain_path: Path | None = None
) -> str:
    if not re.fullmatch(_LOGIN, forge_account):
        raise SafeOutputError(f"forge_account {forge_account!r} is not a GitHub login")
    command = f"gh auth token --user {forge_account}"
    proc = _run_gh(
        [gh_bin, "auth", "token", "--user", forge_account], toolchain_path, token=None, cwd=None
    )
    if proc.returncode != 0:
        raise SafeOutputError(
            f"`{command}` failed with exit {proc.returncode}: {_tail(proc.stderr)}"
        )
    try:
        token = proc.stdout.removesuffix(b"\n").decode("ascii")
    except UnicodeDecodeError:
        raise SafeOutputError(f"`{command}` printed a token that is not ASCII") from None
    if not token or token != token.strip() or any(ch in token for ch in _TOKEN_FORBIDDEN):
        raise SafeOutputError(f"`{command}` printed an empty or multi-line token")
    return token


def verify_publish_preconditions(
    run: RunRecord,
    repo_cfg: RepoConfig,
    cp_mirror: Path,
    expected_sha: str,
    pr_title: str,
    pr_body: str,
    *,
    hstack_home: Path | None = None,
) -> str:
    head_sha = check_publishable(run, expected_sha)
    if run.repo_id != repo_cfg.repo_id:
        raise SafeOutputError(
            f"run {run.run_id} belongs to repo {run.repo_id}, not {repo_cfg.repo_id}"
        )
    _check_draft(run, pr_title, pr_body, hstack_home)
    toolchain = repo_cfg.toolchain_path
    try:
        require_branch(run.base_branch, toolchain)
        mirror_sha = branch_sha(cp_mirror, run.branch_name, toolchain_path=toolchain)
        origin_url = read_origin_url(cp_mirror, toolchain_path=toolchain)
        messages = commit_messages(cp_mirror, run.base_sha, head_sha, toolchain_path=toolchain)
    except CloneError as exc:
        raise SafeOutputError(f"refusing to publish run {run.run_id}: {exc}") from exc
    if mirror_sha != head_sha:
        raise SafeOutputError(
            f"mirror refs/heads/{run.branch_name} is {mirror_sha}, not {head_sha}; "
            "refusing to publish a drifted branch"
        )
    if hide_private_paths(messages, hstack_home) != messages:
        raise SafeOutputError(
            f"run {run.run_id} commit message holds a private path; refusing to publish. "
            f"Run `hstack close {run.run_id}`, fix the spec and start a new run"
        )
    return parse_github_repo(origin_url)


def _check_draft(run: RunRecord, title: str, body: str, hstack_home: Path | None) -> None:
    problem = pr_draft_problem(title, body)
    if problem is not None:
        raise SafeOutputError(f"run {run.run_id} PR draft {problem}; refusing to publish")
    if hide_private_paths(title, hstack_home) != title:
        raise SafeOutputError(
            f"run {run.run_id} PR draft title holds a private path; refusing to publish. Remove "
            "the path from the run's pr-draft.json. If the spec holds it too, run "
            f"`hstack close {run.run_id}`, fix the spec and start a new run"
        )
    for number, line in enumerate(body.splitlines(), 1):
        if (hidden := hide_private_paths(line, hstack_home)) != line:
            raise SafeOutputError(
                f"run {run.run_id} PR draft body line {number} holds a private path: {hidden!r}; "
                "refusing to publish. Remove the path from the run's pr-draft.json"
            )


def push_verified_branch(
    run: RunRecord,
    repo_cfg: RepoConfig,
    cp_mirror: Path,
    expected_sha: str,
    owner_repo: str,
    token: str,
) -> None:
    head_sha = check_publishable(run, expected_sha)
    _check_repo(run, repo_cfg)
    verified_repo = _require_owner_repo(owner_repo)
    _require_token(token)
    _require_branch(run.branch_name, repo_cfg.toolchain_path)
    try:
        push_branch(
            cp_mirror,
            head_sha,
            run.branch_name,
            f"https://github.com/{verified_repo}.git",
            token,
            toolchain_path=repo_cfg.toolchain_path,
        )
    except CloneError as exc:
        raise SafeOutputUnknownError(
            f"push of {run.branch_name} failed: {_scrub(str(exc), token)}"
        ) from None


def open_verified_pr(
    run: RunRecord,
    repo_cfg: RepoConfig,
    expected_sha: str,
    owner_repo: str,
    pr_title: str,
    pr_body: str,
    token: str,
    *,
    gh_bin: str = "gh",
    hstack_home: Path | None = None,
) -> PublishResult:
    head_sha = check_publishable(run, expected_sha)
    _check_repo(run, repo_cfg)
    verified_repo = _require_owner_repo(owner_repo)
    _require_token(token)
    _require_branch(run.base_branch, repo_cfg.toolchain_path)
    _require_branch(run.branch_name, repo_cfg.toolchain_path)
    _check_draft(run, pr_title, pr_body, hstack_home)
    with tempfile.TemporaryDirectory(prefix="hstack-pr-", dir=run_folder()) as scratch:
        body_file = Path(scratch) / "body.md"
        fd = os.open(body_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            stream.write(pr_body)
        proc = _run_gh(
            [
                gh_bin,
                "pr",
                "create",
                f"--repo={verified_repo}",
                f"--base={run.base_branch}",
                f"--head={run.branch_name}",
                f"--title={pr_title}",
                f"--body-file={body_file}",
            ],
            repo_cfg.toolchain_path,
            token=token,
            cwd=Path(scratch),
            write=True,
        )
    if proc.returncode != 0:
        raise SafeOutputUnknownError(
            f"gh pr create failed with exit {proc.returncode}: "
            f"{_tail(proc.stderr or proc.stdout, token)}"
        )
    number, url = _pr_url(proc.stdout.decode("utf-8", errors="replace"), verified_repo, token)
    return PublishResult(
        pr_number=number, pr_url=url, head_sha=head_sha, branch_name=run.branch_name
    )


def publish_run(
    run: RunRecord,
    repo_cfg: RepoConfig,
    cp_mirror: Path,
    expected_sha: str,
    pr_title: str,
    pr_body: str,
    *,
    gh_bin: str = "gh",
    hstack_home: Path | None = None,
) -> PublishResult:
    owner_repo = verify_publish_preconditions(
        run, repo_cfg, cp_mirror, expected_sha, pr_title, pr_body, hstack_home=hstack_home
    )
    token = read_forge_token(
        repo_cfg.forge_account, gh_bin=gh_bin, toolchain_path=repo_cfg.toolchain_path
    )
    push_verified_branch(run, repo_cfg, cp_mirror, expected_sha, owner_repo, token)
    return open_verified_pr(
        run,
        repo_cfg,
        expected_sha,
        owner_repo,
        pr_title,
        pr_body,
        token,
        gh_bin=gh_bin,
        hstack_home=hstack_home,
    )


def find_pr_for_branch(
    owner_repo: str,
    branch_name: str,
    token: str,
    *,
    gh_bin: str = "gh",
    toolchain_path: Path | None = None,
) -> PrInfo | None:
    verified_repo = _require_owner_repo(owner_repo)
    _require_token(token)
    try:
        require_branch(branch_name, toolchain_path)
    except CloneError as exc:
        raise SafeOutputError(str(exc)) from exc
    with tempfile.TemporaryDirectory(prefix="hstack-gh-", dir=run_folder()) as scratch:
        proc = _run_gh(
            [
                gh_bin,
                "pr",
                "list",
                f"--repo={verified_repo}",
                f"--head={branch_name}",
                "--state=all",
                "--json=number,url,state,headRefOid",
            ],
            toolchain_path,
            token=token,
            cwd=Path(scratch),
        )
    if proc.returncode != 0:
        raise SafeOutputError(
            f"gh pr list failed with exit {proc.returncode}: "
            f"{_tail(proc.stderr or proc.stdout, token)}"
        )
    raw = _parse_gh_json(proc.stdout, "gh pr list", token)
    if not isinstance(raw, list):
        raise SafeOutputError("gh pr list returned non-array JSON")
    if not raw:
        return None
    if len(raw) > 1:
        raise SafeOutputError(
            f"gh pr list returned {len(raw)} pull requests for branch {branch_name}; "
            "refusing to guess"
        )
    return _parse_pr_info(raw[0], verified_repo, "gh pr list", token)


def inspect_pr(
    owner_repo: str,
    pr_number: int,
    token: str,
    *,
    gh_bin: str = "gh",
    toolchain_path: Path | None = None,
) -> PrInfo:
    verified_repo = _require_owner_repo(owner_repo)
    _require_pr_number(pr_number)
    _require_token(token)
    with tempfile.TemporaryDirectory(prefix="hstack-gh-", dir=run_folder()) as scratch:
        proc = _run_gh(
            [
                gh_bin,
                "pr",
                "view",
                str(pr_number),
                f"--repo={verified_repo}",
                "--json=number,url,state,headRefOid",
            ],
            toolchain_path,
            token=token,
            cwd=Path(scratch),
        )
    if proc.returncode != 0:
        raise SafeOutputError(
            f"gh pr view failed with exit {proc.returncode}: "
            f"{_tail(proc.stderr or proc.stdout, token)}"
        )
    raw = _parse_gh_json(proc.stdout, "gh pr view", token)
    info = _parse_pr_info(raw, verified_repo, "gh pr view", token)
    if info.number != pr_number:
        raise SafeOutputError(f"gh pr view returned PR #{info.number}, expected #{pr_number}")
    return info


def check_pr_checks(
    owner_repo: str,
    pr_number: int,
    token: str,
    *,
    gh_bin: str = "gh",
    toolchain_path: Path | None = None,
) -> None:
    verified_repo = _require_owner_repo(owner_repo)
    _require_pr_number(pr_number)
    _require_token(token)
    with tempfile.TemporaryDirectory(prefix="hstack-gh-", dir=run_folder()) as scratch:
        proc = _run_gh(
            [
                gh_bin,
                "pr",
                "checks",
                str(pr_number),
                f"--repo={verified_repo}",
                "--json=name,bucket",
            ],
            toolchain_path,
            token=token,
            cwd=Path(scratch),
        )
    if proc.returncode != 0:
        raise SafeOutputError(
            f"gh pr checks failed with exit {proc.returncode}: "
            f"{_tail(proc.stderr or proc.stdout, token)}"
        )
    # With --json, gh exits 0 for failed, pending and cancelled checks too.
    checks = _parse_pr_checks(_parse_gh_json(proc.stdout, "gh pr checks", token), token)
    refusing = sorted(
        (_REFUSING_BUCKETS.index(bucket), name, bucket)
        for name, bucket in checks
        if bucket in _REFUSING_BUCKETS
    )
    if refusing:
        names = ", ".join(f"{_quoted(name, token)} ({bucket})" for _, name, bucket in refusing)
        raise SafeOutputError(
            f"gh pr checks: {len(refusing)} of {len(checks)} checks did not pass: "
            f"{names[:_TAIL_CHARS]}"
        )


def fetch_github_issue(
    owner_repo: str,
    issue_number: int,
    token: str,
    *,
    gh_bin: str = "gh",
    toolchain_path: Path | None = None,
) -> GitHubIssue:
    verified_repo = _require_owner_repo(owner_repo)
    _require_issue_number(issue_number)
    _require_token(token)
    endpoint = f"repos/{verified_repo}/issues/{issue_number}"
    with tempfile.TemporaryDirectory(prefix="hstack-gh-", dir=run_folder()) as scratch:
        proc = _run_gh(
            [gh_bin, "api", endpoint],
            toolchain_path,
            token=token,
            cwd=Path(scratch),
        )
    if proc.returncode != 0:
        raise SafeOutputError(
            f"gh api {endpoint} failed with exit {proc.returncode}: "
            f"{_tail(proc.stderr or proc.stdout, token)}"
        )
    raw = _parse_gh_json(proc.stdout, f"gh api {endpoint}", token)
    return _parse_github_issue(raw, issue_number, f"gh api {endpoint}", token)


def verify_merge_preconditions(
    run: RunRecord,
    repo_cfg: RepoConfig,
    cp_mirror: Path,
    expected_sha: str,
) -> str:
    if not SHA.fullmatch(expected_sha):
        raise SafeOutputError(f"--sha {expected_sha!r} is not a full lowercase hex commit sha")
    if run.state is not RunState.PR_OPENED:
        raise SafeOutputError(f"run {run.run_id} is {run.state}, not PR_OPENED; refusing to merge")
    if run.pr_number is None or run.pr_url is None:
        raise SafeOutputError(f"run {run.run_id} has no pull request recorded; refusing to merge")
    _require_pr_number(run.pr_number)
    if run.head_sha is None or run.head_sha != expected_sha:
        raise SafeOutputError(
            f"--sha {expected_sha} does not match run {run.run_id} head_sha {run.head_sha}"
        )
    if run.repo_id != repo_cfg.repo_id:
        raise SafeOutputError(
            f"run {run.run_id} belongs to repo {run.repo_id}, not {repo_cfg.repo_id}"
        )
    try:
        origin_url = read_origin_url(cp_mirror, toolchain_path=repo_cfg.toolchain_path)
    except CloneError as exc:
        raise SafeOutputError(f"refusing to merge run {run.run_id}: {exc}") from exc
    return parse_github_repo(origin_url)


def execute_pr_merge(
    owner_repo: str,
    pr_number: int,
    expected_sha: str,
    branch_name: str,
    pr_url: str,
    token: str,
    *,
    gh_bin: str = "gh",
    toolchain_path: Path | None = None,
) -> MergeResult:
    verified_repo = _require_owner_repo(owner_repo)
    _require_pr_number(pr_number)
    if not SHA.fullmatch(expected_sha):
        raise SafeOutputError(f"--sha {expected_sha!r} is not a full lowercase hex commit sha")
    _require_token(token)
    with tempfile.TemporaryDirectory(prefix="hstack-gh-", dir=run_folder()) as scratch:
        proc = _run_gh(
            [
                gh_bin,
                "pr",
                "merge",
                str(pr_number),
                f"--repo={verified_repo}",
                "--squash",
                f"--match-head-commit={expected_sha}",
            ],
            toolchain_path,
            token=token,
            cwd=Path(scratch),
            write=True,
        )
    if proc.returncode != 0:
        raise SafeOutputUnknownError(
            f"gh pr merge failed with exit {proc.returncode}: "
            f"{_tail(proc.stderr or proc.stdout, token)}"
        )
    return MergeResult(
        pr_number=pr_number,
        pr_url=pr_url,
        head_sha=expected_sha,
        branch_name=branch_name,
    )


def merge_pr(
    run: RunRecord,
    repo_cfg: RepoConfig,
    cp_mirror: Path,
    expected_sha: str,
    *,
    gh_bin: str = "gh",
) -> MergeResult:
    owner_repo = verify_merge_preconditions(run, repo_cfg, cp_mirror, expected_sha)
    assert run.pr_number is not None
    toolchain = repo_cfg.toolchain_path
    token = read_forge_token(repo_cfg.forge_account, gh_bin=gh_bin, toolchain_path=toolchain)
    info = inspect_pr(
        owner_repo, run.pr_number, token, gh_bin=gh_bin, toolchain_path=toolchain
    )
    if info.head_ref_oid != expected_sha:
        raise PrDriftedError(expected_sha, info.head_ref_oid)
    if info.state == "MERGED":
        return MergeResult(
            pr_number=run.pr_number,
            pr_url=info.url,
            head_sha=expected_sha,
            branch_name=run.branch_name,
        )
    if info.state != "OPEN":
        raise SafeOutputError(f"PR #{run.pr_number} is {info.state} without merging")
    check_pr_checks(owner_repo, run.pr_number, token, gh_bin=gh_bin, toolchain_path=toolchain)
    return execute_pr_merge(
        owner_repo,
        run.pr_number,
        expected_sha,
        run.branch_name,
        info.url,
        token,
        gh_bin=gh_bin,
        toolchain_path=toolchain,
    )


def _check_repo(run: RunRecord, repo_cfg: RepoConfig) -> None:
    if run.repo_id != repo_cfg.repo_id:
        raise SafeOutputError(
            f"run {run.run_id} belongs to repo {run.repo_id}, not {repo_cfg.repo_id}"
        )


def _require_branch(branch_name: str, toolchain_path: Path | None) -> None:
    try:
        require_branch(branch_name, toolchain_path)
    except CloneError as exc:
        raise SafeOutputError(str(exc)) from exc


def _require_owner_repo(owner_repo: str) -> str:
    if not owner_repo or owner_repo.startswith("-") or owner_repo.count("/") != 1:
        raise SafeOutputError(f"invalid GitHub repo {redact_secrets(owner_repo)!r}")
    return parse_github_repo(f"https://github.com/{owner_repo}")


def _require_pr_number(pr_number: int) -> int:
    if isinstance(pr_number, bool) or pr_number < 1:
        raise SafeOutputError(f"invalid PR number {pr_number!r}")
    return pr_number


def _require_issue_number(issue_number: int) -> int:
    if isinstance(issue_number, bool) or issue_number < 1:
        raise SafeOutputError(f"invalid issue number {issue_number!r}")
    return issue_number


def _require_token(token: str) -> str:
    if not token or token != token.strip() or any(ch in token for ch in _TOKEN_FORBIDDEN):
        raise SafeOutputError("forge token must be non-empty and single-line")
    return token


def _parse_gh_json(stdout: bytes, what: str, token: str) -> object:
    text = stdout.decode("utf-8", errors="replace")
    try:
        return parse_json(text)
    except ValueError:
        raise SafeOutputError(
            f"{what} returned malformed JSON: {_scrub(text, token).strip()[-_TAIL_CHARS:]}"
        ) from None


def _parse_pr_checks(raw: object, token: str) -> list[tuple[str, str]]:
    if not isinstance(raw, list):
        raise SafeOutputError("gh pr checks returned non-array JSON")
    if not raw:
        raise SafeOutputError("gh pr checks returned an empty list of checks")
    checks: list[tuple[str, str]] = []
    for entry in raw:
        if not isinstance(entry, dict):
            raise SafeOutputError("gh pr checks returned a non-object check")
        name, bucket = entry.get("name"), entry.get("bucket")
        if not isinstance(name, str):
            raise SafeOutputError("gh pr checks returned a check without a text name")
        if not isinstance(bucket, str):
            raise SafeOutputError(
                "gh pr checks returned no text bucket for check "
                f"{_quoted(name, token)[:_TAIL_CHARS]}"
            )
        if bucket not in _PASSING_BUCKETS and bucket not in _REFUSING_BUCKETS:
            raise SafeOutputError(
                f"gh pr checks returned unknown bucket {_quoted(bucket, token)[:_TAIL_CHARS]} "
                f"for check {_quoted(name, token)[:_TAIL_CHARS]}"
            )
        checks.append((name, bucket))
    return checks


def _parse_pr_info(raw: object, owner_repo: str, what: str, token: str) -> PrInfo:
    if not isinstance(raw, dict):
        raise SafeOutputError(f"{what} returned non-object PR payload")
    number = raw.get("number")
    url = raw.get("url")
    state = raw.get("state")
    head_ref_oid = raw.get("headRefOid")
    if not isinstance(number, int) or isinstance(number, bool) or number < 1:
        raise SafeOutputError(f"{what} returned invalid PR number {_scrub(repr(number), token)}")
    if not isinstance(url, str):
        raise SafeOutputError(f"{what} returned invalid PR URL")
    match = _PR_URL.fullmatch(url)
    if not match or match["repo"].lower() != owner_repo.lower() or int(match["number"]) != number:
        raise SafeOutputError(
            f"{what} returned PR URL {_scrub(url, token)!r} not matching {owner_repo}#{number}"
        )
    pr_state = _PR_STATES.get(state) if isinstance(state, str) else None
    if pr_state is None:
        raise SafeOutputError(f"{what} returned invalid PR state {_scrub(repr(state), token)}")
    if not isinstance(head_ref_oid, str) or not SHA.fullmatch(head_ref_oid):
        raise SafeOutputError(
            f"{what} returned invalid headRefOid {_scrub(repr(head_ref_oid), token)}"
        )
    return PrInfo(number=number, url=url, state=pr_state, head_ref_oid=head_ref_oid)


def _parse_github_issue(
    raw: object, expected_number: int, what: str, token: str
) -> GitHubIssue:
    if not isinstance(raw, dict):
        raise SafeOutputError(f"{what} returned non-object issue payload")
    number = raw.get("number")
    if not isinstance(number, int) or isinstance(number, bool) or number < 1:
        raise SafeOutputError(
            f"{what} returned invalid issue number {_scrub(repr(number), token)}"
        )
    if number != expected_number:
        raise SafeOutputError(f"{what} returned issue #{number}, expected #{expected_number}")
    title = raw.get("title")
    if not isinstance(title, str):
        raise SafeOutputError(f"{what} returned invalid issue title")
    raw_body = raw.get("body")
    if raw_body is None:
        body = ""
    elif isinstance(raw_body, str):
        body = raw_body
    else:
        raise SafeOutputError(f"{what} returned invalid issue body")
    user = raw.get("user")
    if user is None:
        raise SafeOutputError(f"{what} returned missing issue author")
    if not isinstance(user, dict):
        raise SafeOutputError(f"{what} returned invalid issue author")
    login = user.get("login")
    if not isinstance(login, str):
        raise SafeOutputError(f"{what} returned invalid issue author")
    state = raw.get("state")
    if not isinstance(state, str) or not state:
        raise SafeOutputError(f"{what} returned invalid issue state {_scrub(repr(state), token)}")
    html_url = raw.get("html_url")
    if not isinstance(html_url, str) or not html_url:
        raise SafeOutputError(f"{what} returned invalid issue html_url")
    updated_at = raw.get("updated_at")
    if not isinstance(updated_at, str) or not updated_at or "\x00" in updated_at:
        raise SafeOutputError(f"{what} returned invalid issue updated_at")
    return GitHubIssue(
        number=number,
        title=title,
        body=body,
        author_login=login,
        state=state,
        html_url=html_url,
        updated_at=updated_at,
        is_pull_request="pull_request" in raw,
    )


def _pr_url(stdout: str, owner_repo: str, token: str) -> tuple[int, str]:
    for line in reversed(stdout.splitlines()):
        match = _PR_URL.fullmatch(line.strip())
        if match and match["repo"].lower() == owner_repo.lower():
            return int(match["number"]), match[0]
    printed = _scrub(stdout, token)[-_TAIL_CHARS:]
    raise SafeOutputUnknownError(
        f"gh pr create printed no {owner_repo} pull request URL: {printed}"
    )


def _gh_env(toolchain_path: Path | None, token: str | None) -> dict[str, str]:
    if toolchain_path is not None and ":" in str(toolchain_path):
        raise SafeOutputError(f"toolchain_path {toolchain_path} must not contain ':'")
    keys = _GH_PASSTHROUGH if token is not None else (*_GH_PASSTHROUGH, *_GH_AUTH_CONFIG)
    env = {key: os.environ[key] for key in keys if key in os.environ}
    dirs = [
        *(() if toolchain_path is None else (str(toolchain_path),)),
        str(Path.home() / ".local/bin"),
        *_SYSTEM_PATH,
    ]
    env |= {
        "PATH": ":".join(dict.fromkeys(dirs)),
        "GH_PROMPT_DISABLED": "1",
        "GH_NO_UPDATE_NOTIFIER": "1",
        "NO_COLOR": "1",
    }
    if token is not None:
        env["GH_TOKEN"] = token
    return env


def _run_gh(
    argv: list[str],
    toolchain_path: Path | None,
    *,
    token: str | None,
    cwd: Path | None,
    write: bool = False,
) -> subprocess.CompletedProcess[bytes]:
    env = _gh_env(toolchain_path, token)
    binary = shutil.which(argv[0], path=env["PATH"])
    if binary is None:
        raise SafeOutputError(f"{argv[0]} not found on PATH {env['PATH']}")
    what = " ".join(["gh", *argv[1:3]])
    try:
        return subprocess.run(
            [binary, *argv[1:]],
            cwd=cwd,
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=_GH_TIMEOUT_S,
            check=False,
        )
    except subprocess.TimeoutExpired:
        error_type = SafeOutputUnknownError if write else SafeOutputError
        raise error_type(f"{what} timed out after {_GH_TIMEOUT_S}s") from None
    except (OSError, ValueError) as exc:
        raise SafeOutputError(f"cannot start {what}: {_scrub(str(exc), token)}") from None


def _tail(output: bytes, token: str | None = None) -> str:
    return _scrub(output.decode("utf-8", errors="replace"), token).strip()[-_TAIL_CHARS:]


def _scrub(text: str, token: str | None) -> str:
    return redact_secrets(text if token is None else text.replace(token, _MASK))


def _quoted(text: str, token: str) -> str:
    """Give outside text on one line. Scrub it first, because an escape can split a secret."""
    return repr(_scrub(text, token))
