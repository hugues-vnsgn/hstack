import contextlib
import errno
import fcntl
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import uuid
from collections.abc import Mapping, Sequence
from pathlib import Path, PurePosixPath
from typing import IO, Literal, overload

from factory.config import SLUG, default_hstack_home
from factory.drivers import redact_secrets
from factory.gates import DiffEntry, expand_env, parse_name_status, run_process_group
from factory.scratch import recorded_folder, run_folder
from factory.types import RepoConfig, SetupConfig

CP_AUTHOR_NAME = "hStack Control Plane"
CP_AUTHOR_EMAIL = "hstack-control-plane@local"
READY_MARKER = ".ready"
PROMOTE_LOCK = ".promote.lock"
NPM_CACHE_DIRNAME = "_npm-cache"
CACHED_HOME_DIRNAME = "_home"

_SYSTEM_PATH = "/usr/bin:/bin:/usr/sbin:/sbin"
_CP = "/bin/cp"
_SHA_RE = re.compile(r"[0-9a-f]{40}|[0-9a-f]{64}")
_CO_AUTHORED_RE = re.compile(r"^\s*co-authored-by\s*:", re.IGNORECASE | re.MULTILINE)
# Git exits 0 after these messages, although it left a file out.
_LEFT_OUT_RE = re.compile(
    r"^(?:error: |Ignoring path )|could not open directory|Permission denied", re.MULTILINE
)
_PASSTHROUGH_ENV =("USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR")
_LOCKOUT = (
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "advice.detachedHead=false",
    "-c",
    "init.defaultBranch=hstack-unborn",
)
_IDENTITY = ("-c", f"user.name={CP_AUTHOR_NAME}", "-c", f"user.email={CP_AUTHOR_EMAIL}")
_TOKEN_HELPER = (
    "-c",
    "credential.helper=",
    "-c",
    'credential.https://github.com.helper=!f() { test "$1" = get || exit 0; '
    "printf 'username=x-access-token\\npassword=%s\\n' \"$GH_TOKEN\"; }; f",
)
_TOKEN_FORBIDDEN = ("\n", "\r", "\x00")
_TAIL_CHARS = 2000
_NODE_LOCKFILES = frozenset(
    {
        "package-lock.json",
        "npm-shrinkwrap.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "bun.lock",
        "bun.lockb",
    }
)


class CloneError(RuntimeError):
    pass


def _path_env(toolchain_path: Path | None) -> str:
    if toolchain_path is None:
        return _SYSTEM_PATH
    if ":" in str(toolchain_path):
        raise CloneError(f"toolchain_path {toolchain_path} must not contain ':'")
    return f"{toolchain_path}:{_SYSTEM_PATH}"


def _git_env(toolchain_path: Path | None, extra: Mapping[str, str] | None) -> dict[str, str]:
    env = {key: os.environ[key] for key in _PASSTHROUGH_ENV if key in os.environ}
    env |= {
        "PATH": _path_env(toolchain_path),
        "HOME": os.devnull,
        "GIT_TERMINAL_PROMPT": "0",
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_CONFIG_GLOBAL": "/dev/null",
    }
    return env | dict(extra or {})


@overload
def _run_git(
    args: Sequence[str],
    *,
    cwd: Path | None,
    env: Mapping[str, str] | None,
    timeout_s: int,
    toolchain_path: Path | None,
    check: bool,
    text: Literal[True],
    stdin: int | IO[bytes] = ...,
) -> subprocess.CompletedProcess[str]: ...


@overload
def _run_git(
    args: Sequence[str],
    *,
    cwd: Path | None,
    env: Mapping[str, str] | None,
    timeout_s: int,
    toolchain_path: Path | None,
    check: bool,
    text: Literal[False],
    stdin: int | IO[bytes] = ...,
) -> subprocess.CompletedProcess[bytes]: ...


def _run_git(
    args: Sequence[str],
    *,
    cwd: Path | None,
    env: Mapping[str, str] | None,
    timeout_s: int,
    toolchain_path: Path | None,
    check: bool,
    text: bool,
    stdin: int | IO[bytes] = subprocess.DEVNULL,
) -> subprocess.CompletedProcess[str] | subprocess.CompletedProcess[bytes]:
    full_env = _git_env(toolchain_path, env)
    git = shutil.which("git", path=full_env["PATH"])
    if git is None:
        raise CloneError(f"git not found on PATH {full_env['PATH']}")
    argv = [git, *_LOCKOUT, *args]
    try:
        if text:
            proc: subprocess.CompletedProcess[str] | subprocess.CompletedProcess[bytes] = (
                subprocess.run(
                    argv,
                    cwd=cwd,
                    env=full_env,
                    stdin=stdin,
                    capture_output=True,
                    encoding="utf-8",
                    errors="replace",
                    timeout=timeout_s,
                )
            )
        else:
            proc = subprocess.run(
                argv,
                cwd=cwd,
                env=full_env,
                stdin=stdin,
                capture_output=True,
                timeout=timeout_s,
            )
    except subprocess.TimeoutExpired as exc:
        raise CloneError(f"git {' '.join(args)} timed out after {timeout_s}s") from exc
    except OSError as exc:
        raise CloneError(f"git {' '.join(args)} could not start: {exc}") from exc
    if check and proc.returncode != 0:
        stderr = (
            proc.stderr if isinstance(proc.stderr, str) else proc.stderr.decode(errors="replace")
        )
        raise CloneError(
            f"git {' '.join(args)} failed with exit {proc.returncode}: "
            f"{_tail(stderr, full_env.get('GH_TOKEN'))}"
        )
    return proc


def _tail(output: str, token: str | None = None) -> str:
    if token:
        output = output.replace(token, "[REDACTED]")
    return redact_secrets(output).strip()[-_TAIL_CHARS:]


def _git(
    args: Sequence[str],
    *,
    cwd: Path | None = None,
    env: Mapping[str, str] | None = None,
    timeout_s: int = 120,
    toolchain_path: Path | None = None,
    check: bool = True,
) -> subprocess.CompletedProcess[str]:
    return _run_git(
        args,
        cwd=cwd,
        env=env,
        timeout_s=timeout_s,
        toolchain_path=toolchain_path,
        check=check,
        text=True,
    )


def _git_bytes(
    args: Sequence[str], *, toolchain_path: Path | None = None, check: bool = True
) -> subprocess.CompletedProcess[bytes]:
    return _run_git(
        args,
        cwd=None,
        env=None,
        timeout_s=120,
        toolchain_path=toolchain_path,
        check=check,
        text=False,
    )


def _git_dir(repo: Path) -> str:
    return f"--git-dir={repo}"


def _work_tree(repo: Path) -> list[str]:
    return ["-C", str(repo)]


def _require_sha(sha: str) -> str:
    if not _SHA_RE.fullmatch(sha):
        raise CloneError(f"{sha!r} is not a full lowercase hex commit sha")
    return sha


def require_branch(branch: str, toolchain_path: Path | None = None) -> str:
    if branch.startswith("-") or not branch.strip():
        raise CloneError(f"invalid branch name {branch!r}")
    proc = _git(
        ["check-ref-format", f"refs/heads/{branch}"], toolchain_path=toolchain_path, check=False
    )
    if proc.returncode != 0:
        raise CloneError(f"invalid branch name {branch!r}")
    return branch


def _absolute(path: Path, what: str) -> Path:
    if not path.is_absolute():
        raise CloneError(f"{what} {path} must be an absolute path")
    return path


def cp_mirror_path(repo_id: str, hstack_home: Path | None = None) -> Path:
    if not SLUG.fullmatch(repo_id):
        raise CloneError(f"repo id must be a lowercase slug, got {repo_id!r}")
    return (hstack_home or default_hstack_home()) / "mirrors" / f"{repo_id}.git"


def _is_local_relative(url: str) -> bool:
    return "://" not in url and ":" not in url and not url.startswith("/")


def read_origin_url(repo_path: Path, *, toolchain_path: Path | None = None) -> str:
    proc = _git(
        [*_work_tree(repo_path), "config", "--get", "remote.origin.url"],
        toolchain_path=toolchain_path,
        check=False,
    )
    url = proc.stdout.strip()
    if proc.returncode != 0 or not url:
        raise CloneError(f"{repo_path} has no remote.origin.url")
    if url.startswith("-"):
        raise CloneError(f"{repo_path} remote.origin.url {url!r} must not start with '-'")
    return str((repo_path / url).resolve()) if _is_local_relative(url) else url


def _seed_mirror_objects(staging: Path, seed_from: Path, toolchain: Path | None) -> None:
    _git(
        [
            _git_dir(staging),
            "fetch",
            "-q",
            "--no-tags",
            "--",
            str(seed_from),
            "+refs/heads/*:refs/hstack-seed/heads/*",
        ],
        toolchain_path=toolchain,
        timeout_s=600,
        check=False,
    )


def _init_mirror(mirror: Path, url: str, seed_from: Path, toolchain: Path | None) -> None:
    mirror.parent.mkdir(parents=True, exist_ok=True)
    staging = mirror.parent / f".init-{mirror.name}-{os.getpid()}-{uuid.uuid4().hex}"
    try:
        _git(["init", "-q", "--bare", "--", str(staging)], toolchain_path=toolchain)
        _configure_mirror(staging, url, toolchain)
        _seed_mirror_objects(staging, seed_from, toolchain)
        try:
            staging.rename(mirror)
        except OSError as exc:
            if exc.errno not in (errno.EEXIST, errno.ENOTEMPTY) or not mirror.is_dir():
                raise CloneError(f"cannot create mirror {mirror}: {exc}") from exc
    finally:
        shutil.rmtree(staging, ignore_errors=True)


def _configure_mirror(mirror: Path, url: str, toolchain: Path | None) -> None:
    for key, value in (
        ("remote.origin.url", url),
        ("uploadpack.allowAnySHA1InWant", "true"),
        ("gc.auto", "0"),
    ):
        _git([_git_dir(mirror), "config", key, value], toolchain_path=toolchain)


def ensure_cp_mirror(
    repo_cfg: RepoConfig,
    *,
    hstack_home: Path | None = None,
    toolchain_path: Path | None = None,
) -> Path:
    toolchain = toolchain_path or repo_cfg.toolchain_path
    mirror = cp_mirror_path(repo_cfg.repo_id, hstack_home)
    url = read_origin_url(repo_cfg.repo_path, toolchain_path=toolchain)
    if not mirror.exists():
        _init_mirror(mirror, url, repo_cfg.repo_path, toolchain)
    if not (mirror / "HEAD").is_file() or (mirror / ".git").exists():
        raise CloneError(f"{mirror} exists but is not a bare git repository")
    bare = _git([_git_dir(mirror), "rev-parse", "--is-bare-repository"], toolchain_path=toolchain)
    if bare.stdout.strip() != "true":
        raise CloneError(f"{mirror} exists but is not a bare git repository")
    _configure_mirror(mirror, url, toolchain)
    return mirror


def fetch_base_sha(
    repo_cfg: RepoConfig,
    base_branch: str,
    *,
    hstack_home: Path | None = None,
    forge_token: str | None = None,
    remote_url: str = "origin",
    toolchain_path: Path | None = None,
) -> tuple[Path, str]:
    if forge_token and any(ch in forge_token for ch in _TOKEN_FORBIDDEN):
        raise CloneError("forge_token must not contain a newline, carriage return or NUL byte")
    toolchain = toolchain_path or repo_cfg.toolchain_path
    require_branch(base_branch, toolchain)
    mirror = ensure_cp_mirror(repo_cfg, hstack_home=hstack_home, toolchain_path=toolchain)
    remote_ref = f"refs/remotes/origin/{base_branch}"
    auth = _TOKEN_HELPER if forge_token else ()
    env = {"GH_TOKEN": forge_token} if forge_token else None
    _git(
        [
            *auth,
            _git_dir(mirror),
            "fetch",
            "-q",
            "--no-tags",
            "--",
            remote_url,
            f"+refs/heads/{base_branch}:{remote_ref}",
        ],
        env=env,
        toolchain_path=toolchain,
        timeout_s=600,
    )
    proc = _git(
        [_git_dir(mirror), "rev-parse", "--verify", "--end-of-options", f"{remote_ref}^{{commit}}"],
        toolchain_path=toolchain,
    )
    return mirror, _require_sha(proc.stdout.strip())


def branch_sha(cp_mirror: Path, branch_name: str, *, toolchain_path: Path | None = None) -> str:
    require_branch(branch_name, toolchain_path)
    proc = _git(
        [
            _git_dir(cp_mirror),
            "rev-parse",
            "--verify",
            "--end-of-options",
            f"refs/heads/{branch_name}^{{commit}}",
        ],
        toolchain_path=toolchain_path,
        check=False,
    )
    if proc.returncode != 0:
        raise CloneError(f"{cp_mirror} has no branch {branch_name!r}")
    return _require_sha(proc.stdout.strip())


def diff_commits(
    cp_mirror: Path, base_sha: str, head_sha: str, *, toolchain_path: Path | None = None
) -> str:
    _require_sha(base_sha)
    _require_sha(head_sha)
    return _git(
        [
            _git_dir(cp_mirror),
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "-M",
            f"{base_sha}..{head_sha}",
            "--",
        ],
        toolchain_path=toolchain_path,
    ).stdout


def commit_messages(
    cp_mirror: Path, base_sha: str, head_sha: str, *, toolchain_path: Path | None = None
) -> str:
    _require_sha(base_sha)
    _require_sha(head_sha)
    return _git(
        [_git_dir(cp_mirror), "log", "--format=%B", f"{base_sha}..{head_sha}", "--"],
        toolchain_path=toolchain_path,
    ).stdout


def remote_branch_sha(
    cp_mirror: Path,
    branch_name: str,
    remote_url: str,
    forge_token: str,
    *,
    toolchain_path: Path | None = None,
) -> str | None:
    require_branch(branch_name, toolchain_path)
    if not forge_token or any(ch in forge_token for ch in _TOKEN_FORBIDDEN):
        raise CloneError("forge_token must be non-empty with no newline, carriage return or NUL")
    if remote_url.startswith("-"):
        raise CloneError(f"remote url {remote_url!r} must not start with '-'")
    expected_ref = f"refs/heads/{branch_name}"
    proc = _git(
        [
            *_TOKEN_HELPER,
            _git_dir(cp_mirror),
            "ls-remote",
            "--heads",
            "--",
            remote_url,
            expected_ref,
        ],
        env={"GH_TOKEN": forge_token},
        toolchain_path=toolchain_path,
        timeout_s=120,
    )
    matches: list[str] = []
    for line in proc.stdout.splitlines():
        if not line.strip():
            continue
        parts = line.split("\t")
        if len(parts) != 2:
            raise CloneError(f"unexpected git ls-remote output: {_tail(line, forge_token)}")
        sha, ref = parts
        if ref == expected_ref:
            matches.append(_require_sha(sha))
    if not matches:
        return None
    if len(matches) != 1:
        raise CloneError(f"git ls-remote returned {len(matches)} refs for {expected_ref}")
    return matches[0]


def sync_mirror_branch(
    cp_mirror: Path,
    branch_name: str,
    target_sha: str | None,
    *,
    toolchain_path: Path | None = None,
) -> None:
    require_branch(branch_name, toolchain_path)
    ref = f"refs/heads/{branch_name}"
    if target_sha is None:
        _git(
            [_git_dir(cp_mirror), "update-ref", "-d", ref],
            toolchain_path=toolchain_path,
            check=False,
        )
        return
    _require_sha(target_sha)
    _git(
        [_git_dir(cp_mirror), "update-ref", ref, target_sha],
        toolchain_path=toolchain_path,
    )


def push_branch(
    cp_mirror: Path,
    sha: str,
    branch_name: str,
    remote_url: str,
    forge_token: str,
    *,
    toolchain_path: Path | None = None,
) -> None:
    _require_sha(sha)
    require_branch(branch_name, toolchain_path)
    if not forge_token or any(ch in forge_token for ch in _TOKEN_FORBIDDEN):
        raise CloneError("forge_token must be non-empty with no newline, carriage return or NUL")
    if remote_url.startswith("-"):
        raise CloneError(f"remote url {remote_url!r} must not start with '-'")
    _git(
        [
            *_TOKEN_HELPER,
            _git_dir(cp_mirror),
            "push",
            "--porcelain",
            "--no-verify",
            "--",
            remote_url,
            f"{sha}:refs/heads/{branch_name}",
        ],
        env={"GH_TOKEN": forge_token},
        toolchain_path=toolchain_path,
        timeout_s=600,
    )


def _refuse_existing(path: Path, what: str) -> None:
    if path.exists() or path.is_symlink():
        raise CloneError(f"{what} {path} already exists; refusing to reuse it")


def _assert_independent(repo: Path) -> None:
    git_dir = repo / ".git"
    if git_dir.is_symlink() or not git_dir.is_dir():
        raise CloneError(f"{repo}/.git must be a real directory, never a linked worktree file")


def _head(repo: Path, toolchain: Path | None) -> str:
    proc = _git(
        [*_work_tree(repo), "rev-parse", "--verify", "HEAD^{commit}"], toolchain_path=toolchain
    )
    return proc.stdout.strip()


def create_worker_clone(
    cp_mirror: Path,
    base_sha: str,
    clone_path: Path,
    branch_name: str,
    *,
    toolchain_path: Path | None = None,
) -> Path:
    _require_sha(base_sha)
    require_branch(branch_name, toolchain_path)
    _absolute(clone_path, "clone_path")
    _refuse_existing(clone_path, "worker clone")
    clone_path.parent.mkdir(parents=True, exist_ok=True)
    tc = toolchain_path
    wt = _work_tree(clone_path)
    try:
        _git(["init", "-q", "--", str(clone_path)], toolchain_path=tc)
        _git(
            [*wt, "fetch", "-q", "--no-tags", "--", str(cp_mirror), base_sha],
            toolchain_path=tc,
            timeout_s=600,
        )
        _git([*wt, "checkout", "-q", "-b", branch_name, "FETCH_HEAD"], toolchain_path=tc)
        _assert_independent(clone_path)
        if _head(clone_path, tc) != base_sha:
            raise CloneError(f"worker clone {clone_path} HEAD is not {base_sha}")
        remotes = _git([*wt, "remote"], toolchain_path=tc).stdout.strip()
        if remotes:
            raise CloneError(f"worker clone {clone_path} must have no remotes, found {remotes!r}")
    except BaseException:
        shutil.rmtree(clone_path, ignore_errors=True)
        raise
    return clone_path


def reset_worker_clone(
    clone_path: Path,
    cp_mirror: Path,
    target_sha: str,
    branch_name: str,
    *,
    toolchain_path: Path | None = None,
) -> None:
    _require_sha(target_sha)
    require_branch(branch_name, toolchain_path)
    _absolute(clone_path, "clone_path")
    if clone_path.is_symlink():
        raise CloneError(f"worker clone {clone_path} is a symlink; refusing to follow it")
    if not clone_path.exists():
        create_worker_clone(
            cp_mirror, target_sha, clone_path, branch_name, toolchain_path=toolchain_path
        )
        return
    if not clone_path.is_dir():
        raise CloneError(f"worker clone {clone_path} is not a directory")
    git_dir = clone_path / ".git"
    if git_dir.is_symlink():
        raise CloneError(f"{clone_path}/.git must be a real directory, never a symlink")
    tc = toolchain_path
    wt = _work_tree(clone_path)
    # A stop during `git init` can leave a `.git` that is only half there.
    # `-C` would also find a repository around the hStack home, so name the folder.
    found = _git([_git_dir(git_dir), "rev-parse", "--git-dir"], toolchain_path=tc, check=False)
    if found.returncode != 0:
        shutil.rmtree(clone_path)
        create_worker_clone(cp_mirror, target_sha, clone_path, branch_name, toolchain_path=tc)
        return
    _assert_independent(clone_path)
    index_lock = git_dir / "index.lock"
    if index_lock.is_symlink():
        raise CloneError(f"{index_lock} is a symlink; refusing to follow it")
    if index_lock.exists():
        index_lock.unlink()
    remotes = _git([*wt, "remote"], toolchain_path=tc).stdout.strip()
    if remotes:
        raise CloneError(f"worker clone {clone_path} must have no remotes, found {remotes!r}")
    _git([*wt, "clean", "-q", "-f", "-f", "-d", "-x"], toolchain_path=tc)
    _git(
        [*wt, "fetch", "-q", "--no-tags", "--", str(cp_mirror), target_sha],
        toolchain_path=tc,
        timeout_s=600,
    )
    _git([*wt, "checkout", "-q", "-f", "-B", branch_name, target_sha], toolchain_path=tc)
    _git([*wt, "reset", "-q", "--hard", target_sha], toolchain_path=tc)
    _git([*wt, "clean", "-q", "-f", "-f", "-d", "-x"], toolchain_path=tc)
    if _head(clone_path, tc) != target_sha:
        raise CloneError(f"worker clone {clone_path} HEAD is not {target_sha}")
    symbolic = _git([*wt, "symbolic-ref", "-q", "HEAD"], toolchain_path=tc, check=False)
    if symbolic.stdout.strip() != f"refs/heads/{branch_name}":
        raise CloneError(f"worker clone {clone_path} is not on branch {branch_name!r}")


def _check_message(commit_message: str) -> str:
    if not commit_message.strip():
        raise CloneError("commit message must not be empty")
    if "\x00" in commit_message:
        raise CloneError("commit message must not contain a NUL byte")
    if _CO_AUTHORED_RE.search(commit_message):
        raise CloneError("commit message must not carry a Co-Authored-By trailer")
    return commit_message


def commit_worker_changes(
    clone_path: Path,
    cp_mirror: Path,
    base_sha: str,
    branch_name: str,
    commit_message: str,
    *,
    toolchain_path: Path | None = None,
) -> str | None:
    tc = toolchain_path
    _require_sha(base_sha)
    require_branch(branch_name, tc)
    message = _check_message(commit_message)
    _assert_independent(clone_path)
    wt = _work_tree(clone_path)
    symbolic = _git([*wt, "symbolic-ref", "-q", "HEAD"], toolchain_path=tc, check=False)
    if symbolic.stdout.strip() != f"refs/heads/{branch_name}":
        raise CloneError(f"worker clone {clone_path} is not on branch {branch_name!r}")
    status = _git([*wt, "status", "--porcelain=v1", "-uall"], toolchain_path=tc)
    if not status.stdout.strip():
        return None
    _git([*wt, "add", "-A"], toolchain_path=tc)
    staged = _git(
        [*wt, "diff", "--cached", "--quiet", "HEAD", "--"], toolchain_path=tc, check=False
    )
    if staged.returncode == 0:
        return None
    same_as_base = _git(
        [*wt, "diff", "--cached", "--quiet", base_sha, "--"], toolchain_path=tc, check=False
    )
    if same_as_base.returncode == 0:
        _git([*wt, "reset", "-q"], toolchain_path=tc)
        return None
    if same_as_base.returncode != 1:
        raise CloneError(f"git diff --cached {base_sha} failed: {same_as_base.stderr.strip()}")
    _git(
        [
            *_IDENTITY,
            "-c",
            "commit.gpgsign=false",
            *wt,
            "commit",
            "-q",
            "--no-verify",
            "--no-gpg-sign",
            "--cleanup=strip",
            "-m",
            message,
        ],
        toolchain_path=tc,
    )
    head_sha = _require_sha(_head(clone_path, tc))
    _git(
        [
            _git_dir(cp_mirror),
            "fetch",
            "-q",
            "--no-tags",
            "--",
            str(clone_path),
            f"{head_sha}:refs/heads/{branch_name}",
        ],
        toolchain_path=tc,
        timeout_s=600,
    )
    imported = _git(
        [
            _git_dir(cp_mirror),
            "rev-parse",
            "--verify",
            "--end-of-options",
            f"refs/heads/{branch_name}^{{commit}}",
        ],
        toolchain_path=tc,
    ).stdout.strip()
    if imported != head_sha:
        raise CloneError(f"mirror refs/heads/{branch_name} is {imported}, expected {head_sha}")
    return head_sha


def commit_formatted_files(
    cp_mirror: Path,
    checkout: Path,
    head_sha: str,
    paths: Sequence[str],
    commit_message: str,
    *,
    toolchain_path: Path | None = None,
) -> tuple[str | None, tuple[str, ...], tuple[str, ...]]:
    tc = toolchain_path
    message = _check_message(commit_message)
    # The formatter could write to the checkout's own .git, so git never reads that one.
    git = [*_work_tree(checkout), _git_dir(cp_mirror), f"--work-tree={checkout}"]
    with tempfile.TemporaryDirectory(prefix="hstack-index-", dir=run_folder()) as scratch:
        env = {"GIT_INDEX_FILE": f"{scratch}/index"}
        _git([*git, "read-tree", _require_sha(head_sha)], env=env, toolchain_path=tc)
        diff = _git(
            [*git, "diff", "--name-status", "--no-renames", "-z"], env=env, toolchain_path=tc
        )
        created = _git(
            [*git, "ls-files", "--others", "--exclude-standard", "--directory", "-z"],
            env=env,
            toolchain_path=tc,
        )
        edits = parse_name_status(diff.stdout.encode())
        kept = tuple(edit.path for edit in edits if edit.status == "M" and edit.path in paths)
        left_out = (
            *(edit.path for edit in edits if edit.path not in kept),
            *created.stdout.split("\0")[:-1],
        )
        if not kept:
            return None, (), left_out
        _git([*git, "update-index", "--", *kept], env=env, toolchain_path=tc)
        tree = _git([*git, "write-tree"], env=env, toolchain_path=tc).stdout.strip()
    commit = [_git_dir(cp_mirror), "commit-tree", tree, "-p", head_sha, "-m", message]
    formatted = _git([*_IDENTITY, *commit], toolchain_path=tc).stdout.strip()
    return _require_sha(formatted), kept, left_out


def save_worker_edits(
    clone_path: Path,
    cp_mirror: Path,
    head_sha: str,
    commit_message: str,
    *,
    toolchain_path: Path | None = None,
) -> str | None:
    """Commit the edits of a clone in the mirror, on no branch. Give None if there are none."""
    tc = toolchain_path
    message = _check_message(commit_message)
    _require_sha(head_sha)
    with tempfile.TemporaryDirectory(prefix="hstack-index-", dir=run_folder()) as scratch:

        def git(*args: str, stdin: int | IO[bytes] = subprocess.DEVNULL) -> bytes:
            # The builder could write to the clone's own .git, so git never reads that one.
            done = _run_git(
                [
                    "-c",
                    "core.safecrlf=false",
                    *_work_tree(clone_path),
                    _git_dir(cp_mirror),
                    f"--work-tree={clone_path}",
                    *args,
                ],
                cwd=None,
                env={"GIT_INDEX_FILE": f"{scratch}/index", "LC_ALL": "C"},
                timeout_s=600,
                toolchain_path=tc,
                check=True,
                text=False,
                stdin=stdin,
            )
            stderr = done.stderr.decode(errors="replace")
            if _LEFT_OUT_RE.search(stderr):
                raise CloneError(f"git {args[0]}: {_tail(stderr)}")
            return done.stdout

        def stage(option: str, paths: Sequence[bytes]) -> None:
            listed = Path(scratch) / "paths"
            listed.write_bytes(b"".join(path + b"\0" for path in paths))
            with listed.open("rb") as stdin:
                git("update-index", option, "-z", "--stdin", stdin=stdin)

        git("read-tree", head_sha)
        # Without `dirty`, git runs `git status` in a submodule, with the config that it has there.
        edits = parse_name_status(
            git("diff", "--name-status", "--no-renames", "--ignore-submodules=dirty", "-z")
        )
        created = git("ls-files", "--others", "--exclude-standard", "-z").split(b"\0")[:-1]
        for path in created:
            if path.endswith(b"/"):
                raise CloneError(f"{os.fsdecode(path)} is a Git repository of its own")
        # Deleted files go first, because a new file or link can have the name of their folder.
        stage("--force-remove", [os.fsencode(edit.path) for edit in edits if edit.status == "D"])
        kept = [os.fsencode(edit.path) for edit in edits if edit.status != "D"]
        stage("--add", [*kept, *created])
        tree = git("write-tree").decode().strip()
        if tree == git("rev-parse", "--verify", f"{head_sha}^{{tree}}").decode().strip():
            return None
    commit = [_git_dir(cp_mirror), "commit-tree", tree, "-p", head_sha, "-m", message]
    return _require_sha(_git([*_IDENTITY, *commit], toolchain_path=tc).stdout.strip())


def has_commit(cp_mirror: Path, sha: str, *, toolchain_path: Path | None = None) -> bool:
    found = _git(
        [_git_dir(cp_mirror), "cat-file", "-e", f"{_require_sha(sha)}^{{commit}}"],
        toolchain_path=toolchain_path,
        check=False,
    )
    return found.returncode == 0


def changed_files(
    cp_mirror: Path, old_sha: str, new_sha: str, *, toolchain_path: Path | None = None
) -> tuple[DiffEntry, ...]:
    """The files that differ between two commits. A renamed file is a deleted and a new one."""
    args = ["diff-tree", "-r", "--name-status", "--no-renames", "-z"]
    diff = _git_bytes(
        [_git_dir(cp_mirror), *args, _require_sha(old_sha), _require_sha(new_sha)],
        toolchain_path=toolchain_path,
    )
    return parse_name_status(diff.stdout)


def restore_worker_edits(
    clone_path: Path,
    cp_mirror: Path,
    head_sha: str,
    saved_sha: str,
    branch_name: str,
    *,
    toolchain_path: Path | None = None,
) -> None:
    """Make a new clone at `head_sha` whose files are those of `saved_sha`, uncommitted."""
    tc = toolchain_path
    _require_sha(saved_sha)
    # A builder could write to the .git of the old clone, so nothing of it stays.
    shutil.rmtree(clone_path)
    create_worker_clone(cp_mirror, head_sha, clone_path, branch_name, toolchain_path=tc)
    git = [*_work_tree(clone_path), _git_dir(cp_mirror), f"--work-tree={clone_path}"]
    with tempfile.TemporaryDirectory(prefix="hstack-index-", dir=run_folder()) as scratch:
        env = {"GIT_INDEX_FILE": f"{scratch}/index"}
        # The index has to name the files of `head_sha`, so that git removes the deleted ones.
        _git([*git, "read-tree", head_sha], env=env, toolchain_path=tc)
        _git(
            [*git, "read-tree", "--reset", "-u", saved_sha],
            env=env,
            toolchain_path=tc,
            timeout_s=600,
        )


def lockfile_cache_key(
    cp_mirror: Path,
    base_sha: str,
    lockfiles: tuple[str, ...],
    *,
    install_commands: tuple[tuple[str, ...], ...] = (),
    cache_dirs: tuple[str, ...] = (),
    env: tuple[tuple[str, str], ...] = (),
    toolchain_path: Path | None = None,
) -> str:
    _require_sha(base_sha)
    digest = hashlib.sha256()

    def section(tag: bytes, payload: bytes) -> None:
        digest.update(tag + b"\0" + len(payload).to_bytes(8, "big") + payload)

    for lockfile in sorted(lockfiles):
        proc = _git_bytes(
            [_git_dir(cp_mirror), "cat-file", "blob", f"{base_sha}:{lockfile}"],
            toolchain_path=toolchain_path,
            check=False,
        )
        if proc.returncode != 0:
            raise CloneError(f"lockfile {lockfile!r} is missing at {base_sha}")
        section(b"lockfile_path", lockfile.encode())
        section(b"lockfile_blob", proc.stdout)
    section(b"install_commands", json.dumps([list(cmd) for cmd in install_commands]).encode())
    if cache_dirs or env:
        section(b"cache_layout", json.dumps([list(cache_dirs), list(env)]).encode())
    if toolchain_path is not None:
        section(b"toolchain_path", str(toolchain_path.resolve()).encode())
    return digest.hexdigest()


def copy_tree_cow(src: Path, dst: Path) -> None:
    if not src.is_dir() or src.is_symlink():
        raise CloneError(f"{src} is not a directory")
    _refuse_existing(dst, "copy destination")
    dst.parent.mkdir(parents=True, exist_ok=True)
    if sys.platform == "darwin":
        proc = subprocess.run(
            [_CP, "-cRP", "--", str(src), str(dst)],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            check=False,
        )
        if proc.returncode == 0:
            return
        _remove(dst)
    try:
        shutil.copytree(src, dst, symlinks=True)
    except OSError as exc:
        _remove(dst)
        raise CloneError(f"cannot copy {src} to {dst}: {exc}") from exc


def _remove(path: Path) -> None:
    if path.is_symlink() or path.is_file():
        path.unlink()
    shutil.rmtree(path, ignore_errors=True)


def _node_modules_dirs(lockfiles: tuple[str, ...]) -> tuple[PurePosixPath, ...]:
    paths = [PurePosixPath(lf) for lf in lockfiles]
    node = [p.parent / "node_modules" for p in paths if p.name in _NODE_LOCKFILES]
    return tuple(dict.fromkeys(node))


def _shallow_checkout(cp_mirror: Path, sha: str, dest: Path, toolchain: Path | None) -> None:
    _git(["init", "-q", "--", str(dest)], toolchain_path=toolchain)
    wt = _work_tree(dest)
    _git(
        [*wt, "fetch", "-q", "--depth", "1", "--no-tags", "--", str(cp_mirror), sha],
        toolchain_path=toolchain,
        timeout_s=600,
    )
    _git([*wt, "checkout", "-q", "--detach", "FETCH_HEAD"], toolchain_path=toolchain)
    _assert_independent(dest)
    if _head(dest, toolchain) != sha:
        raise CloneError(f"{dest} HEAD is not {sha}")
    count = _git([*wt, "rev-list", "--count", "HEAD"], toolchain_path=toolchain).stdout.strip()
    kind = _git([*wt, "cat-file", "-t", "HEAD"], toolchain_path=toolchain).stdout.strip()
    if count != "1" or kind != "commit":
        raise CloneError(f"{dest} is not a depth-1 clone of {sha} (count={count}, type={kind})")


def _setup_env(
    toolchain_path: Path, work: Path, npm_cache: Path, extra: tuple[tuple[str, str], ...]
) -> dict[str, str]:
    home = work / "home"
    tmp = work / "tmp"
    home.mkdir(parents=True, exist_ok=True)
    tmp.mkdir(parents=True, exist_ok=True)
    npm_cache.mkdir(parents=True, exist_ok=True)
    return expand_env(extra, home, tmp) | {
        "PATH": _path_env(toolchain_path),
        "HOME": str(home),
        "TMPDIR": str(tmp),
        "LANG": "en_US.UTF-8",
        "LC_ALL": "en_US.UTF-8",
        "CI": "1",
        "NO_COLOR": "1",
        "GIT_TERMINAL_PROMPT": "0",
        "npm_config_cache": str(npm_cache),
        "npm_config_update_notifier": "false",
        "npm_config_fund": "false",
        "npm_config_audit": "false",
    }


def _is_ready(cache_dir: Path) -> bool:
    return (cache_dir / READY_MARKER).is_file() and not cache_dir.is_symlink()


def _promote(staging: Path, cache_dir: Path) -> None:
    with (cache_dir.parent / PROMOTE_LOCK).open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if _is_ready(cache_dir):
            return
        if cache_dir.exists() or cache_dir.is_symlink():
            cache_dir.rename(staging.with_name("stale"))
        try:
            staging.rename(cache_dir)
        except OSError as exc:
            raise CloneError(f"cannot promote deps cache {cache_dir}: {exc}") from exc


def ensure_base_deps_cache(
    cp_mirror: Path,
    base_sha: str,
    setup: SetupConfig,
    toolchain_path: Path,
    timeout_s: int = 600,
) -> Path | None:
    if not setup.install_commands:
        return None
    if not setup.lockfiles:
        raise CloneError("setup.install_commands requires at least one lockfile")
    key = lockfile_cache_key(
        cp_mirror,
        base_sha,
        setup.lockfiles,
        install_commands=setup.install_commands,
        cache_dirs=setup.cache_dirs,
        env=setup.env,
        toolchain_path=toolchain_path,
    )
    root = setup.deps_cache_dir
    cache_dir = root / key
    if _is_ready(cache_dir):
        return cache_dir
    root.mkdir(parents=True, exist_ok=True)
    with recorded_folder(root, ".work-") as work:
        checkout = work / "src"
        staging = work / "staging"
        _shallow_checkout(cp_mirror, base_sha, checkout, toolchain_path)
        env = _setup_env(toolchain_path, work, root / NPM_CACHE_DIRNAME, setup.env)
        for command in setup.install_commands:
            done = run_process_group(command, checkout, env, timeout_s)
            if done.exit_code != 0:
                state = "timed out" if done.timed_out else f"exit {done.exit_code}"
                output = (done.stdout + done.stderr).decode("utf-8", errors="replace")
                raise CloneError(
                    f"setup command {' '.join(command)!r} {state} on {base_sha}: {_tail(output)}"
                )
        staging.mkdir()
        for rel in _node_modules_dirs(setup.lockfiles):
            src = checkout / rel
            if not src.is_dir():
                raise CloneError(f"install_commands produced no {rel}")
            copy_tree_cow(src, staging / rel)
        for name in setup.cache_dirs:
            src = Path(env["HOME"]) / name
            if not src.is_dir() or src.is_symlink():
                raise CloneError(f"install_commands produced no $HOME/{name}")
            (staging / CACHED_HOME_DIRNAME).mkdir(exist_ok=True)
            src.rename(staging / CACHED_HOME_DIRNAME / name)
        (staging / READY_MARKER).write_text(
            json.dumps({"key": key, "base_sha": base_sha}) + "\n", encoding="utf-8"
        )
        _promote(staging, cache_dir)
    return cache_dir


def create_tier1_checkout(
    cp_mirror: Path,
    sha: str,
    dest_dir: Path,
    cached_deps_dir: Path | None,
    lockfiles: tuple[str, ...],
    *,
    toolchain_path: Path | None = None,
) -> Path:
    _require_sha(sha)
    _absolute(dest_dir, "dest_dir")
    _refuse_existing(dest_dir, "Tier-1 checkout")
    copies: list[tuple[Path, PurePosixPath]] = []
    if cached_deps_dir is not None:
        if not _is_ready(cached_deps_dir):
            raise CloneError(f"deps cache {cached_deps_dir} has no {READY_MARKER} marker")
        for rel in _node_modules_dirs(lockfiles):
            src = cached_deps_dir / rel
            if not src.is_dir() or src.is_symlink():
                raise CloneError(f"deps cache {cached_deps_dir} has no {rel}")
            copies.append((src, rel))
    dest_dir.parent.mkdir(parents=True, exist_ok=True)
    try:
        _shallow_checkout(cp_mirror, sha, dest_dir, toolchain_path)
        for src, rel in copies:
            dst = dest_dir / rel
            if dst.is_symlink() or dst.is_file():
                raise CloneError(f"{dst} exists in the checkout and is not a directory")
            if dst.is_dir():
                with contextlib.suppress(OSError):
                    dst.rmdir()
                if dst.exists():
                    raise CloneError(f"{dst} already exists in the checkout and is not empty")
            copy_tree_cow(src, dst)
    except BaseException:
        shutil.rmtree(dest_dir, ignore_errors=True)
        raise
    return dest_dir


def apply_patch(checkout: Path, patch: Path, *, toolchain_path: Path | None = None) -> bool:
    """Apply a patch to a checkout in which nothing has run yet. Say whether it applied."""
    # With --index, git also tracks the files that the patch adds, as it does in a commit.
    applied = _git(
        [*_work_tree(checkout), "apply", "--index", "--", str(patch)],
        toolchain_path=toolchain_path,
        check=False,
    )
    return applied.returncode == 0


def copy_cache_dirs(cached_deps_dir: Path | None, cache_dirs: tuple[str, ...], home: Path) -> None:
    if not cache_dirs:
        return
    if cached_deps_dir is None or not _is_ready(cached_deps_dir):
        raise CloneError(f"cache_dirs need a deps cache with a {READY_MARKER} marker")
    for name in cache_dirs:
        copy_tree_cow(cached_deps_dir / CACHED_HOME_DIRNAME / name, home / name)
