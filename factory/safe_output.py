import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

from factory.clone import CloneError, branch_sha, push_branch, read_origin_url, require_branch
from factory.drivers import redact_secrets
from factory.store import pr_draft_problem
from factory.types import PublishResult, RepoConfig, RunRecord, RunState

SHA = re.compile(r"[0-9a-f]{40}|[0-9a-f]{64}")
_LOGIN = r"[A-Za-z0-9][A-Za-z0-9-]{0,38}"
_GITHUB_REMOTE = re.compile(
    rf"(?:https://(?i:github\.com)/|git@(?i:github\.com):)(?P<owner>{_LOGIN})/"
    r"(?P<repo>[A-Za-z0-9._-]{1,100}?)(?:\.git)?/?"
)
_PR_URL = re.compile(r"https://github\.com/(?P<repo>[^/\s]+/[^/\s]+)/pull/(?P<number>[1-9][0-9]*)")
_SYSTEM_PATH = ("/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin")
_GH_PASSTHROUGH = ("HOME", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL")
_GH_AUTH_CONFIG = ("XDG_CONFIG_HOME", "GH_CONFIG_DIR")
_TOKEN_FORBIDDEN = ("\n", "\r", "\x00")
_MASK = "[REDACTED]"
_GH_TIMEOUT_S = 120
_TAIL_CHARS = 500


class SafeOutputError(RuntimeError):
    pass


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


def publish_run(
    run: RunRecord,
    repo_cfg: RepoConfig,
    cp_mirror: Path,
    expected_sha: str,
    pr_title: str,
    pr_body: str,
    *,
    gh_bin: str = "gh",
) -> PublishResult:
    head_sha = check_publishable(run, expected_sha)
    if run.repo_id != repo_cfg.repo_id:
        raise SafeOutputError(
            f"run {run.run_id} belongs to repo {run.repo_id}, not {repo_cfg.repo_id}"
        )
    problem = pr_draft_problem(pr_title, pr_body)
    if problem is not None:
        raise SafeOutputError(f"run {run.run_id} PR draft {problem}; refusing to publish")
    toolchain = repo_cfg.toolchain_path
    try:
        require_branch(run.base_branch, toolchain)
        mirror_sha = branch_sha(cp_mirror, run.branch_name, toolchain_path=toolchain)
        origin_url = read_origin_url(cp_mirror, toolchain_path=toolchain)
    except CloneError as exc:
        raise SafeOutputError(f"refusing to publish run {run.run_id}: {exc}") from exc
    if mirror_sha != head_sha:
        raise SafeOutputError(
            f"mirror refs/heads/{run.branch_name} is {mirror_sha}, not {head_sha}; "
            "refusing to publish a drifted branch"
        )
    owner_repo = parse_github_repo(origin_url)
    token = read_forge_token(repo_cfg.forge_account, gh_bin=gh_bin, toolchain_path=toolchain)
    try:
        push_branch(
            cp_mirror,
            head_sha,
            run.branch_name,
            f"https://github.com/{owner_repo}.git",
            token,
            toolchain_path=toolchain,
        )
    except CloneError as exc:
        raise SafeOutputError(
            f"push of {run.branch_name} failed: {_scrub(str(exc), token)}"
        ) from None
    with tempfile.TemporaryDirectory(prefix="hstack-pr-") as scratch:
        body_file = Path(scratch) / "body.md"
        fd = os.open(body_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            stream.write(pr_body)
        proc = _run_gh(
            [
                gh_bin,
                "pr",
                "create",
                f"--repo={owner_repo}",
                f"--base={run.base_branch}",
                f"--head={run.branch_name}",
                f"--title={pr_title}",
                f"--body-file={body_file}",
            ],
            toolchain,
            token=token,
            cwd=Path(scratch),
        )
    if proc.returncode != 0:
        raise SafeOutputError(
            f"gh pr create failed with exit {proc.returncode}: "
            f"{_tail(proc.stderr or proc.stdout, token)}"
        )
    number, url = _pr_url(proc.stdout.decode("utf-8", errors="replace"), owner_repo, token)
    return PublishResult(
        pr_number=number, pr_url=url, head_sha=head_sha, branch_name=run.branch_name
    )


def _pr_url(stdout: str, owner_repo: str, token: str) -> tuple[int, str]:
    for line in reversed(stdout.splitlines()):
        match = _PR_URL.fullmatch(line.strip())
        if match and match["repo"].lower() == owner_repo.lower():
            return int(match["number"]), match[0]
    printed = _scrub(stdout, token)[-_TAIL_CHARS:]
    raise SafeOutputError(f"gh pr create printed no {owner_repo} pull request URL: {printed}")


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
    argv: list[str], toolchain_path: Path | None, *, token: str | None, cwd: Path | None
) -> subprocess.CompletedProcess[bytes]:
    env = _gh_env(toolchain_path, token)
    binary = shutil.which(argv[0], path=env["PATH"])
    if binary is None:
        raise SafeOutputError(f"{argv[0]} not found on PATH {env['PATH']}")
    what = f"gh {argv[1]} {argv[2]}"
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
        raise SafeOutputError(f"{what} timed out after {_GH_TIMEOUT_S}s") from None
    except (OSError, ValueError) as exc:
        raise SafeOutputError(f"cannot start {what}: {_scrub(str(exc), token)}") from None


def _tail(output: bytes, token: str | None = None) -> str:
    return _scrub(output.decode("utf-8", errors="replace"), token).strip()[-_TAIL_CHARS:]


def _scrub(text: str, token: str | None) -> str:
    return redact_secrets(text if token is None else text.replace(token, _MASK))
