import contextlib
import http.server
import json
import os
import shutil
import subprocess
import sys
import threading
from collections.abc import Callable, Iterator
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

import pytest

from factory import sandbox as sandbox_module
from factory.clone import ensure_cp_mirror
from factory.config import resolve_repo_config
from factory.drivers import BuilderRequest, VerifierRequest
from factory.store import JsonRunStore, SqliteRunStore
from factory.types import (
    AttemptStatus,
    BuilderResult,
    DriverName,
    RepoConfig,
    UncheckedRule,
    Vendor,
    VerdictValue,
    VerifierFinding,
    VerifierResult,
)

TOKEN = "gho_RigToken0123456789abcdefXYZ"
GITHUB_URL = "https://github.com/acme/widgets.git"
PR_URL = "https://github.com/acme/widgets/pull/42"
REAL_GIT = shutil.which("git") or "/usr/bin/git"
# Python 3.13 cannot parse this depth. Python 3.14 and 3.15 can.
TOO_DEEP = '{"a":' * 50_000 + "1" + "}" * 50_000
ODD = "nul \x00byte, half \ud83d, whole \U0001f389"
KEPT = "nul \ufffdbyte, half \ufffd, whole \U0001f389"

FAKE_GH = Path(__file__).with_name("fake_gh.py")
GH_STUB = """exec '{python}' -I '{fake}' '{root}' "$@"
"""

GIT_WRAPPER = """printf '%s\\t%s\\0' "${{GH_TOKEN-unset}}" "$*" >> '{log}'
'{git}' "$@"
code=$?
case " $* " in
  *" push "*)
    if [ "$code" = 0 ] && [ -f '{root}/kill-after-push' ] \\
      && [ "$(cat '{root}/cp.pid' 2>/dev/null)" = "$PPID" ]; then
      kill -9 "$PPID"
    fi ;;
esac
exit "$code"
"""

SANDBOX_STUB = """[ "$1" = "-f" ] && [ "$3" = "--" ] || exit 99
case "$2" in */worker.sb) ;; *) git rev-parse HEAD >> '{log}' ;; esac
shift 3
exec "$@"
"""

CHECK_SH = """test -f node_modules/dep/index.txt || { echo "deps missing" >&2; exit 1; }
if grep -q BROKEN src/app.txt; then echo "src/app.txt is BROKEN" >&2; exit 1; fi
echo "check ok"
"""

REPO_TOML = """\
repo_id = "widgets"
repo_path = "{owner}"
default_base_branch = "{default_base}"
forge_account = "octo"
toolchain_path = "{toolchain}"

[drivers]
builder_driver = "{builder_driver}"
builder_model = "{builder_model}"
builder_effort = "high"
verifier_driver = "{verifier_driver}"
verifier_model = "{verifier_model}"
verifier_effort = "high"
{opt_in}
[budgets]
max_fix_rounds = 2
max_builder_turns = 30
max_builder_budget_usd = 5.0
max_worker_timeout_s = 120

[setup]
deps_cache_dir = "{home}/deps-cache/widgets"
lockfiles = ["package-lock.json"]
install_commands = [["sh", "-c", "{setup}"]]

[verification]
tier1_commands = {tier1_commands}
protected_paths = ["config/**"]
protected_existing_paths = ["tests/**"]
protected_package_json_keys = ["scripts"]
sandbox_allow = []
"""

SPEC_BODY = """
## Problem

The greeting in src/app.txt is too short.
Users expect the whole world to be greeted.

## Acceptance Criteria

- [ ] src/app.txt says hello world.
"""


def write_stub(path: Path, body: str) -> None:
    """Make `path` a command that runs `body` in sh.

    It links to one committed script, because macOS holds the first start of each new executable
    until Apple's server answers, which takes about 0.3 s on an idle Mac. The script is read-only,
    so a test that writes to `path` fails instead of changing every other stub.
    """
    stub = Path(__file__).with_name("stub.sh")
    stub.chmod(0o555)
    path.with_name(f"{path.name}.body").write_text(body, encoding="utf-8")
    path.unlink(missing_ok=True)
    path.symlink_to(stub)


def write_python_stub(path: Path, code: str) -> None:
    script = path.with_name(f"{path.name}.py")
    script.write_text(code, encoding="utf-8")
    write_stub(path, f"exec '{sys.executable}' -I '{script}' \"$@\"")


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


def git(cwd: Path, *args: str) -> str:
    proc = subprocess.run(
        [REAL_GIT, "-c", "core.hooksPath=/dev/null", *args],
        cwd=cwd,
        env=_env(),
        capture_output=True,
        text=True,
        check=True,
        stdin=subprocess.DEVNULL,
    )
    return proc.stdout.strip()


def write(root: Path, rel: str, text: str | None) -> None:
    target = root / rel
    if text is None:
        target.unlink()
        return
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text, encoding="utf-8")


def commit_all(repo: Path, message: str) -> str:
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--no-verify", "-m", message)
    return git(repo, "rev-parse", "HEAD")


@dataclass
class Forge:
    root: Path
    toolchain: Path
    plan_path: Path
    gh_log: Path
    git_log: Path

    @property
    def state_path(self) -> Path:
        return self.root / "gh-state.json"

    def plan(self, **steps: dict[str, Any]) -> None:
        current = json.loads(self.plan_path.read_text())
        current.update({key.replace("_", " "): value for key, value in steps.items()})
        self.plan_path.write_text(json.dumps({k: v for k, v in current.items() if v}))

    def set_issue(self, owner_repo: str, number: int, payload: dict[str, Any]) -> None:
        state = self._state()
        issues: dict[str, Any] = dict(state.get("issues", {}))
        issues[f"repos/{owner_repo}/issues/{number}"] = payload
        state["issues"] = issues
        self._save(state)

    def use_origin(self, origin: Path) -> None:
        self._save(self._state() | {"origin": str(origin)})

    def prs(self) -> list[dict[str, Any]]:
        prs: list[dict[str, Any]] = self._state()["prs"]
        return prs

    def set_pr(self, number: int, **fields: str) -> None:
        state = self._state()
        (pr,) = [pr for pr in state["prs"] if pr["number"] == number]
        pr.update(fields)
        self._save(state)

    def gh_calls(self) -> list[dict[str, Any]]:
        if not self.gh_log.exists():
            return []
        return [json.loads(line) for line in self.gh_log.read_text().splitlines()]

    def gh_verbs(self) -> list[str]:
        return [" ".join(call["argv"][:2]) for call in self.gh_calls()]

    def git_calls(self) -> list[tuple[str, str]]:
        if not self.git_log.exists():
            return []
        records = self.git_log.read_text().split("\0")[:-1]
        return [(token, args) for token, _, args in (record.partition("\t") for record in records)]

    def _state(self) -> dict[str, Any]:
        state: dict[str, Any] = json.loads(self.state_path.read_text())
        return state

    def _save(self, state: dict[str, Any]) -> None:
        self.state_path.write_text(json.dumps(state))


def make_forge(root: Path) -> Forge:
    toolchain = root / "toolchain"
    toolchain.mkdir(parents=True)
    forge = Forge(
        root, toolchain, root / "gh-plan.json", root / "gh-calls.jsonl", root / "git-calls.log"
    )
    forge.plan_path.write_text(json.dumps({"auth token": {"stdout": f"{TOKEN}\n"}}))
    forge._save({"origin": None, "git": REAL_GIT, "prs": []})
    stubs = {
        "gh": GH_STUB.format(python=sys.executable, fake=FAKE_GH, root=root),
        "git": GIT_WRAPPER.format(log=forge.git_log, git=REAL_GIT, root=root),
    }
    for name, text in stubs.items():
        write_stub(toolchain / name, text)
    return forge


@contextlib.contextmanager
def auth_probe() -> Iterator[tuple[str, list[str]]]:
    seen: list[str] = []

    class Probe(http.server.BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            seen.append(f"{self.requestline}\n{self.headers}")
            self.send_response(401)
            self.send_header("WWW-Authenticate", 'Basic realm="probe"')
            self.send_header("Content-Length", "0")
            self.end_headers()

        do_POST = do_GET

        def log_message(self, format: str, *args: Any) -> None:
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Probe)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{server.server_port}/acme/widgets.git", seen
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


BuilderAction = Callable[[BuilderRequest], BuilderResult]


def built(
    request: BuilderRequest,
    status: AttemptStatus = "done",
    *,
    denials: tuple[str, ...] = (),
    budget_exceeded: bool = False,
    quota_exhausted: bool = False,
) -> BuilderResult:
    request.artifact_dir.mkdir(parents=True, exist_ok=True)
    return BuilderResult(
        status=status,
        reason=f"stub builder {status}",
        cost_usd=0.5,
        turns=4,
        duration_s=1.5,
        denials=denials,
        session_id="stub-session",
        budget_exceeded=budget_exceeded,
        quota_exhausted=quota_exhausted,
        artifact_dir=request.artifact_dir,
    )


def edit(
    *changes: tuple[str, str | None],
    status: AttemptStatus = "done",
    denials: tuple[str, ...] = (),
    budget_exceeded: bool = False,
    quota_exhausted: bool = False,
) -> BuilderAction:
    def act(request: BuilderRequest) -> BuilderResult:
        for rel, text in changes:
            write(request.cwd, rel, text)
        return built(
            request,
            status,
            denials=denials,
            budget_exceeded=budget_exceeded,
            quota_exhausted=quota_exhausted,
        )

    return act


@dataclass
class StubBuilder:
    actions: list[BuilderAction]
    driver_name: DriverName = "claude"
    vendor: Vendor = "anthropic"
    requests: list[BuilderRequest] = field(default_factory=list)

    def run_builder(self, request: BuilderRequest) -> BuilderResult:
        self.requests.append(request)
        return self.actions.pop(0)(request)


def review(
    verdict: VerdictValue | None = "PASS",
    *findings: VerifierFinding,
    status: AttemptStatus = "done",
    cost_usd: float | None = None,
    unchecked: tuple[UncheckedRule, ...] = (),
) -> Callable[[VerifierRequest], VerifierResult]:
    def act(request: VerifierRequest) -> VerifierResult:
        request.artifact_dir.mkdir(parents=True, exist_ok=True)
        return VerifierResult(
            status=status,
            verdict=verdict,
            findings=findings,
            reason=f"stub verifier {status}",
            duration_s=2.5,
            denials=(),
            session_id="stub-review",
            artifact_dir=request.artifact_dir,
            cost_usd=cost_usd,
            unchecked=unchecked,
        )

    return act


@dataclass
class StubVerifier:
    actions: list[Callable[[VerifierRequest], VerifierResult]]
    driver_name: DriverName = "agy"
    vendor: Vendor = "google"
    requests: list[VerifierRequest] = field(default_factory=list)

    def run_verifier(self, request: VerifierRequest) -> VerifierResult:
        self.requests.append(request)
        return self.actions.pop(0)(request)


@dataclass
class Rig:
    tmp: Path
    origin: Path
    upstream: Path
    owner: Path
    home: Path
    forge: Forge
    setup_log: Path
    tier1_log: Path

    @property
    def store(self) -> SqliteRunStore:
        return SqliteRunStore(self.home)

    @property
    def json_store(self) -> JsonRunStore:
        return JsonRunStore(self.home)

    @property
    def mirror(self) -> Path:
        return self.home / "mirrors" / "widgets.git"

    def config(self) -> RepoConfig:
        return resolve_repo_config("widgets", self.home)

    def push_upstream(self, rel: str, text: str, message: str) -> str:
        write(self.upstream, rel, text)
        sha = commit_all(self.upstream, message)
        git(self.origin, "fetch", "-q", str(self.upstream), "+HEAD:refs/heads/main")
        return sha

    def spec(
        self,
        *,
        base_branch: str | None = "main",
        allowed: tuple[str, ...] = (),
        allowed_failing_base_commands: tuple[str, ...] = (),
        title: str = "Greet the whole world",
        source: str | None = None,
    ) -> Path:
        lines = ["---", "id: wi-1", "repo: widgets", f"title: {title}"]
        if base_branch is not None:
            lines.append(f"base_branch: {base_branch}")
        lines.append(f"allowed_protected_paths: [{', '.join(allowed)}]")
        if allowed_failing_base_commands:
            formatted = ", ".join(json.dumps(cmd) for cmd in allowed_failing_base_commands)
            lines.append(f"allowed_failing_base_commands: [{formatted}]")
        if source is not None:
            lines.append(f"source: {source}")
        path = self.tmp / "specs" / "wi-1.md"
        path.parent.mkdir(exist_ok=True)
        path.write_text("\n".join([*lines, "---", SPEC_BODY]), encoding="utf-8")
        return path

    def write_repo_config(
        self,
        default_base: str = "main",
        *,
        tier1_commands: tuple[tuple[str, ...], ...] = (("sh", "check.sh"),),
        extra_toml: str = "",
        allow_same_vendor: bool = False,
        read_only_dirs: tuple[Path, ...] = (),
        **drivers: str,
    ) -> None:
        values = {
            "builder_driver": "claude",
            "builder_model": "claude-opus-5-5",
            "verifier_driver": "agy",
            "verifier_model": "gemini-4-neon",
        } | drivers
        setup = (
            f"git rev-parse HEAD >> {self.setup_log}; mkdir -p node_modules/dep; "
            "echo ok > node_modules/dep/index.txt"
        )
        opt_in = "allow_same_vendor_verifier = true\n" if allow_same_vendor else ""
        if read_only_dirs:
            opt_in += f"read_only_dirs = {json.dumps([str(path) for path in read_only_dirs])}\n"
        text = REPO_TOML.format(
            owner=self.owner,
            toolchain=self.forge.toolchain,
            home=self.home,
            setup=setup,
            default_base=default_base,
            opt_in=opt_in,
            tier1_commands=json.dumps([list(cmd) for cmd in tier1_commands]),
            **values,
        )
        if extra_toml:
            text = f"{text}\n{extra_toml}"
        (self.home / "repos" / "widgets.toml").write_text(text, encoding="utf-8")

    def setup_shas(self) -> list[str]:
        return self.setup_log.read_text().split() if self.setup_log.exists() else []

    def tier1_shas(self) -> list[str]:
        return self.tier1_log.read_text().split() if self.tier1_log.exists() else []

    def origin_branches(self) -> dict[str, str]:
        out = git(self.origin, "for-each-ref", "--format=%(refname:short) %(objectname)")
        return dict(line.split(" ") for line in out.splitlines())


def claude_only(rig: Rig, read_only_dirs: tuple[Path, ...] = ()) -> None:
    rig.write_repo_config(
        verifier_driver="claude",
        verifier_model="claude-opus-5-6",
        allow_same_vendor=True,
        read_only_dirs=read_only_dirs,
    )


def claude_verifier(*actions: Callable[[VerifierRequest], VerifierResult]) -> StubVerifier:
    return StubVerifier(list(actions), driver_name="claude", vendor="anthropic")


def make_rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    tmp = tmp_path.resolve()
    origin = tmp / "origin.git"
    git(tmp, "init", "-q", "--bare", "-b", "main", str(origin))
    upstream = tmp / "upstream"
    git(tmp, "init", "-q", "-b", "main", str(upstream))
    files = {
        ".gitignore": "node_modules/\n",
        "src/app.txt": "hello\n",
        "check.sh": CHECK_SH,
        "package.json": '{"name": "widgets", "scripts": {"test": "sh check.sh"}}\n',
        "package-lock.json": '{"lockfileVersion": 3}\n',
        "tests/existing.test.txt": "existing\n",
        "config/settings.yml": "level: 1\n",
    }
    for rel, text in files.items():
        write(upstream, rel, text)
    commit_all(upstream, "base")
    git(origin, "fetch", "-q", str(upstream), "+HEAD:refs/heads/main")
    owner = tmp / "owner"
    git(tmp, "clone", "-q", str(origin), str(owner))
    git(owner, "remote", "set-url", "origin", GITHUB_URL)
    home = tmp / "hstack-home"
    (home / "repos").mkdir(parents=True)
    forge = make_forge(tmp / "forge")
    forge.use_origin(origin)
    rig = Rig(tmp, origin, upstream, owner, home, forge, tmp / "setup.log", tmp / "tier1.log")
    rig.write_repo_config()
    ensure_cp_mirror(rig.config(), hstack_home=home)
    git(rig.mirror, "config", f"url.{origin}.insteadOf", GITHUB_URL)
    sandbox = tmp / "sandbox-exec"
    write_stub(sandbox, SANDBOX_STUB.format(log=rig.tier1_log))
    monkeypatch.setattr(sandbox_module, "SANDBOX_EXEC", str(sandbox))
    monkeypatch.delenv("GH_TOKEN", raising=False)
    monkeypatch.delenv("GITHUB_TOKEN", raising=False)
    return rig
