import hashlib
import os
import shutil
import subprocess
import sys
from collections.abc import Iterator
from dataclasses import dataclass, replace
from pathlib import Path

import pytest
from rig import auth_probe

from factory import clone
from factory.clone import (
    CP_AUTHOR_EMAIL,
    CP_AUTHOR_NAME,
    READY_MARKER,
    CloneError,
    commit_worker_changes,
    copy_cache_dirs,
    copy_tree_cow,
    cp_mirror_path,
    create_tier1_checkout,
    create_worker_clone,
    ensure_base_deps_cache,
    fetch_base_sha,
    lockfile_cache_key,
    push_branch,
    read_origin_url,
    remote_branch_sha,
    reset_worker_clone,
    sync_mirror_branch,
)
from factory.scratch import run_scratch
from factory.types import (
    BudgetsConfig,
    DriversConfig,
    RepoConfig,
    SetupConfig,
    VerificationConfig,
)

HOOKS = (
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "post-checkout",
    "post-merge",
    "pre-receive",
    "update",
    "post-receive",
    "reference-transaction",
    "post-index-change",
)
LOCKFILES = ("package-lock.json", "stack/package-lock.json")
INSTALLS = (("npm", "ci", "--prefer-offline"), ("npm", "ci", "--prefix", "stack"))
BRANCH = "hstack/run-1"


def _env() -> dict[str, str]:
    return {
        "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
        "HOME": os.environ.get("HOME", "/"),
        "GIT_CONFIG_GLOBAL": "/dev/null",
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_AUTHOR_NAME": "Owner",
        "GIT_AUTHOR_EMAIL": "owner@example.invalid",
        "GIT_COMMITTER_NAME": "Owner",
        "GIT_COMMITTER_EMAIL": "owner@example.invalid",
        "GIT_TERMINAL_PROMPT": "0",
    }


def git(cwd: Path, *args: str, lockout: bool = True) -> str:
    prefix = ["-c", "core.hooksPath=/dev/null"] if lockout else []
    proc = subprocess.run(
        ["git", *prefix, *args],
        cwd=cwd,
        env=_env(),
        capture_output=True,
        text=True,
        check=True,
        stdin=subprocess.DEVNULL,
    )
    return proc.stdout.strip()


def write(root: Path, rel: str, text: str) -> None:
    target = root / rel
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text, encoding="utf-8")


def commit_all(repo: Path, message: str) -> str:
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--no-verify", "-m", message)
    return git(repo, "rev-parse", "HEAD")


def plant_hooks(git_dir: Path, canary: Path) -> None:
    hooks = git_dir / "hooks"
    hooks.mkdir(parents=True, exist_ok=True)
    for name in HOOKS:
        hook = hooks / name
        hook.write_text(f'#!/bin/sh\necho "{git_dir} {name}" >> "{canary}"\nexit 0\n')
        hook.chmod(0o755)


def tree_digest(root: Path) -> dict[str, str]:
    out: dict[str, str] = {}
    for path in sorted(root.rglob("*")):
        rel = path.relative_to(root).as_posix()
        if path.is_symlink():
            out[rel] = f"link:{os.readlink(path)}"
        elif path.is_file():
            out[rel] = hashlib.sha256(path.read_bytes()).hexdigest()
        else:
            out[rel] = "dir"
    return out


@dataclass
class World:
    tmp: Path
    origin: Path
    upstream: Path
    owner: Path
    home: Path
    toolchain: Path
    counter: Path
    fail_flag: Path
    cfg: RepoConfig

    def push_upstream(self, rel: str, text: str, message: str) -> str:
        write(self.upstream, rel, text)
        sha = commit_all(self.upstream, message)
        # A fetch into origin, not a push: receive-pack would run origin's own server hooks.
        git(self.origin, "fetch", "-q", str(self.upstream), "+HEAD:refs/heads/main")
        return sha

    def installs(self) -> list[str]:
        return self.counter.read_text().splitlines() if self.counter.exists() else []


FAKE_NPM = """#!/bin/sh
set -eu
if [ -e "{fail}" ]; then echo "npm boom" >&2; exit 3; fi
prefix=.
while [ $# -gt 0 ]; do
  case "$1" in --prefix) prefix="$2"; shift 2 ;; *) shift ;; esac
done
echo "ci $prefix" >> "{counter}"
if [ -e "{counter}.winner" ]; then
  w=$(cat "{counter}.winner"); rm "{counter}.winner"
  mkdir -p "$w/node_modules" "$w/stack/node_modules"
  echo winner > "$w/node_modules/winner.txt"
  echo '{{}}' > "$w/.ready"
fi
env > "{counter}.env.$(echo "$prefix" | tr / _)"
nm="$prefix/node_modules"
mkdir -p "$nm/pkg/lib" "$nm/.bin"
cp VERSION "$nm/pkg/version.txt"
printf 'module.exports = 1;\\n' > "$nm/pkg/lib/index.js"
ln -s ../pkg/lib/index.js "$nm/.bin/tool"
"""


@pytest.fixture
def world(tmp_path: Path) -> Iterator[World]:
    tmp = tmp_path.resolve()
    origin = tmp / "origin.git"
    git(tmp, "init", "-q", "--bare", "-b", "main", str(origin))
    upstream = tmp / "upstream"
    git(tmp, "init", "-q", "-b", "main", str(upstream))
    git(upstream, "remote", "add", "origin", str(origin))
    write(upstream, ".gitignore", ".env\nnode_modules/\n*.local\n")
    write(upstream, "VERSION", "v1\n")
    write(upstream, "src/app.ts", "export const a = 1;\n")
    write(upstream, "package-lock.json", '{"lockfileVersion": 3, "root": 1}\n')
    write(upstream, "stack/package.json", '{"name": "stack"}\n')
    write(upstream, "stack/package-lock.json", '{"lockfileVersion": 3, "stack": 1}\n')
    commit_all(upstream, "base")
    git(upstream, "push", "-q", "origin", "HEAD:main")
    owner = tmp / "owner"
    git(tmp, "clone", "-q", str(origin), str(owner))
    write(owner, ".env", "TYPESAFE_API_KEY=secret\n")
    (owner / ".env").chmod(0o600)
    write(owner, "untracked.txt", "owner scratch\n")
    write(owner, "notes.local", "ignored scratch\n")
    toolchain = tmp / "toolchain"
    toolchain.mkdir()
    counter = tmp / "npm-calls.log"
    fail_flag = tmp / "npm-should-fail"
    npm = toolchain / "npm"
    npm.write_text(FAKE_NPM.format(fail=fail_flag, counter=counter))
    npm.chmod(0o755)
    home = tmp / "hstack-home"
    cfg = RepoConfig(
        repo_id="demo-repo",
        repo_path=owner,
        default_base_branch="main",
        forge_account="someone",
        toolchain_path=toolchain,
        drivers=DriversConfig("claude", "claude-opus-5-5", "high", "agy", "gemini-4-neon", "high"),
        budgets=BudgetsConfig(2, 30, 5.0, 600),
        setup=SetupConfig(
            deps_cache_dir=home / "deps-cache" / "demo-repo",
            lockfiles=LOCKFILES,
            install_commands=INSTALLS,
        ),
        verification=VerificationConfig((("npm", "test"),), (), (), (), ()),
        trusted_authors=("someone",),
    )
    with run_scratch(home, "run-1"):
        yield World(tmp, origin, upstream, owner, home, toolchain, counter, fail_flag, cfg)


def owner_snapshot(world: World) -> dict[str, str]:
    return tree_digest(world.owner)


def test_cp_mirror_path_lives_under_hstack_home(tmp_path: Path) -> None:
    assert cp_mirror_path("demo-repo", tmp_path) == tmp_path / "mirrors" / "demo-repo.git"
    with pytest.raises(CloneError):
        cp_mirror_path("../evil", tmp_path)


def test_read_origin_url(world: World, tmp_path: Path) -> None:
    assert read_origin_url(world.owner) == str(world.origin)
    lonely = tmp_path / "lonely"
    git(tmp_path, "init", "-q", str(lonely))
    with pytest.raises(CloneError, match=r"no remote\.origin\.url"):
        read_origin_url(lonely)


def test_fetch_base_sha_uses_origin_not_stale_local_branch(world: World) -> None:
    stale_tracking = git(world.owner, "rev-parse", "refs/remotes/origin/main")
    write(world.owner, "src/app.ts", "export const a = 'owner local divergence';\n")
    local_only = commit_all(world.owner, "owner local commit")
    origin_tip = world.push_upstream("VERSION", "v2\n", "origin moves ahead")
    before = owner_snapshot(world)

    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)

    assert base_sha == origin_tip
    assert base_sha not in (local_only, stale_tracking)
    assert mirror == world.home / "mirrors" / "demo-repo.git"
    assert git(mirror, "rev-parse", "--is-bare-repository") == "true"
    assert not (mirror / ".git").exists()
    assert git(mirror, "config", "--get", "remote.origin.url") == str(world.origin)
    assert git(mirror, "rev-parse", "refs/remotes/origin/main") == origin_tip
    assert owner_snapshot(world) == before
    assert git(world.owner, "rev-parse", "HEAD") == local_only
    assert git(world.owner, "rev-parse", "refs/remotes/origin/main") == stale_tracking

    newer = world.push_upstream("VERSION", "v3\n", "origin moves again")
    again_mirror, again_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    assert (again_mirror, again_sha) == (mirror, newer)
    assert owner_snapshot(world) == before


def test_fetch_base_sha_with_forge_token_keeps_token_out_of_the_mirror(world: World) -> None:
    mirror, base_sha = fetch_base_sha(
        world.cfg, "main", hstack_home=world.home, forge_token="ghp_sekrit_value"
    )
    assert base_sha == git(world.upstream, "rev-parse", "HEAD")
    for path in mirror.rglob("*"):
        if path.is_file():
            assert b"ghp_sekrit_value" not in path.read_bytes()


def test_fetch_base_sha_rejects_missing_and_invalid_branches(world: World) -> None:
    with pytest.raises(CloneError):
        fetch_base_sha(world.cfg, "no-such-branch", hstack_home=world.home)
    for bad in ("-upload-pack=x", "bad..name", "bad name"):
        with pytest.raises(CloneError, match="invalid branch"):
            fetch_base_sha(world.cfg, bad, hstack_home=world.home)


def test_fetch_base_sha_refuses_a_non_bare_mirror_path(world: World) -> None:
    squatter = cp_mirror_path("demo-repo", world.home)
    squatter.mkdir(parents=True)
    (squatter / "README").write_text("not a repo\n")
    with pytest.raises(CloneError, match="not a bare git repository"):
        fetch_base_sha(world.cfg, "main", hstack_home=world.home)


def test_create_worker_clone_is_independent_and_carries_no_owner_files(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-1"

    assert create_worker_clone(mirror, base_sha, clone_path, BRANCH) == clone_path

    assert (clone_path / ".git").is_dir()
    assert not (clone_path / ".git").is_symlink()
    assert git(clone_path, "rev-parse", "--git-common-dir") == ".git"
    assert git(clone_path, "remote") == ""
    assert git(clone_path, "rev-parse", "HEAD") == base_sha
    assert git(clone_path, "symbolic-ref", "HEAD") == f"refs/heads/{BRANCH}"
    assert not (clone_path / ".env").exists()
    assert not (clone_path / "untracked.txt").exists()
    assert not (clone_path / "notes.local").exists()
    assert (clone_path / "src" / "app.ts").is_file()
    assert git(clone_path, "status", "--porcelain=v1", "-uall") == ""
    assert not any(path.is_symlink() for path in clone_path.rglob("*"))

    with pytest.raises(CloneError, match="already exists"):
        create_worker_clone(mirror, base_sha, clone_path, BRANCH)


def test_create_worker_clone_rejects_bad_inputs(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    work = world.home / "work"
    with pytest.raises(CloneError, match="invalid branch"):
        create_worker_clone(mirror, base_sha, work / "a", "-b")
    with pytest.raises(CloneError, match="hex commit sha"):
        create_worker_clone(mirror, "HEAD", work / "b", BRANCH)
    with pytest.raises(CloneError, match="absolute"):
        create_worker_clone(mirror, base_sha, Path("relative/clone"), BRANCH)


def test_planted_hooks_never_run(world: World) -> None:
    canary = world.tmp / "hook-canary.log"
    plant_hooks(world.origin, canary)
    plant_hooks(world.owner / ".git", canary)
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    plant_hooks(mirror, canary)
    newer = world.push_upstream("VERSION", "v2\n", "origin moves")
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    assert base_sha == newer

    clone_path = world.home / "work" / "run-hooks"
    create_worker_clone(mirror, base_sha, clone_path, BRANCH)
    plant_hooks(clone_path / ".git", canary)
    write(clone_path, "src/app.ts", "export const a = 2;\n")
    head_sha = commit_worker_changes(clone_path, mirror, base_sha, BRANCH, "feat: change a")
    assert head_sha is not None
    tier1 = create_tier1_checkout(mirror, head_sha, world.tmp / "t1", None, LOCKFILES)
    assert git(tier1, "rev-parse", "HEAD") == head_sha
    assert not canary.exists()

    git(clone_path, "commit", "-q", "--allow-empty", "-m", "control", lockout=False)
    assert "pre-commit" in canary.read_text()


def test_commit_worker_changes_returns_none_without_changes(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-none"
    create_worker_clone(mirror, base_sha, clone_path, BRANCH)

    assert commit_worker_changes(clone_path, mirror, base_sha, BRANCH, "feat: nothing") is None
    write(clone_path, ".env", "LEAK=1\n")
    write(clone_path, "node_modules/x/index.js", "1\n")
    assert commit_worker_changes(clone_path, mirror, base_sha, BRANCH, "feat: nothing") is None

    assert git(clone_path, "rev-parse", "HEAD") == base_sha
    assert git(mirror, "for-each-ref", "refs/heads/") == ""


def test_commit_worker_changes_commits_as_control_plane_and_imports(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-2"
    create_worker_clone(mirror, base_sha, clone_path, BRANCH)
    write(clone_path, "src/app.ts", "export const a = 2;\n")
    write(clone_path, "src/new/b.ts", "export const b = 1;\n")
    (clone_path / "VERSION").unlink()

    head_sha = commit_worker_changes(clone_path, mirror, base_sha, BRANCH, "feat: edit a\n\nBody.")

    assert head_sha is not None
    assert head_sha == git(clone_path, "rev-parse", "HEAD")
    assert git(clone_path, "rev-parse", "HEAD^") == base_sha
    fmt = "%an|%ae|%cn|%ce"
    expected = f"{CP_AUTHOR_NAME}|{CP_AUTHOR_EMAIL}|{CP_AUTHOR_NAME}|{CP_AUTHOR_EMAIL}"
    assert git(clone_path, "log", "-1", f"--format={fmt}") == expected
    message = git(clone_path, "log", "-1", "--format=%B")
    assert message == "feat: edit a\n\nBody."
    assert "co-authored-by" not in message.lower()
    assert git(clone_path, "log", "-1", "--format=%(trailers)") == ""
    assert git(mirror, "rev-parse", f"refs/heads/{BRANCH}") == head_sha
    changed = git(mirror, "diff", "--name-status", base_sha, head_sha).splitlines()
    assert sorted(changed) == ["A\tsrc/new/b.ts", "D\tVERSION", "M\tsrc/app.ts"]
    assert git(clone_path, "status", "--porcelain=v1", "-uall") == ""

    write(clone_path, "src/app.ts", "export const a = 3;\n")
    second = commit_worker_changes(clone_path, mirror, base_sha, BRANCH, "fix: round two")
    assert second is not None
    assert git(mirror, "rev-parse", f"refs/heads/{BRANCH}") == second
    assert git(mirror, "rev-parse", f"{second}^") == head_sha


@pytest.mark.parametrize(
    "message",
    [
        "feat: x\n\nCo-Authored-By: Claude <noreply@anthropic.com>",
        "feat: x\n\nco-authored-by: someone <a@b.c>",
        "feat: x\n\n  Co-authored-by : spaced <a@b.c>",
        "",
        "   \n",
    ],
)
def test_commit_worker_changes_rejects_bad_messages(world: World, message: str) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-msg"
    create_worker_clone(mirror, base_sha, clone_path, BRANCH)
    write(clone_path, "src/app.ts", "export const a = 9;\n")

    with pytest.raises(CloneError):
        commit_worker_changes(clone_path, mirror, base_sha, BRANCH, message)

    assert git(clone_path, "rev-parse", "HEAD") == base_sha
    assert git(mirror, "for-each-ref", "refs/heads/") == ""


def test_commit_worker_changes_refuses_a_clone_off_its_branch(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-off"
    create_worker_clone(mirror, base_sha, clone_path, BRANCH)
    git(clone_path, "checkout", "-q", "-b", "elsewhere")
    write(clone_path, "src/app.ts", "export const a = 4;\n")
    with pytest.raises(CloneError, match="not on branch"):
        commit_worker_changes(clone_path, mirror, base_sha, BRANCH, "feat: x")


def test_lockfile_cache_key_is_deterministic_and_content_addressed(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    key = lockfile_cache_key(mirror, base_sha, LOCKFILES)
    assert key == lockfile_cache_key(mirror, base_sha, tuple(reversed(LOCKFILES)))
    assert len(key) == 64
    assert key != lockfile_cache_key(mirror, base_sha, LOCKFILES, install_commands=INSTALLS)

    same_lock = world.push_upstream("src/app.ts", "export const a = 5;\n", "code only")
    _, same_base = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    assert same_base == same_lock
    assert lockfile_cache_key(mirror, same_base, LOCKFILES) == key

    world.push_upstream("stack/package-lock.json", '{"lockfileVersion": 3, "x": 2}\n', "bump")
    _, bumped = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    assert lockfile_cache_key(mirror, bumped, LOCKFILES) != key

    with pytest.raises(CloneError, match="missing"):
        lockfile_cache_key(mirror, base_sha, ("nested/package-lock.json",))


def test_deps_cache_installs_once_per_lockfile_hash(
    world: World, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("GH_TOKEN", "ambient-gh-token")
    monkeypatch.setenv("ANTHROPIC_API_KEY", "ambient-anthropic-key")
    setup = world.cfg.setup
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)

    cache_dir = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)

    assert cache_dir is not None
    assert cache_dir.parent == setup.deps_cache_dir
    assert (cache_dir / READY_MARKER).is_file()
    assert world.installs() == ["ci .", "ci stack"]
    for rel in ("node_modules", "stack/node_modules"):
        assert (cache_dir / rel / "pkg" / "version.txt").read_text() == "v1\n"
        assert os.readlink(cache_dir / rel / ".bin" / "tool") == "../pkg/lib/index.js"
    assert not (cache_dir / "src").exists()
    assert not (cache_dir / "VERSION").exists()
    leftovers = [p.name for p in setup.deps_cache_dir.iterdir() if p.name.startswith(".")]
    assert leftovers == [clone.PROMOTE_LOCK]

    env_log = Path(f"{world.counter}.env..").read_text()
    env = dict(line.split("=", 1) for line in env_log.splitlines() if "=" in line)
    assert env["PATH"].split(":")[0] == str(world.toolchain)
    assert env["npm_config_cache"] == str(setup.deps_cache_dir / "_npm-cache")
    assert env["HOME"] != os.environ["HOME"]
    assert not Path(env["HOME"]).exists()
    assert "GH_TOKEN" not in env
    assert "ANTHROPIC_API_KEY" not in env
    assert "ambient" not in env_log

    again = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)
    assert again == cache_dir
    assert world.installs() == ["ci .", "ci stack"]

    code_only = world.push_upstream("VERSION", "v2\n", "code only")
    _, base2 = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    assert base2 == code_only
    assert ensure_base_deps_cache(mirror, base2, setup, world.toolchain) == cache_dir
    assert len(world.installs()) == 2

    world.push_upstream("package-lock.json", '{"lockfileVersion": 3, "root": 2}\n', "bump")
    _, base3 = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    bumped = ensure_base_deps_cache(mirror, base3, setup, world.toolchain)
    assert bumped is not None
    assert bumped != cache_dir
    assert len(world.installs()) == 4


def test_deps_cache_without_ready_marker_is_rebuilt(world: World) -> None:
    setup = world.cfg.setup
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    key = lockfile_cache_key(
        mirror, base_sha, LOCKFILES, install_commands=INSTALLS, toolchain_path=world.toolchain
    )
    partial = setup.deps_cache_dir / key
    write(partial, "node_modules/half-installed/index.js", "partial\n")

    cache_dir = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)

    assert cache_dir == partial
    assert (partial / READY_MARKER).is_file()
    assert not (partial / "node_modules" / "half-installed").exists()
    assert (partial / "node_modules" / "pkg" / "version.txt").is_file()
    assert world.installs() == ["ci .", "ci stack"]


def test_deps_cache_failed_install_leaves_no_cache(world: World) -> None:
    setup = world.cfg.setup
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    world.fail_flag.write_text("1")

    with pytest.raises(CloneError, match="npm boom"):
        ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)

    assert [p.name for p in setup.deps_cache_dir.iterdir()] == ["_npm-cache"]


def test_deps_cache_missing_lockfile_and_no_installs(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    missing = replace(world.cfg.setup, lockfiles=("nested/package-lock.json",))
    with pytest.raises(CloneError, match="missing"):
        ensure_base_deps_cache(mirror, base_sha, missing, world.toolchain)
    no_installs = replace(world.cfg.setup, install_commands=())
    assert ensure_base_deps_cache(mirror, base_sha, no_installs, world.toolchain) is None
    assert world.installs() == []


def test_tier1_checkouts_are_depth1_and_carry_base_deps(world: World) -> None:
    setup = world.cfg.setup
    world.push_upstream("CHANGELOG", "history\n", "history")
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-t1"
    create_worker_clone(mirror, base_sha, clone_path, BRANCH)
    write(clone_path, "VERSION", "head\n")
    head_sha = commit_worker_changes(clone_path, mirror, base_sha, BRANCH, "feat: head")
    assert head_sha is not None
    cache_dir = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)
    assert cache_dir is not None

    for sha, version in ((base_sha, "v1\n"), (head_sha, "head\n")):
        dest = world.tmp / "tier1" / sha
        assert create_tier1_checkout(mirror, sha, dest, cache_dir, LOCKFILES) == dest
        assert (dest / ".git").is_dir()
        assert git(dest, "rev-parse", "HEAD") == sha
        assert git(dest, "rev-list", "--count", "HEAD") == "1"
        assert git(dest, "cat-file", "-t", "HEAD") == "commit"
        assert git(dest, "remote") == ""
        assert (dest / "VERSION").read_text() == version
        for rel in ("node_modules", "stack/node_modules"):
            assert (dest / rel / "pkg" / "version.txt").read_text() == "v1\n"
            tool = dest / rel / ".bin" / "tool"
            assert tool.is_symlink()
            assert os.readlink(tool) == "../pkg/lib/index.js"
            assert tool.resolve() == (dest / rel / "pkg" / "lib" / "index.js").resolve()
        assert git(dest, "status", "--porcelain=v1", "-uall") == ""
    assert world.installs() == ["ci .", "ci stack"]


def test_tier1_checkout_without_deps_and_refusals(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    dest = world.tmp / "t1-plain"
    create_tier1_checkout(mirror, base_sha, dest, None, LOCKFILES)
    assert not (dest / "node_modules").exists()
    with pytest.raises(CloneError, match="already exists"):
        create_tier1_checkout(mirror, base_sha, dest, None, LOCKFILES)

    unready = world.tmp / "unready-cache"
    (unready / "node_modules").mkdir(parents=True)
    with pytest.raises(CloneError, match="marker"):
        create_tier1_checkout(mirror, base_sha, world.tmp / "t1-unready", unready, LOCKFILES)

    lacking = world.tmp / "lacking-cache"
    (lacking / "node_modules").mkdir(parents=True)
    (lacking / READY_MARKER).write_text("{}\n")
    with pytest.raises(CloneError, match=r"stack/node_modules"):
        create_tier1_checkout(mirror, base_sha, world.tmp / "t1-lacking", lacking, LOCKFILES)


def _sample_tree(root: Path) -> Path:
    src = root / "src-tree"
    write(src, "pkg/lib/index.js", "module.exports = 1;\n")
    write(src, "pkg/deep/a/b.txt", "b\n")
    (src / ".bin").mkdir()
    os.symlink("../pkg/lib/index.js", src / ".bin" / "tool")
    os.symlink("/nonexistent/absolute/target", src / ".bin" / "dangling")
    return src


@pytest.mark.parametrize("mode", ["native", "cp-fails", "non-darwin"])
def test_copy_tree_cow_preserves_symlinks(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, mode: str
) -> None:
    src = _sample_tree(tmp_path)
    if mode == "cp-fails":
        monkeypatch.setattr(clone, "_CP", "/usr/bin/false")
    if mode == "non-darwin":
        monkeypatch.setattr(sys, "platform", "linux")
        monkeypatch.setattr(clone, "_CP", "/nonexistent/cp-must-not-run")
    dst = tmp_path / "out" / "node_modules"

    copy_tree_cow(src, dst)

    assert tree_digest(dst) == tree_digest(src)
    assert (dst / ".bin" / "tool").is_symlink()
    assert os.readlink(dst / ".bin" / "dangling") == "/nonexistent/absolute/target"
    with pytest.raises(CloneError, match="already exists"):
        copy_tree_cow(src, dst)


def test_commit_worker_changes_round_two_revert_makes_no_commit(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-revert"
    create_worker_clone(mirror, base_sha, clone_path, BRANCH)
    original = (clone_path / "src" / "app.ts").read_text()
    write(clone_path, "src/app.ts", "export const a = 'round one';\n")
    round_one = commit_worker_changes(clone_path, mirror, base_sha, BRANCH, "feat: round one")
    assert round_one is not None

    write(clone_path, "src/app.ts", original)
    assert commit_worker_changes(clone_path, mirror, base_sha, BRANCH, "fix: revert") is None

    assert git(clone_path, "rev-parse", "HEAD") == round_one
    assert git(mirror, "rev-parse", f"refs/heads/{BRANCH}") == round_one
    assert git(clone_path, "diff", "--cached", "--name-only") == ""


def test_deps_cache_key_follows_the_toolchain(world: World) -> None:
    setup = world.cfg.setup
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    other = world.tmp / "toolchain-node26"
    shutil.copytree(world.toolchain, other)
    keys = {
        lockfile_cache_key(mirror, base_sha, LOCKFILES, toolchain_path=path)
        for path in (world.toolchain, other)
    }
    assert len(keys) == 2

    first = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)
    second = ensure_base_deps_cache(mirror, base_sha, setup, other)
    assert first is not None and second is not None
    assert first != second
    assert len(world.installs()) == 4
    assert ensure_base_deps_cache(mirror, base_sha, setup, other) == second
    assert len(world.installs()) == 4


def test_deps_cache_rejects_install_commands_without_lockfiles(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    no_lockfiles = replace(world.cfg.setup, lockfiles=())
    with pytest.raises(CloneError, match="requires at least one lockfile"):
        ensure_base_deps_cache(mirror, base_sha, no_lockfiles, world.toolchain)
    assert world.installs() == []
    assert not no_lockfiles.deps_cache_dir.exists()


def test_deps_cache_keeps_a_ready_cache_another_run_promoted(world: World) -> None:
    setup = world.cfg.setup
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    key = lockfile_cache_key(
        mirror, base_sha, LOCKFILES, install_commands=INSTALLS, toolchain_path=world.toolchain
    )
    winner = setup.deps_cache_dir / key
    Path(f"{world.counter}.winner").write_text(str(winner))

    cache_dir = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)

    assert cache_dir == winner
    assert (winner / "node_modules" / "winner.txt").read_text() == "winner\n"
    assert not (winner / "node_modules" / "pkg").exists()
    names = {p.name for p in setup.deps_cache_dir.iterdir()}
    assert names == {key, "_npm-cache", clone.PROMOTE_LOCK}


def test_failed_worker_clone_leaves_nothing_behind(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-retry"
    with pytest.raises(CloneError):
        create_worker_clone(mirror, "0" * 40, clone_path, BRANCH)
    assert not clone_path.exists()
    assert create_worker_clone(mirror, base_sha, clone_path, BRANCH) == clone_path


def test_failed_tier1_checkout_leaves_nothing_behind(world: World) -> None:
    setup = world.cfg.setup
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    dest = world.tmp / "t1-retry"
    unready = world.tmp / "unready-cache"
    for rel in ("node_modules", "stack/node_modules"):
        (unready / rel).mkdir(parents=True)
    with pytest.raises(CloneError, match="marker"):
        create_tier1_checkout(mirror, base_sha, dest, unready, LOCKFILES)
    assert not dest.exists()

    lacking = world.tmp / "lacking-cache"
    (lacking / "node_modules").mkdir(parents=True)
    (lacking / READY_MARKER).write_text("{}\n")
    with pytest.raises(CloneError, match=r"stack/node_modules"):
        create_tier1_checkout(mirror, base_sha, dest, lacking, LOCKFILES)
    assert not dest.exists()

    with pytest.raises(CloneError):
        create_tier1_checkout(mirror, "0" * 40, dest, None, LOCKFILES)
    assert not dest.exists()

    cache_dir = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)
    assert create_tier1_checkout(mirror, base_sha, dest, cache_dir, LOCKFILES) == dest
    assert (dest / "stack" / "node_modules" / "pkg" / "version.txt").is_file()


def test_lockfiles_sharing_a_directory_share_one_node_modules(world: World) -> None:
    world.push_upstream("stack/npm-shrinkwrap.json", '{"lockfileVersion": 3}\n', "shrinkwrap")
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    lockfiles = (*LOCKFILES, "stack/npm-shrinkwrap.json")
    setup = replace(world.cfg.setup, lockfiles=lockfiles)

    cache_dir = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)
    dest = create_tier1_checkout(mirror, base_sha, world.tmp / "t1-shared", cache_dir, lockfiles)

    assert (dest / "stack" / "node_modules" / "pkg" / "version.txt").read_text() == "v1\n"


def test_a_bun_lockb_lockfile_brings_its_node_modules(world: World) -> None:
    world.push_upstream("web/bun.lockb", "binary lockfile\n", "bun lockfile")
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    lockfiles = ("web/bun.lockb",)
    setup = replace(
        world.cfg.setup, lockfiles=lockfiles, install_commands=(("npm", "ci", "--prefix", "web"),)
    )

    cache_dir = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)
    dest = create_tier1_checkout(mirror, base_sha, world.tmp / "t1-bun", cache_dir, lockfiles)

    assert (dest / "web" / "node_modules" / "pkg" / "version.txt").read_text() == "v1\n"


def _credential_fill(token: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["git", *clone._TOKEN_HELPER, "credential", "fill"],
        input="protocol=https\nhost=github.com\n\n",
        env={**_env(), "GH_TOKEN": token},
        capture_output=True,
        text=True,
        check=True,
    )


@pytest.mark.parametrize("token", [r"ghp_a\nb", "-n", r"ghp_\c tail", "%s%d", "-e x", "ghp_plain"])
def test_token_helper_returns_the_token_verbatim(token: str) -> None:
    proc = _credential_fill(token)
    assert proc.stdout == (
        f"protocol=https\nhost=github.com\nusername=x-access-token\npassword={token}\n"
    )


@pytest.mark.parametrize(
    ("protocol", "host"),
    [("https", "evil.example"), ("https", "github.com.evil.example"), ("http", "github.com")],
)
def test_token_helper_offers_nothing_to_a_host_other_than_github(protocol: str, host: str) -> None:
    proc = subprocess.run(
        ["git", *clone._TOKEN_HELPER, "credential", "fill"],
        input=f"protocol={protocol}\nhost={host}\n\n",
        env={**_env(), "GH_TOKEN": "ghp_scoped_secret"},
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode != 0
    assert "ghp_scoped_secret" not in proc.stdout + proc.stderr


def test_git_never_sends_the_forge_token_to_a_host_other_than_github(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    token = "ghp_scoped_secret"
    with auth_probe() as (url, seen):
        with pytest.raises(CloneError):
            fetch_base_sha(
                world.cfg, "main", hstack_home=world.home, forge_token=token, remote_url=url
            )
        with pytest.raises(CloneError):
            remote_branch_sha(mirror, BRANCH, url, token)
        with pytest.raises(CloneError):
            push_branch(mirror, base_sha, BRANCH, url, token)
    assert len(seen) >= 3
    assert [request for request in seen if "authorization:" in request.lower()] == []


def test_git_ignores_the_operators_netrc(world: World, monkeypatch: pytest.MonkeyPatch) -> None:
    mirror, _ = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    ambient = world.tmp / "ambient-home"
    write(ambient, ".netrc", "machine 127.0.0.1 login ambient password netrc_secret\n")
    (ambient / ".netrc").chmod(0o600)
    monkeypatch.setenv("HOME", str(ambient))
    with auth_probe() as (url, seen), pytest.raises(CloneError):
        remote_branch_sha(mirror, BRANCH, url, "ghp_scoped_secret")
    assert seen
    assert [request for request in seen if "authorization:" in request.lower()] == []


@pytest.mark.parametrize("token", ["ghp_a\nb", "ghp_a\rb", "ghp_a\x00b"])
def test_fetch_base_sha_rejects_control_characters_in_forge_token(world: World, token: str) -> None:
    with pytest.raises(CloneError, match="forge_token"):
        fetch_base_sha(world.cfg, "main", hstack_home=world.home, forge_token=token)
    assert not cp_mirror_path("demo-repo", world.home).exists()


@pytest.mark.parametrize("mode", ["native", "non-darwin"])
def test_copy_tree_cow_failure_leaves_no_partial_copy(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, mode: str
) -> None:
    if os.geteuid() == 0:
        pytest.skip("root reads mode-000 files")
    src = _sample_tree(tmp_path)
    unreadable = src / "pkg" / "zz-unreadable.js"
    unreadable.write_text("secret\n")
    unreadable.chmod(0)
    if mode == "non-darwin":
        monkeypatch.setattr(sys, "platform", "linux")
    dst = tmp_path / "out" / "node_modules"
    try:
        with pytest.raises(CloneError):
            copy_tree_cow(src, dst)
    finally:
        unreadable.chmod(0o644)
    assert not dst.exists()


def test_reset_worker_clone_wipes_dirty_and_tmp_files_and_recreates_when_missing(
    world: World,
) -> None:
    canary = world.tmp / "reset-hook-canary.log"
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-reset"

    reset_worker_clone(clone_path, mirror, base_sha, BRANCH)
    assert git(clone_path, "rev-parse", "HEAD") == base_sha
    assert git(clone_path, "symbolic-ref", "HEAD") == f"refs/heads/{BRANCH}"

    plant_hooks(clone_path / ".git", canary)
    write(clone_path, "src/app.ts", "dirty\n")
    write(clone_path, "src/app.ts.tmp.9999", "partial budget stop\n")
    write(clone_path, "notes.local", "ignored scratch\n")
    write(clone_path, "nested/extra.txt", "untracked\n")
    git(clone_path, "checkout", "-q", "-b", "stray-branch")
    commit_all(clone_path, "stray local commit")

    reset_worker_clone(clone_path, mirror, base_sha, BRANCH)
    assert git(clone_path, "rev-parse", "HEAD") == base_sha
    assert git(clone_path, "symbolic-ref", "HEAD") == f"refs/heads/{BRANCH}"
    assert git(clone_path, "status", "--porcelain=v1", "-uall") == ""
    assert not (clone_path / "src" / "app.ts.tmp.9999").exists()
    assert not (clone_path / "notes.local").exists()
    assert not (clone_path / "nested").exists()
    assert (clone_path / "src" / "app.ts").read_text() == "export const a = 1;\n"
    assert not canary.exists()

    partial_dir = world.home / "work" / "run-partial"
    partial_dir.mkdir(parents=True)
    write(partial_dir, "stray.tmp", "x\n")
    reset_worker_clone(partial_dir, mirror, base_sha, BRANCH)
    assert git(partial_dir, "rev-parse", "HEAD") == base_sha
    assert not (partial_dir / "stray.tmp").exists()


@pytest.mark.parametrize("inside_a_repository", [False, True])
@pytest.mark.parametrize("left", [["src/x"], [".git/hooks/x"], [".git/HEAD", ".git/config"]])
def test_reset_worker_clone_replaces_a_clone_that_a_stop_left_half_made(
    world: World, left: list[str], inside_a_repository: bool
) -> None:
    if inside_a_repository:
        git(world.tmp, "init", "-q", str(world.home))
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-half"
    for name in left:
        write(clone_path, name, "ref: refs/heads/main\n" if name.endswith("HEAD") else "")

    reset_worker_clone(clone_path, mirror, base_sha, BRANCH)

    assert git(clone_path, "rev-parse", "HEAD") == base_sha
    assert git(clone_path, "status", "--porcelain=v1", "-uall") == ""


def test_reset_worker_clone_uses_nothing_that_a_worker_left_in_the_old_git_folder(
    world: World,
) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    clone_path = world.home / "work" / "run-planted"
    create_worker_clone(mirror, base_sha, clone_path, BRANCH)
    git(clone_path, "remote", "add", "evil", str(world.origin))
    ran, victim = world.tmp / "filter-ran", world.tmp / "victim.txt"
    victim.write_text("keep\n", encoding="utf-8")
    write(clone_path, "src/app.ts", "dirty\n")
    git_dir = clone_path / ".git"
    with (git_dir / "config").open("a", encoding="utf-8") as config:
        for step in ("clean", "smudge"):
            config.write(f'[filter "x"]\n\t{step} = "echo {step} >> {ran}; cat"\n')
    write(git_dir, "info/attributes", "* filter=x\n")
    (git_dir / "index.lock").symlink_to(victim)

    reset_worker_clone(clone_path, mirror, base_sha, BRANCH)

    assert not ran.exists()
    assert victim.read_text() == "keep\n"
    assert git(clone_path, "remote") == ""
    assert git(clone_path, "rev-parse", "HEAD") == base_sha
    assert git(clone_path, "status", "--porcelain=v1", "-uall") == ""


def test_reset_worker_clone_refuses_a_symlink_and_a_folder_it_cannot_delete(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    outside = world.tmp / "outside"
    write(outside, "keep.txt", "keep\n")
    link = world.home / "work" / "link"
    link.parent.mkdir(parents=True, exist_ok=True)
    link.symlink_to(outside, target_is_directory=True)
    with pytest.raises(CloneError, match="symlink"):
        reset_worker_clone(link, mirror, base_sha, BRANCH)
    assert (outside / "keep.txt").read_text() == "keep\n"

    clone_path = world.home / "work" / "run-locked"
    write(clone_path, "locked/x", "x\n")
    (clone_path / "locked").chmod(0)
    try:
        with pytest.raises(CloneError, match="cannot delete the old worker clone"):
            reset_worker_clone(clone_path, mirror, base_sha, BRANCH)
    finally:
        (clone_path / "locked").chmod(0o755)


def test_remote_branch_sha_and_sync_mirror_branch(world: World) -> None:
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    token = "gho_RemoteBranchToken0123456789"
    assert remote_branch_sha(mirror, BRANCH, str(world.origin), token) is None

    clone_path = world.home / "work" / "run-ls"
    create_worker_clone(mirror, base_sha, clone_path, BRANCH)
    write(clone_path, "src/app.ts", "export const a = 2;\n")
    head_sha = commit_worker_changes(clone_path, mirror, base_sha, BRANCH, "feat: push me")
    assert head_sha is not None
    push_branch(mirror, head_sha, BRANCH, str(world.origin), token)
    assert remote_branch_sha(mirror, BRANCH, str(world.origin), token) == head_sha

    sync_mirror_branch(mirror, BRANCH, base_sha)
    assert git(mirror, "rev-parse", f"refs/heads/{BRANCH}") == base_sha
    sync_mirror_branch(mirror, BRANCH, None)
    assert git(mirror, "for-each-ref", f"refs/heads/{BRANCH}") == ""


def test_remote_branch_sha_scrubs_token_before_truncation(world: World) -> None:
    mirror, _ = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    opaque = "opaque_ls_remote_secret_9876543210"
    fake_git = world.toolchain / "git"
    fake_git.write_text(
        f"#!{sys.executable} -I\n"
        "import os, sys\n"
        "if 'ls-remote' in sys.argv[1:]:\n"
        "    tok = os.environ['GH_TOKEN']\n"
        "    sys.stderr.write('x' * 3000 + ' ' + tok + ' ' + 'y' * 1980)\n"
        "    sys.exit(1)\n"
        f"os.execv({shutil.which('git')!r}, [{shutil.which('git')!r}, *sys.argv[1:]])\n",
        encoding="utf-8",
    )
    fake_git.chmod(0o755)
    with pytest.raises(CloneError) as caught:
        remote_branch_sha(
            mirror, BRANCH, str(world.origin), opaque, toolchain_path=world.toolchain
        )
    assert opaque[-15:] not in str(caught.value)
    assert "[REDACTED]" in str(caught.value)


GRADLE_FILES = ("build.gradle.kts", "gradle/libs.versions.toml")
TOOL_CACHE_SETUP = (
    "/bin/sh",
    "-c",
    'mkdir -p "$TOOL_HOME/caches" && cp VERSION "$TOOL_HOME/caches/version.txt"'
    ' && echo "$TOOL_OPTS" > "$TOOL_HOME/opts.txt"',
)


def _tool_cache_setup(world: World) -> SetupConfig:
    world.push_upstream("build.gradle.kts", "plugins {}\n", "build script")
    world.push_upstream("gradle/libs.versions.toml", "[versions]\nkotlin = '2.0'\n", "catalog")
    return replace(
        world.cfg.setup,
        lockfiles=GRADLE_FILES,
        install_commands=(TOOL_CACHE_SETUP,),
        cache_dirs=(".toolhome",),
        env=(("TOOL_HOME", "{home}/.toolhome"), ("TOOL_OPTS", "-Duser.home={home} -Dtmp={tmp}")),
    )


def test_cache_dirs_are_filled_by_setup_keyed_and_copied_into_a_tier1_home(
    world: World, tmp_path: Path
) -> None:
    setup = _tool_cache_setup(world)
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)

    cache_dir = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)

    assert cache_dir is not None
    assert (cache_dir / READY_MARKER).is_file()
    assert not list(cache_dir.rglob("node_modules"))
    home = tmp_path / "tier1-tmp" / "home"
    copy_cache_dirs(cache_dir, setup.cache_dirs, home)
    assert (home / ".toolhome" / "caches" / "version.txt").read_text() == "v1\n"
    opts = (home / ".toolhome" / "opts.txt").read_text().split()
    setup_home = Path(opts[0].removeprefix("-Duser.home="))
    assert setup_home.name == "home"
    assert opts[1] == f"-Dtmp={setup_home.parent / 'tmp'}"
    assert setup_home != Path.home()
    assert not setup_home.exists()

    copy_cache_dirs(cache_dir, setup.cache_dirs, tmp_path / "second" / "home")
    assert (tmp_path / "second" / "home" / ".toolhome" / "caches" / "version.txt").is_file()
    with pytest.raises(CloneError, match="already exists"):
        copy_cache_dirs(cache_dir, setup.cache_dirs, home)


def test_cache_key_follows_every_listed_build_file_and_the_cache_layout(world: World) -> None:
    setup = _tool_cache_setup(world)
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    first = ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)
    for changed in (
        replace(setup, cache_dirs=(".toolhome", ".other")),
        replace(setup, env=(("TOOL_HOME", "{home}/.toolhome"),)),
    ):
        key = lockfile_cache_key(
            mirror,
            base_sha,
            changed.lockfiles,
            install_commands=changed.install_commands,
            cache_dirs=changed.cache_dirs,
            env=changed.env,
            toolchain_path=world.toolchain,
        )
        assert first is not None
        assert key != first.name

    world.push_upstream("gradle/libs.versions.toml", "[versions]\nkotlin = '2.1'\n", "bump")
    _, bumped_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)
    bumped = ensure_base_deps_cache(mirror, bumped_sha, setup, world.toolchain)
    assert bumped is not None
    assert bumped != first
    assert (bumped / "_home" / ".toolhome" / "caches" / "version.txt").is_file()


def test_setup_fails_closed_when_a_cache_dir_is_not_filled(world: World) -> None:
    setup = replace(_tool_cache_setup(world), cache_dirs=(".toolhome", ".missing"))
    mirror, base_sha = fetch_base_sha(world.cfg, "main", hstack_home=world.home)

    with pytest.raises(CloneError, match=r"produced no \$HOME/\.missing"):
        ensure_base_deps_cache(mirror, base_sha, setup, world.toolchain)

    assert [p.name for p in setup.deps_cache_dir.iterdir()] == ["_npm-cache"]


def test_copy_cache_dirs_needs_a_ready_cache_with_every_dir(tmp_path: Path) -> None:
    home = tmp_path / "home"
    copy_cache_dirs(None, (), home)
    with pytest.raises(CloneError, match="marker"):
        copy_cache_dirs(None, (".toolhome",), home)
    cache = tmp_path / "cache"
    (cache / "_home" / ".toolhome").mkdir(parents=True)
    with pytest.raises(CloneError, match="marker"):
        copy_cache_dirs(cache, (".toolhome",), home)
    (cache / READY_MARKER).write_text("{}\n")
    with pytest.raises(CloneError, match="not a directory"):
        copy_cache_dirs(cache, (".toolhome", ".other"), home)
