import contextlib
import itertools
import json
import math
import os
import signal
import subprocess
import sys
import time
from collections.abc import Callable, Iterator
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

import pytest
from rig import KEPT, ODD, TOO_DEEP, write_python_stub

from factory import drivers as drivers_module
from factory import sandbox as sandbox_module
from factory.drivers import (
    AGY_BRIEF_LIMIT,
    DRAIN_S,
    VERDICT_SCHEMA,
    WORKER_ENV_KEYS,
    AgyBuilderDriver,
    AgyVerifierDriver,
    BuilderRequest,
    ClaudeBuilderDriver,
    ClaudeVerifierDriver,
    DriverError,
    VerifierRequest,
    agy_model_id,
    build_worker_env,
    check_agy_quota,
    kill_group,
    make_builder_driver,
    make_verifier_driver,
    reap_orphan_child,
    redact_command,
    redact_secrets,
)
from factory.types import UncheckedRule, VerifierFinding, WorkerBeat

STUB = """\
import contextlib
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

scenario = json.loads(Path({scenario!r}).read_text())
key = "usage" if sys.argv[1:2] == ["usage"] else "run"
spec = scenario.get(key, {{}})
call = {{"argv": sys.argv[1:], "stdin": sys.stdin.read(), "env": dict(os.environ)}}
call["pid"] = os.getpid()
if spec.get("probe"):
    probe = Path(spec["probe"])
    deadline = time.monotonic() + 5
    while not probe.exists() and time.monotonic() < deadline:
        time.sleep(0.01)
    call["probe"] = probe.read_text() if probe.exists() else None
if spec.get("observe"):
    root = Path(os.environ["HOME"])
    call["home"] = {{
        str(p.relative_to(root)): [
            p.lstat().st_mode & 0o777, p.read_text() if p.is_file() else None
        ]
        for p in [root, *root.rglob("*")]
    }}
with open({calls!r}, "a") as stream:
    stream.write(json.dumps(call) + "\\n")
for target, text in spec.get("writes", []):
    Path(os.path.expandvars(target)).write_text(text)
for link, target in spec.get("links", []):
    planted = Path(os.path.expandvars(link))
    if planted.is_dir():
        shutil.rmtree(planted)
    else:
        planted.unlink()
    planted.symlink_to(target)
for link, target in spec.get("hardlinks", []):
    Path(os.path.expandvars(link)).unlink()
    os.link(target, os.path.expandvars(link))
for folder in spec.get("fifos", []):
    Path(os.path.expandvars(folder)).unlink()
    os.mkfifo(os.path.expandvars(folder))
for folder, text in spec.get("fed_fifos", []):
    fifo = os.path.expandvars(folder)
    os.unlink(fifo)
    os.mkfifo(fifo)
    feed = os.open(fifo, os.O_RDWR)
    os.write(feed, text.encode())
    if os.fork() == 0:
        os.setsid()
        quiet = os.open(os.devnull, os.O_RDWR)
        for stream_fd in (0, 1, 2):
            os.dup2(quiet, stream_fd)
        deadline = time.monotonic() + 10
        while os.path.lexists(fifo) and time.monotonic() < deadline:
            time.sleep(0.05)
        os._exit(0)
    os.close(feed)
if spec.get("grandchild"):
    child = subprocess.Popen(["sleep", "30"])
    Path({grandchild!r}).write_text(str(child.pid))
sys.stdout.write(spec.get("stdout", ""))
sys.stderr.write(spec.get("stderr", ""))
sys.stdout.flush()
sys.stderr.flush()
for late in spec.get("late", []):
    sys.stdout.write(late)
    sys.stdout.flush()
    beats = Path(spec["beats"])
    enough = beats.stat().st_size + 3
    while beats.stat().st_size < enough:
        time.sleep(0.005)
time.sleep(spec.get("sleep", 0))
sys.exit(spec.get("exit", 0))
"""


SANDBOX_STUB = """\
import json
import os
import sys
from pathlib import Path

flag, profile, dash, *argv = sys.argv[1:]
if (flag, dash) != ("-f", "--"):
    sys.exit(99)
call = {{"profile": profile, "text": Path(profile).read_text(), "argv": argv}}
with open({log!r}, "a") as stream:
    stream.write(json.dumps(call) + "\\n")
os.execv(argv[0], argv)
"""
TOKEN = b'{"access_token": "seeded"}'
REFRESHED = '{"access_token": "refreshed", "expires_at": 1}'
AGY_TOKEN = Path(".gemini/antigravity-cli/antigravity-oauth-token")


@dataclass
class Sandbox:
    binary: Path
    log: Path

    def calls(self) -> list[dict[str, Any]]:
        if not self.log.exists():
            return []
        return [json.loads(line) for line in self.log.read_text().splitlines()]


@pytest.fixture(autouse=True)
def sandbox(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Sandbox:
    fake = Sandbox(tmp_path / "sandbox-exec", tmp_path / "sandbox.calls.jsonl")
    write_python_stub(fake.binary, SANDBOX_STUB.format(log=str(fake.log)))
    monkeypatch.setattr(sandbox_module, "SANDBOX_EXEC", str(fake.binary))
    return fake


@dataclass
class Stub:
    binary: Path
    scenario: Path
    calls_path: Path
    grandchild: Path

    def set(self, run: dict[str, Any] | None = None, usage: dict[str, Any] | None = None) -> None:
        self.scenario.write_text(json.dumps({"run": run or {}, "usage": usage or {}}))

    def calls(self, kind: str = "run") -> list[dict[str, Any]]:
        if not self.calls_path.exists():
            return []
        lines = self.calls_path.read_text().splitlines()
        records = [json.loads(line) for line in lines]
        return [r for r in records if (r["argv"][:1] == ["usage"]) == (kind == "usage")]


def _stub(tmp_path: Path, name: str) -> Stub:
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir(exist_ok=True)
    stub = Stub(
        binary=bin_dir / name,
        scenario=tmp_path / f"{name}.scenario.json",
        calls_path=tmp_path / f"{name}.calls.jsonl",
        grandchild=tmp_path / f"{name}.grandchild.pid",
    )
    body = STUB.format(
        scenario=str(stub.scenario), calls=str(stub.calls_path), grandchild=str(stub.grandchild)
    )
    write_python_stub(stub.binary, body)
    stub.set()
    return stub


@pytest.fixture
def claude(tmp_path: Path) -> Stub:
    return _stub(tmp_path, "claude")


@pytest.fixture
def agy(tmp_path: Path) -> Stub:
    return _stub(tmp_path, "agy")


@pytest.fixture
def home(tmp_path: Path) -> Path:
    path = tmp_path / "home"
    (path / AGY_TOKEN).parent.mkdir(parents=True)
    (path / AGY_TOKEN).write_bytes(TOKEN)
    return path


def _clone(tmp_path: Path) -> Path:
    path = tmp_path / "clone"
    path.mkdir(exist_ok=True)
    return path


def _claude_request(tmp_path: Path, **overrides: Any) -> BuilderRequest:
    fields: dict[str, Any] = {
        "brief": "---\nname: unit\n---\nfix the bug\n",
        "cwd": _clone(tmp_path),
        "model": "claude-opus-5-5",
        "effort": "high",
        "max_turns": 12,
        "max_budget_usd": 1.5,
        "timeout_s": 20,
        "artifact_dir": tmp_path / "attempt",
    }
    return BuilderRequest(**(fields | overrides))


def _agy_request(tmp_path: Path, **overrides: Any) -> VerifierRequest:
    fields: dict[str, Any] = {
        "brief": "review this diff",
        "cwd": _clone(tmp_path),
        "model": "gemini-4-neon",
        "effort": "high",
        "timeout_s": 20,
        "artifact_dir": tmp_path / "review",
    }
    return VerifierRequest(**(fields | overrides))


def _claude_json(**fields: Any) -> str:
    base: dict[str, Any] = {
        "type": "result",
        "subtype": "success",
        "is_error": False,
        "result": "done",
        "total_cost_usd": 0.42,
        "num_turns": 7,
        "session_id": "sess-1",
        "permission_denials": [],
    }
    return json.dumps(base | fields)


PLAN_ONLY = {
    "permission_mode": "request-review",
    "expanded_commands": [{"name": "plan", "type": "system"}],
}


def _agy_stream(
    result: dict[str, Any] | None, *, trailing: bool = True, init: object = PLAN_ONLY
) -> str:
    events: list[dict[str, Any]] = [
        {"event": "init", "conversation_id": "conv-9", "init": init},
        {"event": "step", "tool_name": "view_file", "state": "DONE"},
    ]
    if result is not None:
        events.append({"event": "result", "result": result})
    text = "\n".join(json.dumps(event) for event in events)
    return text + "\n" if trailing else text


def _agy_result(structured: object, **fields: Any) -> dict[str, Any]:
    return {
        "status": "SUCCESS",
        "conversation_id": "conv-9",
        "structured_output": structured,
        "denied_actions": [],
        "num_turns": 3,
    } | fields


def _usage(
    fractions: dict[str, float],
    claude_fractions: dict[str, float] | None = None,
) -> dict[str, Any]:
    buckets = [
        {"id": bucket, "remaining_fraction": value, "reset_time": "2026-12-19T00:00:00Z"}
        for bucket, value in fractions.items()
    ]
    claude_buckets = (
        [
            {"id": bucket, "remaining_fraction": value, "reset_time": "2026-12-19T00:00:00Z"}
            for bucket, value in claude_fractions.items()
        ]
        if claude_fractions is not None
        else [{"id": "x", "remaining_fraction": 0.0}]
    )
    groups = [
        {"name": "Claude and GPT models", "buckets": claude_buckets},
        {"name": "Gemini Models", "buckets": buckets},
    ]
    return {"stdout": json.dumps({"command": {"data": {"groups": groups}}})}


def _alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    stat = subprocess.run(
        ["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True, check=False
    ).stdout.strip()
    return bool(stat) and not stat.startswith("Z")


def _until(ready: Callable[[], bool], within_s: float = 20.0, step_s: float = 0.05) -> bool:
    deadline = time.monotonic() + within_s
    while time.monotonic() < deadline:
        if ready():
            return True
        time.sleep(step_s)
    return False


def _wait_dead(pid: int, within_s: float = 3.0) -> bool:
    return _until(lambda: not _alive(pid), within_s)


# What macOS and the sh of the stub add.
CHILD_ADDED = frozenset({"__CF_USER_TEXT_ENCODING", "PWD", "SHLVL", "_"})
SECRETS = {
    "GH_TOKEN": "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
    "GITHUB_TOKEN": "ghs_abcdefghijklmnopqrstuvwxyz0123456789",
    "ANTHROPIC_API_KEY": "sk-ant-api03-abcdefghijklmnop",
    "OPENAI_API_KEY": "sk-proj-abcdefghijklmnop",
    "TYPESAFE_API_KEY": "typesafe-secret-value",
    "CUSTOM_SECRET": "custom-secret-value",
}


def test_worker_env_holds_exactly_the_allowlist(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path, home: Path
) -> None:
    for key, value in SECRETS.items():
        monkeypatch.setenv(key, value)
    monkeypatch.setenv("USER", "builder")
    env = build_worker_env(tmp_path, home_dir=home)
    assert set(env) == WORKER_ENV_KEYS
    assert env == {
        "PATH": f"{home.resolve()}/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"
        ":/usr/sbin:/sbin",
        "HOME": str(home.resolve()),
        "USER": "builder",
        "TMPDIR": str(tmp_path.resolve()),
        "LANG": "en_US.UTF-8",
        "LC_ALL": "en_US.UTF-8",
        "TERM": "dumb",
        "HINDSIGHT_DISABLE_HOOKS": "1",
    }


def test_worker_env_falls_back_to_passwd_user(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path, home: Path
) -> None:
    monkeypatch.delenv("USER", raising=False)
    import pwd

    assert build_worker_env(tmp_path, home_dir=home)["USER"] == pwd.getpwuid(os.getuid()).pw_name


def test_worker_env_path_is_deduplicated_and_ordered(tmp_path: Path, home: Path) -> None:
    env = build_worker_env(
        tmp_path,
        binary_dirs=(Path("/opt/tools/bin"), Path("/usr/bin"), Path("/opt/tools/bin")),
        toolchain_path=Path("/opt/node/bin"),
        home_dir=home,
    )
    assert env["PATH"].split(":") == [
        "/opt/tools/bin",
        "/usr/bin",
        "/opt/node/bin",
        f"{home.resolve()}/.local/bin",
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ]


@pytest.mark.parametrize(
    ("binary_dirs", "toolchain"),
    [
        ((Path("/opt/a:/opt/b"),), None),
        ((), Path("/opt/node:/evil")),
        ((Path("relative/bin"),), None),
    ],
)
def test_worker_env_rejects_unsafe_path_entries(
    tmp_path: Path, home: Path, binary_dirs: tuple[Path, ...], toolchain: Path | None
) -> None:
    with pytest.raises(DriverError):
        build_worker_env(tmp_path, binary_dirs=binary_dirs, toolchain_path=toolchain, home_dir=home)


def test_claude_child_sees_no_inherited_secrets(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path, claude: Stub, home: Path
) -> None:
    for key, value in SECRETS.items():
        monkeypatch.setenv(key, value)
    claude.set(run={"stdout": _claude_json()})
    driver = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home)
    assert driver.run_builder(_claude_request(tmp_path)).status == "done"
    child_env = claude.calls()[0]["env"]
    assert set(child_env) - CHILD_ADDED == WORKER_ENV_KEYS | {"CLAUDE_CODE_TMPDIR"}
    assert child_env["HINDSIGHT_DISABLE_HOOKS"] == "1"
    assert not set(SECRETS.values()) & set(child_env.values())


def test_agy_children_see_no_inherited_secrets(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path, agy: Stub, home: Path
) -> None:
    for key, value in SECRETS.items():
        monkeypatch.setenv(key, value)
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage({"gemini-5h": 0.5}))
    assert _run_agy(tmp_path, agy, home).status == "done"
    calls = [*agy.calls("usage"), *agy.calls()]
    assert [call["argv"][0] for call in calls] == ["usage", "-p"]
    for call in calls:
        assert set(call["env"]) - CHILD_ADDED == WORKER_ENV_KEYS | {
            "AGY_CLI_DISABLE_AUTO_UPDATE"
        }
        assert not set(SECRETS.values()) & set(call["env"].values())


def test_factories_enforce_phase_one_roles() -> None:
    with pytest.raises(DriverError):
        make_builder_driver("claude", vendor="google")
    with pytest.raises(DriverError):
        make_verifier_driver("claude", vendor="google")
    with pytest.raises(DriverError):
        make_verifier_driver("codex")
    with pytest.raises(DriverError):
        make_builder_driver("codex")
    builder = make_builder_driver("claude")
    agy_builder = make_builder_driver("agy")
    agy_google_builder = make_builder_driver("agy", vendor="google")
    verifier = make_verifier_driver("agy")
    agy_anthropic_verifier = make_verifier_driver("agy", vendor="anthropic")
    claude_verifier = make_verifier_driver("claude")
    assert (builder.driver_name, builder.vendor) == ("claude", "anthropic")
    assert (agy_builder.driver_name, agy_builder.vendor) == ("agy", "anthropic")
    assert (agy_google_builder.driver_name, agy_google_builder.vendor) == ("agy", "google")
    assert (verifier.driver_name, verifier.vendor) == ("agy", "google")
    assert (agy_anthropic_verifier.driver_name, agy_anthropic_verifier.vendor) == (
        "agy",
        "anthropic",
    )
    assert (claude_verifier.driver_name, claude_verifier.vendor) == ("claude", "anthropic")
    assert builder.vendor != verifier.vendor
    assert agy_builder.vendor != verifier.vendor


def test_drivers_reject_cross_vendor_models(tmp_path: Path, claude: Stub, agy: Stub) -> None:
    with pytest.raises(DriverError):
        ClaudeBuilderDriver(binary=str(claude.binary)).run_builder(
            _claude_request(tmp_path, model="gemini-4-neon")
        )
    with pytest.raises(DriverError):
        AgyVerifierDriver(binary=str(agy.binary)).run_verifier(
            _agy_request(tmp_path, model="claude-sonnet-5")
        )
    assert claude.calls() == [] and agy.calls() == [] and agy.calls("usage") == []


@pytest.mark.parametrize(
    "overrides",
    [
        {"effort": "max"},
        {"timeout_s": 0},
        {"max_turns": 0},
        {"max_turns": True},
        {"max_budget_usd": 0.0},
        {"max_budget_usd": 0.004},
        {"max_budget_usd": float("inf")},
        {"brief": ""},
        {"brief": " \n\t"},
    ],
)
def test_builder_request_rejects_bad_limits(tmp_path: Path, overrides: dict[str, Any]) -> None:
    with pytest.raises(DriverError):
        _claude_request(tmp_path, **overrides)


@pytest.mark.parametrize("brief", ["", " \n\t"])
def test_verifier_request_rejects_an_empty_brief(tmp_path: Path, brief: str) -> None:
    with pytest.raises(DriverError):
        _agy_request(tmp_path, brief=brief)


def test_claude_argv_is_exact_and_brief_goes_on_stdin(
    tmp_path: Path, claude: Stub, home: Path
) -> None:
    request = _claude_request(tmp_path)
    claude.set(run={"stdout": _claude_json()})
    ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(request)
    call = claude.calls()[0]
    assert call["argv"] == [
        "-p",
        "--model",
        "claude-opus-5-5",
        "--effort",
        "high",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--max-turns",
        "12",
        "--max-budget-usd",
        "1.50",
        "--tools",
        "Read,Edit,Write,Glob,Grep",
        "--permission-mode",
        "acceptEdits",
        "--setting-sources",
        "project",
        "--strict-mcp-config",
        "--mcp-config",
        '{"mcpServers":{}}',
    ]
    assert call["stdin"] == request.brief
    assert all(request.brief.strip() not in arg for arg in call["argv"])


def test_claude_brief_larger_than_a_pipe_buffer_arrives_whole(
    tmp_path: Path, claude: Stub, home: Path
) -> None:
    request = _claude_request(tmp_path, brief="-" * 150_000 + "\nend\n")
    claude.set(run={"stdout": _claude_json()})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(request)
    assert result.status == "done"
    assert claude.calls()[0]["stdin"] == request.brief


@pytest.mark.parametrize(
    ("fields", "cost", "turns"),
    [
        ({"total_cost_usd": float("nan")}, None, 7),
        ({"total_cost_usd": -0.5, "num_turns": -2}, None, None),
        ({"total_cost_usd": 10**400}, None, 7),
        ({"total_cost_usd": 0, "num_turns": 0}, 0.0, 0),
    ],
)
def test_claude_invalid_cost_and_turns_are_dropped(
    tmp_path: Path,
    claude: Stub,
    home: Path,
    fields: dict[str, Any],
    cost: float | None,
    turns: int | None,
) -> None:
    claude.set(run={"stdout": _claude_json(**fields)})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert (result.status, result.cost_usd, result.turns) == ("done", cost, turns)


def test_claude_success_is_done_and_persists_artifacts(
    tmp_path: Path, claude: Stub, home: Path
) -> None:
    request = _claude_request(tmp_path)
    claude.set(run={"stdout": _claude_json(), "stderr": "warming up\n"})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(request)
    assert result.status == "done"
    assert (result.cost_usd, result.turns, result.session_id) == (0.42, 7, "sess-1")
    assert (result.budget_exceeded, result.quota_exhausted, result.denials) == (False, False, ())
    artifacts = request.artifact_dir
    assert (artifacts / "brief.md").read_text() == request.brief
    assert json.loads((artifacts / "raw.json").read_text())["session_id"] == "sess-1"
    assert (artifacts / "stderr.txt").read_text() == "warming up\n"
    saved = json.loads((artifacts / "result.json").read_text())
    assert saved["status"] == "done" and saved["artifact_dir"] == str(artifacts)
    assert not (artifacts / "claude.child").exists()


def test_claude_denials_on_clean_exit_still_return_done(
    tmp_path: Path, claude: Stub, home: Path
) -> None:
    denials = [
        {"tool_name": "Write", "tool_input": {"file_path": ".git/config"}},
        {"tool_name": "Bash", "tool_input": {"command": "git push"}},
    ]
    claude.set(run={"stdout": _claude_json(permission_denials=denials)})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert result.status == "done"
    assert result.denials == ("Write .git/config", "Bash")


@pytest.mark.parametrize(
    ("run", "status", "budget", "quota"),
    [
        (
            {"stdout": _claude_json(subtype="error_max_budget_usd", is_error=True), "exit": 1},
            "failed",
            True,
            False,
        ),
        ({"stdout": _claude_json(subtype="error_max_turns", is_error=True)}, "failed", True, False),
        (
            {
                "stdout": _claude_json(
                    subtype="success", is_error=True, api_error_status=429, result="API Error"
                ),
                "exit": 1,
            },
            "blocked",
            False,
            True,
        ),
        (
            {"stdout": _claude_json(is_error=True, result="Claude usage limit reached")},
            "blocked",
            False,
            True,
        ),
        ({"stdout": _claude_json(api_error_status=429)}, "blocked", False, True),
        (
            {
                "stdout": _claude_json(
                    is_error=True,
                    api_error="oauth_refresh_store_refused",
                    result="Failed to refresh OAuth token: can't save to the Keychain.",
                ),
                "exit": 1,
            },
            "blocked",
            False,
            False,
        ),
        (
            {"stdout": _claude_json(is_error=True, api_error="no_credential"), "exit": 1},
            "blocked",
            False,
            False,
        ),
        (
            {"stdout": _claude_json(is_error=True, api_error_status=401), "exit": 1},
            "blocked",
            False,
            False,
        ),
        (
            {
                "stdout": _claude_json(
                    is_error=True, api_error="token_revoked", api_error_status=403
                ),
                "exit": 1,
            },
            "blocked",
            False,
            False,
        ),
        (
            {
                "stdout": _claude_json(
                    is_error=True, api_error="request_forbidden", api_error_status=403
                ),
                "exit": 1,
            },
            "failed",
            False,
            False,
        ),
        (
            {"stdout": _claude_json(is_error=True, api_error="server_error"), "exit": 1},
            "failed",
            False,
            False,
        ),
        ({"stderr": "Error: rate limit exceeded\n", "exit": 1}, "blocked", False, True),
        ({"stdout": "Claude AI usage limit reached\n", "exit": 1}, "blocked", False, True),
        ({"stderr": "Error: insufficient quota\n", "exit": 1}, "blocked", False, True),
        ({"stderr": "Error: cannot load src/quota.ts\n", "exit": 1}, "failed", False, False),
        ({"stderr": "TypeError in src/rate_limit.ts:4\n", "exit": 1}, "failed", False, False),
        (
            {"stdout": _claude_json(is_error=True, result="quota.ts threw"), "exit": 1},
            "failed",
            False,
            False,
        ),
        ({"stdout": "{}"}, "failed", False, False),
        ({"stdout": json.dumps({"subtype": "success", "is_error": False})}, "failed", False, False),
        ({"stderr": "Segmentation fault\n", "exit": 139}, "failed", False, False),
        ({"stdout": "{not json", "exit": 0}, "failed", False, False),
        ({"stdout": _claude_json(), "exit": 2}, "failed", False, False),
        ({"stdout": _claude_json(is_error=True, result="boom")}, "failed", False, False),
        ({"stdout": _claude_json(subtype="error_during_execution")}, "failed", False, False),
        ({"stdout": _claude_json(subtype=["success"])}, "failed", False, False),
        ({"stdout": _claude_json() + " trailing"}, "failed", False, False),
        ({"stdout": "warming up\n" + _claude_json()}, "failed", False, False),
        ({"stdout": _claude_json(permission_denials="Bash")}, "failed", False, False),
        (
            {"stdout": _claude_json(is_error=True, result="SyntaxError at line 429"), "exit": 1},
            "failed",
            False,
            False,
        ),
        (
            {"stdout": _claude_json(is_error=True, result="max budget reached; rate limit")},
            "failed",
            True,
            False,
        ),
    ],
)
def test_claude_failures_are_classified(
    tmp_path: Path,
    claude: Stub,
    home: Path,
    run: dict[str, Any],
    status: str,
    budget: bool,
    quota: bool,
) -> None:
    claude.set(run=run)
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert (result.status, result.budget_exceeded, result.quota_exhausted) == (
        status,
        budget,
        quota,
    )
    saved = json.loads((tmp_path / "attempt" / "result.json").read_text())
    assert saved["status"] == status


CLAUDE_EVENTS = "".join(
    json.dumps(event, ensure_ascii=False) + "\n"
    for event in (
        {"type": "system", "subtype": "init", "session_id": "sess-1"},
        {"type": "rate_limit_event", "rate_limit_info": {"status": "allowed"}},
        {
            "type": "user",
            "message": {
                "content": [{"type": "tool_result", "content": "usage limit reached\u2028budget"}]
            },
        },
    )
)


def test_claude_stream_is_judged_by_its_result_line(
    tmp_path: Path, claude: Stub, home: Path
) -> None:
    claude.set(run={"stdout": CLAUDE_EVENTS + _claude_json() + "\n"})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert (result.status, result.cost_usd, result.turns, result.session_id) == (
        "done",
        0.42,
        7,
        "sess-1",
    )


@pytest.mark.parametrize(
    ("tail", "status"),
    [
        ("", "failed"),
        (CLAUDE_EVENTS.split("\n")[-2][:-8], "failed"),
        (f"{_claude_json()}\n{_claude_json()}\n", "failed"),
        ("Claude AI usage limit reached\n", "blocked"),
    ],
)
def test_claude_stream_without_one_result_reads_quota_only_from_plain_lines(
    tmp_path: Path, claude: Stub, home: Path, tail: str, status: str
) -> None:
    claude.set(run={"stdout": CLAUDE_EVENTS + tail, "exit": 1})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert (result.status, result.quota_exhausted) == (status, status == "blocked")
    assert "tool_result" not in result.reason


NEVER_CLOSED = '{"a":' * 100_000


def _with_too_deep(text: str) -> str:
    return text.replace('"TOO_DEEP"', TOO_DEEP)


@pytest.mark.parametrize(
    "stdout",
    [
        NEVER_CLOSED,
        _with_too_deep(_claude_json(is_error=True, result="TOO_DEEP")),
        _with_too_deep(_claude_json(permission_denials=["TOO_DEEP"])),
    ],
    ids=["never-closed", "in-the-result", "in-a-denial"],
)
def test_claude_output_nested_too_deeply_is_a_failed_attempt(
    tmp_path: Path, claude: Stub, home: Path, stdout: str
) -> None:
    claude.set(run={"stdout": stdout})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert result.status == "failed"
    assert "claude exited 0 without one result object" in result.reason
    saved = json.loads((tmp_path / "attempt" / "result.json").read_text())
    assert (saved["status"], saved["reason"]) == ("failed", result.reason)


@pytest.mark.parametrize(
    ("run", "reason"),
    [
        (
            {"stderr": "nul \x00byte, whole \U0001f389", "exit": 2},
            "claude exited 2 without one result object: nul \ufffdbyte, whole \U0001f389",
        ),
        (
            {"stdout": _claude_json(is_error=True, result=ODD)},
            f"claude failed (exit 0, subtype success): {KEPT}",
        ),
        (
            {"stdout": _claude_json(is_error=True, result="ghp_Split\x00Secret\ud83d0123456789")},
            "claude failed (exit 0, subtype success): [REDACTED]",
        ),
        (
            {"stdout": _claude_json(subtype="success\x00", result="ok")},
            "claude failed (exit 0, subtype success\ufffd): ok",
        ),
        (
            {"stdout": f"{_claude_json()}\n\x00\n"},
            "claude exited 0 without one result object: \ufffd",
        ),
    ],
    ids=["stderr", "result", "split-secret", "subtype", "line-that-is-not-json"],
)
def test_claude_failure_reason_shows_where_an_odd_character_was(
    tmp_path: Path, claude: Stub, home: Path, run: dict[str, Any], reason: str
) -> None:
    claude.set(run=run)
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert (result.status, result.reason) == ("failed", reason)


def test_a_byte_in_an_old_encoding_keeps_the_rest_of_a_workers_output(
    tmp_path: Path, claude: Stub, home: Path
) -> None:
    driver = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home)
    odd_line = "error: field \ufffdpassword\ufffd: is required"
    claude.set(run={"stderr": f"{odd_line}\n{'step ok\n' * 130}FATAL: disk is full", "exit": 2})
    failed = driver.run_builder(_claude_request(tmp_path, artifact_dir=tmp_path / "failed"))
    assert failed.status == "failed"
    assert failed.reason.endswith("step ok FATAL: disk is full")
    stderr = (tmp_path / "failed" / "stderr.txt").read_text(encoding="utf-8")
    assert stderr == f"[REDACTED]\n{'step ok\n' * 130}FATAL: disk is full"

    texts = ("first", odd_line, "last")
    records = [json.dumps({"type": "user", "text": text}, ensure_ascii=False) for text in texts]
    claude.set(run={"stdout": "\n".join([*records, _claude_json()])})
    done = driver.run_builder(_claude_request(tmp_path, artifact_dir=tmp_path / "done"))
    assert done.status == "done"
    raw = (tmp_path / "done" / "raw.json").read_text(encoding="utf-8")
    assert raw.splitlines() == [
        records[0],
        "[REDACTED]",
        records[2],
        _claude_json(),
    ]


@pytest.mark.parametrize(
    ("stderr", "shown"),
    [
        (
            'near client_secret: {\n  "id": "abc",\n  "value": "nested1 x"',
            "near client_secret: [REDACTED]",
        ),
        ('password="two\nlines here" was rejected', 'password="[REDACTED]" was rejected'),
        (
            "gh --with-token s3cr3tflag4:secret='first\nsecond77'",
            "gh --with-token [REDACTED]'[REDACTED]'",
        ),
        (
            'first\nfield \ufffdpassword\ufffd: x, api_key="two\nlines here"\nlast',
            "first [REDACTED] last",
        ),
    ],
    ids=["open-object", "quoted", "flag", "after-an-odd-character"],
)
def test_a_failure_reason_hides_a_secret_that_runs_over_two_lines(
    tmp_path: Path, claude: Stub, agy: Stub, home: Path, stderr: str, shown: str
) -> None:
    claude.set(run={"stderr": stderr, "exit": 2})
    agy.set(
        run={"stderr": stderr, "exit": 2}, usage=_usage({"gemini-5h": 1.0}, {"claude-5h": 1.0})
    )
    request = _claude_request(tmp_path)
    reasons = [
        ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(request).reason,
        AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(request).reason,
        _run_agy(tmp_path, agy, home).reason,
    ]
    assert reasons == [
        f"claude exited 2 without one result object: {shown}",
        f"agy exited 2 without JSON: {shown}",
        f"agy exited 2 without JSON: {shown}",
    ]


def test_odd_characters_do_not_fail_a_good_claude_answer(
    tmp_path: Path, claude: Stub, home: Path
) -> None:
    denials = [{"tool_name": "Ba\x00sh", "tool_input": {"file_path": "a\ud83d.txt"}}, "Wri\ud83dte"]
    answer = _claude_json(session_id="sess\x00-1\ud83d", permission_denials=denials)
    extra = _claude_json(type="result\x00", result="not the answer")
    claude.set(run={"stdout": answer.replace('"done"', '"do\x00ne"') + f"\n{extra}\n"})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert (result.status, result.session_id) == ("done", "sess\ufffd-1\ufffd")
    assert result.denials == ("Ba\ufffdsh a\ufffd.txt", "Wri\ufffdte")


@pytest.mark.parametrize(
    ("written", "kept"),
    [
        (r"\ud83c\udf89", "\U0001f389"),
        (r"\ud83d\ud83c\udf89\udf89", "\ufffd\U0001f389\ufffd"),
        (r"\\u0000 \\ud83d", r"\u0000 \ud83d"),
        (r"\\\u0000", "\\\ufffd"),
        (r"\uD83D\n", "\ufffd"),
    ],
    ids=["emoji", "halves-around-an-emoji", "escaped-backslash", "backslash-then-nul", "uppercase"],
)
def test_only_an_escape_for_an_odd_character_is_replaced(
    tmp_path: Path, claude: Stub, home: Path, written: str, kept: str
) -> None:
    claude.set(run={"stdout": _claude_json(is_error=True, result="HERE").replace("HERE", written)})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert result.reason == f"claude failed (exit 0, subtype success): {kept}"


def test_claude_records_child_while_running(tmp_path: Path, claude: Stub, home: Path) -> None:
    record = tmp_path / "attempt" / "claude.child"
    claude.set(run={"stdout": _claude_json(), "probe": str(record)})
    ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    call = claude.calls()[0]
    child = json.loads(call["probe"])
    assert set(child) == {"pid", "cli", "started"} and child["cli"] == "claude"
    assert child["pid"] == call["pid"]
    assert not record.exists()


def test_claude_timeout_kills_the_process_group(tmp_path: Path, claude: Stub, home: Path) -> None:
    claude.set(run={"grandchild": True, "sleep": 30})
    started = time.monotonic()
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path, timeout_s=2)
    )
    assert time.monotonic() - started < 2 + 2 * DRAIN_S
    assert (result.status, result.budget_exceeded, result.quota_exhausted) == (
        "timeout",
        False,
        False,
    )
    assert _wait_dead(int(claude.grandchild.read_text()))
    assert not (tmp_path / "attempt" / "claude.child").exists()


def test_claude_exit_does_not_wait_on_a_lingering_grandchild(
    tmp_path: Path, claude: Stub, home: Path
) -> None:
    claude.set(run={"stdout": _claude_json(), "grandchild": True})
    started = time.monotonic()
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert time.monotonic() - started < DRAIN_S + 2
    assert result.status == "done"
    assert _wait_dead(int(claude.grandchild.read_text()))


def test_claude_missing_binary_fails(tmp_path: Path, home: Path) -> None:
    result = ClaudeBuilderDriver(binary=str(tmp_path / "nope"), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert result.status == "failed"
    assert json.loads((tmp_path / "attempt" / "result.json").read_text())["status"] == "failed"


def test_claude_unlaunchable_cwd_fails_closed(tmp_path: Path, claude: Stub, home: Path) -> None:
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path, cwd=tmp_path / "bad\x00dir")
    )
    assert result.status == "failed"
    assert json.loads((tmp_path / "attempt" / "result.json").read_text())["status"] == "failed"
    assert claude.calls() == []


def test_claude_persisted_logs_are_redacted(tmp_path: Path, claude: Stub, home: Path) -> None:
    token = SECRETS["GH_TOKEN"]
    claude.set(run={"stdout": _claude_json(result=f"used {token}"), "stderr": f"GH {token}\n"})
    ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    for name in ("raw.json", "stderr.txt", "result.json"):
        assert token not in (tmp_path / "attempt" / name).read_text()
    assert json.loads((tmp_path / "attempt" / "raw.json").read_text())["session_id"] == "sess-1"


def test_claude_raw_json_masks_a_json_escaped_secret(
    tmp_path: Path, claude: Stub, home: Path
) -> None:
    claude.set(run={"stdout": _claude_json(result=json.dumps({"api_key": "my_secret_123"}))})
    ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    raw = (tmp_path / "attempt" / "raw.json").read_text()
    assert "my_secret_123" not in raw
    assert json.loads(json.loads(raw)["result"]) == {"api_key": "[REDACTED]"}


def test_claude_reason_never_holds_a_cut_secret(tmp_path: Path, claude: Stub, home: Path) -> None:
    token = SECRETS["GH_TOKEN"]
    claude.set(run={"stdout": f"{token} {'y' * 280}", "exit": 1})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert result.status == "failed"
    assert token[-12:] not in result.reason


def _run_agy(tmp_path: Path, agy: Stub, home: Path, **overrides: Any) -> Any:
    request = _agy_request(tmp_path, **overrides)
    return AgyVerifierDriver(binary=str(agy.binary), home_dir=home).run_verifier(request)


PASS = {"verdict": "PASS", "findings": [], "unchecked": []}
LOG_RULE = {
    "rule": "Never log the token.",
    "reason": "the framework source is not readable",
    "concerns": "secrets",
}
FAIL = {
    "verdict": "FAIL",
    "findings": [{"severity": "blocking", "path": "src/a.ts", "line": 12, "message": "bug"}],
    "unchecked": [],
}


def _claude_review(tmp_path: Path, claude: Stub, home: Path, **overrides: Any) -> Any:
    fields = {"model": "claude-opus-5-6", "effort": "xhigh"} | overrides
    driver = ClaudeVerifierDriver(binary=str(claude.binary), home_dir=home)
    return driver.run_verifier(_agy_request(tmp_path, **fields))


def test_claude_review_argv_has_read_tools_only_and_the_brief_goes_on_stdin(
    tmp_path: Path, claude: Stub, home: Path, sandbox: Sandbox
) -> None:
    claude.set(run={"stdout": _claude_json(structured_output=PASS)})
    result = _claude_review(tmp_path, claude, home, brief="/review this diff")
    assert (result.status, result.verdict, result.findings) == ("done", "PASS", ())
    (call,) = claude.calls()
    assert call["argv"] == [
        "-p",
        "--model",
        "claude-opus-5-6",
        "--effort",
        "xhigh",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--max-turns",
        "200",
        "--tools",
        "Read,Glob,Grep",
        "--restricted",
        "--strict-mcp-config",
        "--mcp-config",
        '{"mcpServers":{}}',
        "--disable-slash-commands",
        "--json-schema",
        json.dumps(VERDICT_SCHEMA),
    ]
    assert call["stdin"] == "/review this diff"
    clone = _clone(tmp_path).resolve()
    (confined,) = sandbox.calls()
    assert f'(allow file-read* (subpath "{clone}"))' in confined["text"]
    saved = json.loads((tmp_path / "review" / "result.json").read_text())
    assert (saved["verdict"], saved["session_id"]) == ("PASS", "sess-1")


@pytest.mark.parametrize("role", ["builder", "verifier"])
def test_claude_opens_read_only_dirs_as_a_setting_and_in_the_profile(
    tmp_path: Path, claude: Stub, home: Path, sandbox: Sandbox, role: str
) -> None:
    crate = tmp_path.resolve() / "src" / "axum-0.8.1"
    crate.mkdir(parents=True)
    claude.set(run={"stdout": _claude_json(structured_output=PASS)})
    for folders in ((), (crate,)):
        if role == "builder":
            request = _claude_request(tmp_path, read_only_dirs=folders)
            ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(request)
        else:
            _claude_review(tmp_path, claude, home, read_only_dirs=folders)
    closed, opened = (call["argv"] for call in claude.calls())
    setting = {"permissions": {"additionalDirectories": [str(crate)]}}
    assert opened == [*closed, "--settings", json.dumps(setting)]
    assert "--add-dir" not in opened
    grants = [f'(allow file-read* (subpath "{crate}"))' in call["text"] for call in sandbox.calls()]
    assert grants == [False, True]


def test_claude_review_fail_carries_its_findings(tmp_path: Path, claude: Stub, home: Path) -> None:
    claude.set(run={"stdout": _claude_json(structured_output=FAIL)})
    result = _claude_review(tmp_path, claude, home)
    assert (result.status, result.verdict) == ("done", "FAIL")
    assert result.findings == (VerifierFinding("blocking", "src/a.ts", "bug", 12),)


@pytest.mark.parametrize(
    ("fields", "cost"),
    [
        ({"structured_output": PASS}, 0.42),
        ({"structured_output": FAIL}, 0.42),
        ({"structured_output": "PASS"}, 0.42),
        ({"structured_output": PASS, "total_cost_usd": None}, None),
        ({"structured_output": PASS, "total_cost_usd": "0.42"}, None),
        ({"structured_output": PASS, "total_cost_usd": float("nan")}, None),
        ({"structured_output": PASS, "total_cost_usd": -0.5}, None),
        ({"structured_output": PASS, "total_cost_usd": 10**400}, None),
        ({"structured_output": PASS, "total_cost_usd": 0}, 0.0),
    ],
)
def test_claude_review_reports_its_cost_and_drops_a_bad_one(
    tmp_path: Path, claude: Stub, home: Path, fields: dict[str, Any], cost: float | None
) -> None:
    claude.set(run={"stdout": _claude_json(**fields)})
    assert _claude_review(tmp_path, claude, home).cost_usd == cost


def test_claude_review_keeps_a_verdict_given_after_a_denied_read(
    tmp_path: Path, claude: Stub, home: Path
) -> None:
    denials = [{"tool_name": "Read", "tool_input": {"file_path": "/etc/hosts"}}]
    claude.set(run={"stdout": _claude_json(structured_output=PASS, permission_denials=denials)})
    result = _claude_review(tmp_path, claude, home)
    assert (result.status, result.verdict) == ("done", "PASS")
    assert result.denials == ("Read /etc/hosts",)


@pytest.mark.parametrize(
    ("status", "run", "timeout_s"),
    [
        ("failed", {"stdout": _claude_json()}, 20),
        ("failed", {"stdout": _claude_json(result=json.dumps(PASS))}, 20),
        ("failed", {"stdout": _claude_json(structured_output="PASS")}, 20),
        ("failed", {"stdout": _claude_json(structured_output={"verdict": "PASS"})}, 20),
        ("failed", {"stdout": _claude_json(structured_output=PASS | {"note": "x"})}, 20),
        ("failed", {"stdout": _claude_json(structured_output=FAIL | {"verdict": "PASS"})}, 20),
        ("failed", {"stdout": _claude_json(structured_output=PASS, is_error=True)}, 20),
        ("failed", {"stdout": _claude_json(structured_output=PASS), "exit": 1}, 20),
        ("failed", {"stdout": _claude_json(structured_output=PASS) * 2}, 20),
        ("failed", {"stdout": ""}, 20),
        ("denied", {"stdout": _claude_json(permission_denials=[{"tool_name": "Bash"}])}, 20),
        ("blocked", {"stdout": _claude_json(is_error=True, api_error_status=429)}, 20),
        ("timeout", {"stdout": _claude_json(structured_output=PASS), "sleep": 30}, 1),
    ],
)
def test_claude_review_without_one_clean_verdict_never_passes(
    tmp_path: Path, claude: Stub, home: Path, status: str, run: dict[str, Any], timeout_s: int
) -> None:
    claude.set(run=run)
    result = _claude_review(tmp_path, claude, home, timeout_s=timeout_s)
    assert (result.status, result.verdict, result.findings) == (status, None, ())
    assert result.reason


def test_claude_review_that_cannot_start_fails_closed(tmp_path: Path, home: Path) -> None:
    driver = ClaudeVerifierDriver(binary="no-such-claude", home_dir=home)
    result = driver.run_verifier(_agy_request(tmp_path, model="claude-opus-5-6"))
    assert (result.status, result.verdict) == ("failed", None)
    with pytest.raises(DriverError):
        driver.run_verifier(_agy_request(tmp_path))


def test_agy_argv_is_exact_and_schema_is_written(tmp_path: Path, agy: Stub, home: Path) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage({"gemini-5h": 0.5}))
    _run_agy(tmp_path, agy, home)
    schema = tmp_path / "review" / "verdict.schema.json"
    assert agy.calls()[0]["argv"] == [
        "-p",
        "review this diff",
        "--model",
        "gemini-4-neon-high",
        "--mode",
        "plan",
        "--output-format",
        "stream-json",
        "--json-schema",
        str(schema),
        "--print-timeout",
        "20s",
    ]
    assert agy.calls("usage")[0]["argv"] == ["usage", "--output-format", "json"]
    assert json.loads(schema.read_text()) == VERDICT_SCHEMA


def test_agy_keeps_a_matching_effort_suffix_and_rejects_another(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))})
    _run_agy(tmp_path, agy, home, model="gemini-4-neon-high", skip_quota_check=True)
    assert agy.calls()[0]["argv"][3] == "gemini-4-neon-high"
    with pytest.raises(DriverError):
        _run_agy(tmp_path, agy, home, model="gemini-4-neon-low", skip_quota_check=True)
    with pytest.raises(DriverError):
        _run_agy(tmp_path, agy, home, model="gemini-high", skip_quota_check=True)


@pytest.mark.parametrize(
    ("structured", "verdict", "findings"),
    [
        (PASS, "PASS", ()),
        (FAIL, "FAIL", (VerifierFinding("blocking", "src/a.ts", "bug", 12),)),
        (
            PASS | {"findings": [{"severity": "non-blocking", "path": "b.py",
                                  "message": "nit", "line": None}]},
            "PASS",
            (VerifierFinding("non-blocking", "b.py", "nit", None),),
        ),
    ],
)
def test_agy_stream_verdicts_are_done(
    tmp_path: Path,
    agy: Stub,
    home: Path,
    structured: dict[str, Any],
    verdict: str,
    findings: tuple[VerifierFinding, ...],
) -> None:
    agy.set(
        run={"stdout": _agy_stream(_agy_result(structured), trailing=False)},
        usage=_usage({"gemini-5h": 0.4, "gemini-weekly": 0.9}),
    )
    result = _run_agy(tmp_path, agy, home)
    assert (result.status, result.verdict, result.findings) == ("done", verdict, findings)
    assert (result.session_id, result.cost_usd) == ("conv-9", None)
    saved = json.loads((tmp_path / "review" / "result.json").read_text())
    assert saved["verdict"] == verdict
    assert json.loads((tmp_path / "review" / "quota.json").read_text())["check"] == "ok"


@pytest.mark.parametrize(
    "run",
    [
        {"stdout": _agy_stream(_agy_result(PASS, denied_actions=[{"action": "run_command"}]))},
        {"stdout": _agy_stream(_agy_result(PASS)), "stderr": "tool call auto-denied: write\n"},
        {"stdout": _agy_stream(_agy_result(PASS)), "stderr": "Auto-denied: run_command\n"},
        {"stdout": _agy_stream(None), "stderr": "run_command was auto-denied\n", "exit": 1},
    ],
)
def test_agy_denials_fail_closed(
    tmp_path: Path, agy: Stub, home: Path, run: dict[str, Any]
) -> None:
    agy.set(run=run)
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict, result.findings) == ("denied", None, ())
    assert result.denials


def test_agy_oversize_brief_blocks_before_running(tmp_path: Path, agy: Stub, home: Path) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage({"gemini-5h": 1.0}))
    brief = "é" * (AGY_BRIEF_LIMIT // 2 + 1)
    assert len(brief) < AGY_BRIEF_LIMIT
    result = _run_agy(tmp_path, agy, home, brief=brief)
    assert (result.status, result.verdict) == ("blocked", None)
    assert str(AGY_BRIEF_LIMIT) in result.reason
    assert agy.calls() == [] and agy.calls("usage") == []
    assert json.loads((tmp_path / "review" / "result.json").read_text())["status"] == "blocked"


def test_agy_nul_brief_blocks_before_running(tmp_path: Path, agy: Stub, home: Path) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage({"gemini-5h": 1.0}))
    result = _run_agy(tmp_path, agy, home, brief="diff\x00binary")
    assert (result.status, result.verdict, result.findings) == ("blocked", None, ())
    assert agy.calls() == [] and agy.calls("usage") == []
    assert json.loads((tmp_path / "review" / "result.json").read_text())["status"] == "blocked"


def test_agy_unlaunchable_cwd_fails_closed(tmp_path: Path, agy: Stub, home: Path) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage({"gemini-5h": 1.0}))
    result = _run_agy(tmp_path, agy, home, cwd=tmp_path / "bad\x00dir")
    assert (result.status, result.verdict) == ("failed", None)
    assert agy.calls() == [] and agy.calls("usage") == []
    assert json.loads((tmp_path / "review" / "result.json").read_text())["status"] == "failed"


def test_agy_brief_at_the_cap_still_runs(tmp_path: Path, agy: Stub, home: Path) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))})
    brief = "é" * (AGY_BRIEF_LIMIT // 2)
    result = _run_agy(tmp_path, agy, home, brief=brief, skip_quota_check=True)
    assert (result.status, result.verdict) == ("done", "PASS")
    assert agy.calls()[0]["argv"][1] == brief


@pytest.mark.parametrize("bucket", ["gemini-5h", "gemini-weekly"])
def test_agy_exhausted_quota_blocks_before_running(
    tmp_path: Path, agy: Stub, home: Path, bucket: str
) -> None:
    fractions = {"gemini-5h": 0.5, "gemini-weekly": 0.5} | {bucket: 0.0}
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage(fractions))
    result = _run_agy(tmp_path, agy, home)
    assert (result.status, result.verdict) == ("blocked", None)
    assert bucket in result.reason
    assert agy.calls() == []


@pytest.mark.parametrize(
    "usage",
    [
        {"exit": 1, "stderr": "not logged in"},
        {"stdout": "garbage"},
        {"stdout": NEVER_CLOSED},
        _usage({"gemini-5h": 10**400}),
        {"stdout": _with_too_deep(json.dumps({"command": {"data": {"groups": [
            {"name": "Gemini Models", "buckets": [{"id": "TOO_DEEP", "remaining_fraction": 0}]}
        ]}}}))},
        {"stdout": json.dumps({"command": {"data": {"groups": []}}})},
        {"stdout": json.dumps({"command": {"data": {"groups": [
            {"name": "Gemini Models", "buckets": [{"id": "g", "remaining_fraction": False}]}
        ]}}})},
    ],
)
def test_agy_unreadable_quota_proceeds(
    tmp_path: Path, agy: Stub, home: Path, usage: dict[str, Any]
) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=usage)
    result = _run_agy(tmp_path, agy, home)
    assert (result.status, result.verdict) == ("done", "PASS")
    assert json.loads((tmp_path / "review" / "quota.json").read_text())["check"] == "unreadable"


def test_agy_skip_quota_check_never_calls_usage(tmp_path: Path, agy: Stub, home: Path) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage({"gemini-5h": 0.0}))
    assert _run_agy(tmp_path, agy, home, skip_quota_check=True).status == "done"
    assert agy.calls("usage") == []


def _failing(**fields: Any) -> dict[str, Any]:
    finding = {"severity": "blocking", "path": "a.py", "message": "m", "line": 1} | fields
    return FAIL | {"findings": [finding]}


@pytest.mark.parametrize(
    "run",
    [
        {"stdout": _agy_stream(_agy_result(None))},
        {"stdout": _agy_stream(_agy_result("PASS"))},
        {"stdout": _agy_stream(_agy_result(PASS | {"verdict": "MAYBE"}))},
        {"stdout": _agy_stream(_agy_result({"verdict": "PASS"}))},
        {"stdout": _agy_stream(_agy_result(PASS | {"findings": {}}))},
        {"stdout": _agy_stream(_agy_result(_failing(line=True)))},
        {"stdout": _agy_stream(_agy_result(_failing(line="3")))},
        {"stdout": _agy_stream(_agy_result(_failing(path=3)))},
        {"stdout": _agy_stream(_agy_result(_failing(severity="major")))},
        {"stdout": _agy_stream(_agy_result(_failing(severity=["blocking"])))},
        {"stdout": _agy_stream(_agy_result(_failing(extra="x")))},
        {"stdout": _agy_stream(
            _agy_result(FAIL | {"findings": [{"severity": "blocking", "path": "a"}]})
        )},
        {"stdout": _agy_stream(
            _agy_result(PASS | {"status": "done"})
        )},
        {"stdout": _agy_stream(_agy_result(PASS | {"findings": FAIL["findings"]}))},
        {"stdout": _agy_stream(None)},
        {"stdout": _agy_stream(_agy_result(PASS)), "exit": 1},
        {"stdout": _agy_stream(_agy_result(PASS, status="ERROR"))},
        {"stdout": _agy_stream(
            _agy_result(PASS, status="ERROR", response="the rate limit handler looks fine")
        )},
        {"stdout": "agy crashed before any output", "exit": 0},
        {"stdout": _agy_stream(_agy_result(PASS, denied_actions="run_command"))},
        {"stdout": _agy_stream(_agy_result(PASS)) + json.dumps({"event": "result"}) + "\n"},
        {"stdout": _agy_stream(_agy_result(PASS)) + '{"event": "result", "result": null}\n'},
        {"stdout": "", "stderr": "panic\n", "exit": 2},
    ],
)
def test_agy_bad_output_fails_closed(
    tmp_path: Path, agy: Stub, home: Path, run: dict[str, Any]
) -> None:
    agy.set(run=run)
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict, result.findings) == ("failed", None, ())


@pytest.mark.parametrize(
    ("stdout", "reason"),
    [
        (NEVER_CLOSED, "agy exited 0 without JSON"),
        (
            _with_too_deep(_agy_stream(_agy_result(PASS, status="ERROR", error="TOO_DEEP"))),
            "agy stream ended without a result event",
        ),
        (
            _with_too_deep(_agy_stream(_agy_result(PASS, denied_actions=["TOO_DEEP"]))),
            "agy stream ended without a result event",
        ),
    ],
    ids=["never-closed", "in-the-error", "in-a-denial"],
)
def test_agy_output_nested_too_deeply_is_a_failed_attempt(
    tmp_path: Path, agy: Stub, home: Path, stdout: str, reason: str
) -> None:
    agy.set(run={"stdout": stdout}, usage=_usage({"gemini-5h": 1.0}, {"claude-5h": 1.0}))
    built = AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    reviewed = _run_agy(tmp_path, agy, home)
    assert (built.status, reviewed.status, reviewed.verdict) == ("failed", "failed", None)
    assert reason in built.reason and reason in reviewed.reason


@pytest.mark.parametrize(
    ("run", "reason"),
    [
        (
            {"stderr": "nul \x00byte, whole \U0001f389", "exit": 2},
            "agy exited 2 without JSON: nul \ufffdbyte, whole \U0001f389",
        ),
        (
            {"stdout": _agy_stream(_agy_result(None, status="ERROR", error=ODD)), "exit": 2},
            f"agy exited 2: {KEPT}",
        ),
    ],
    ids=["stderr", "error"],
)
def test_agy_failure_reason_shows_where_an_odd_character_was(
    tmp_path: Path, agy: Stub, home: Path, run: dict[str, Any], reason: str
) -> None:
    agy.set(run=run, usage=_usage({"gemini-5h": 1.0}, {"claude-5h": 1.0}))
    built = AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    reviewed = _run_agy(tmp_path, agy, home)
    assert (built.status, built.reason) == ("failed", reason)
    assert (reviewed.status, reviewed.reason) == ("failed", reason)


@pytest.mark.parametrize(
    ("verdict", "severity"), [("PASS", "non-blocking"), ("FAIL", "blocking")]
)
def test_agy_verdict_survives_odd_characters_in_its_free_text(
    tmp_path: Path, agy: Stub, home: Path, verdict: str, severity: str
) -> None:
    finding = {"severity": severity, "path": "src/\x00a.ts", "line": 12, "message": ODD}
    answer = {"verdict": verdict, "findings": [finding], "unchecked": []}
    stream = _agy_stream(_agy_result(answer, conversation_id="conv\x00-9", response="raw nul"))
    agy.set(run={"stdout": stream.replace("raw nul", "raw \x00")})
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict, result.session_id) == ("done", verdict, "conv\ufffd-9")
    assert result.findings == (VerifierFinding(severity, "src/\ufffda.ts", KEPT, 12),)


@pytest.mark.parametrize("answer", [PASS, FAIL], ids=["pass", "fail"])
def test_both_reviewers_report_the_rules_they_could_not_check(
    tmp_path: Path, agy: Stub, claude: Stub, home: Path, answer: dict[str, Any]
) -> None:
    said = answer | {"unchecked": [LOG_RULE, LOG_RULE | {"concerns": "other"}]}
    agy.set(run={"stdout": _agy_stream(_agy_result(said))})
    claude.set(run={"stdout": _claude_json(structured_output=said)})
    expected = tuple(
        UncheckedRule("Never log the token.", "the framework source is not readable", concerns)
        for concerns in ("secrets", "other")
    )
    by_agy = _run_agy(tmp_path, agy, home, skip_quota_check=True, artifact_dir=tmp_path / "agy")
    by_claude = _claude_review(tmp_path, claude, home, artifact_dir=tmp_path / "claude")
    for result in (by_agy, by_claude):
        assert (result.status, result.verdict) == ("done", answer["verdict"])
        assert result.unchecked == expected
        saved = json.loads((result.artifact_dir / "result.json").read_text())
        assert saved["unchecked"][0] == LOG_RULE


@pytest.mark.parametrize(
    "unchecked",
    [
        None,
        {},
        ["Never log the token."],
        [{"rule": "Never log the token.", "concerns": "secrets"}],
        [LOG_RULE | {"rule": 3}],
        [LOG_RULE | {"reason": None}],
        [LOG_RULE | {"concerns": "privacy"}],
        [LOG_RULE | {"concerns": ["secrets"]}],
        [LOG_RULE | {"severity": "blocking"}],
        [LOG_RULE, {}],
    ],
)
def test_a_malformed_unchecked_rule_gives_no_verdict(
    tmp_path: Path, agy: Stub, claude: Stub, home: Path, unchecked: object
) -> None:
    said = PASS | {"unchecked": unchecked}
    agy.set(run={"stdout": _agy_stream(_agy_result(said))})
    claude.set(run={"stdout": _claude_json(structured_output=said)})
    by_agy = _run_agy(tmp_path, agy, home, skip_quota_check=True, artifact_dir=tmp_path / "agy")
    by_claude = _claude_review(tmp_path, claude, home, artifact_dir=tmp_path / "claude")
    for result in (by_agy, by_claude):
        assert (result.status, result.verdict, result.unchecked) == ("failed", None, ())
        assert result.reason.startswith("malformed verdict: unchecked")


ODD_PLAN = {"expanded_commands": [{"name": "plan\x00", "type": "system"}]}
ODD_SEVERITY = {"severity": "non-blocking\x00", "path": "a.ts", "message": "nit"}


@pytest.mark.parametrize(
    ("stdout", "reason"),
    [
        (
            _agy_stream(_agy_result(PASS | {"verdict": "PA\x00SS"})),
            "malformed verdict: verdict 'PA\ufffdSS' is not PASS or FAIL",
        ),
        (
            _agy_stream(_agy_result(PASS | {"verdict": "PASS\ud83d"})),
            "malformed verdict: verdict 'PASS\ufffd' is not PASS or FAIL",
        ),
        (
            _agy_stream(_agy_result(PASS | {"findings": [ODD_SEVERITY]})),
            "malformed verdict: finding 0 severity 'non-blocking\ufffd' is invalid",
        ),
        (
            _agy_stream(_agy_result(PASS | {"verdict\x00": "FAIL"})),
            "malformed verdict: structured_output keys are ['findings', 'unchecked', "
            "'verdict', 'verdict\ufffd'], not verdict, findings and unchecked",
        ),
        (
            _agy_stream(_agy_result(PASS, status="SUCCESS\x00")),
            "agy reported status 'SUCCESS\ufffd'",
        ),
        (_agy_stream(_agy_result(PASS), init=ODD_PLAN), "agy did not activate plan mode"),
    ],
    ids=["verdict-nul", "verdict-half-emoji", "severity", "key", "status", "plan-command"],
)
def test_a_fixed_word_with_an_odd_character_never_passes_a_review(
    tmp_path: Path, agy: Stub, home: Path, stdout: str, reason: str
) -> None:
    agy.set(run={"stdout": stdout})
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict, result.reason) == ("failed", None, reason)


def test_agy_denials_and_quota_show_where_an_odd_character_was(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    denied = _agy_result(PASS, denied_actions=[{"action": "run\x00_command"}, "wri\ud83dte"])
    agy.set(run={"stdout": _agy_stream(denied)}, usage=_usage({"gemini\ud83d-5h": 0.0}))
    exhausted = _run_agy(tmp_path, agy, home)
    refused = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert exhausted.status == "blocked"
    assert exhausted.reason.startswith("agy quota exhausted: gemini\ufffd-5h at 0%")
    assert (refused.status, refused.denials) == ("denied", ("run\ufffd_command", "wri\ufffdte"))
    assert refused.reason == "agy plan mode denied: run\ufffd_command, wri\ufffdte"


def test_an_unnamed_agy_denial_keeps_its_secret_masked(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    denied = _agy_result(PASS, denied_actions=[{"what": f"x\x00{SECRETS['GH_TOKEN']}"}])
    agy.set(run={"stdout": _agy_stream(denied)})
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert result.denials == ('{"what": "x\ufffd[REDACTED]"}',)


def test_agy_quota_error_during_run_blocks(tmp_path: Path, agy: Stub, home: Path) -> None:
    agy.set(run={"stderr": "RESOURCE_EXHAUSTED: quota exceeded\n", "exit": 1})
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict) == ("blocked", None)


def test_agy_failure_without_stderr_reports_the_result_error(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    errored = _agy_result(None, status="ERROR", error="model overloaded")
    agy.set(run={"stdout": _agy_stream(errored), "exit": 1})
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict) == ("failed", None)
    assert "model overloaded" in result.reason


def test_agy_timeout_kills_the_process_group(tmp_path: Path, agy: Stub, home: Path) -> None:
    agy.set(run={"grandchild": True, "sleep": 30})
    started = time.monotonic()
    result = _run_agy(tmp_path, agy, home, timeout_s=2, skip_quota_check=True)
    assert time.monotonic() - started < 2 + 2 * DRAIN_S
    assert (result.status, result.verdict) == ("timeout", None)
    assert _wait_dead(int(agy.grandchild.read_text()))
    assert not (tmp_path / "review" / "agy.child").exists()


KNOWN_SECRETS = [
    ("token ghp_abcdefghijklmnopqrstuvwxyz0123", "ghp_abcdefghijklmnopqrstuvwxyz0123"),
    ("pat github_pat_11ABCDEFG0123456789_xyz", "github_pat_11ABCDEFG0123456789_xyz"),
    ("key sk-ant-api03-abcdefghijk", "sk-ant-api03-abcdefghijk"),
    ("google AIzaSyA1234567890abcdef", "AIzaSyA1234567890abcdef"),
    ("aws AKIAIOSFODNN7EXAMPLE", "AKIAIOSFODNN7EXAMPLE"),
    ("Authorization: Bearer abc.def.ghijklmnop", "abc.def.ghijklmnop"),
    ("curl https://x?token=s3cr3tvalue&b=1", "s3cr3tvalue"),
    ("api_key = hunter2hunter2", "hunter2hunter2"),
    ('password="two words"', "words"),
    ("token='s3cr3tvalue'", "s3cr3tvalue"),
    ("GH_TOKEN=hunter2secret", "hunter2secret"),
    ('{"ANTHROPIC_API_KEY": "short-key"}', "short-key"),
    ("gh auth --with-token s3cr3tflag", "s3cr3tflag"),
    ("run --api-key=flagSecret789", "flagSecret789"),
    ('cmd --api-key "super_secret_999"', "super_secret_999"),
    ("cmd --password 'quoted flag secret'", "flag secret"),
    ('password="abc\\"secret_tail"', "secret_tail"),
    ("token = 'it\\'s_secret'", "s_secret"),
    ("clone https://oauth2:p4ssw0rd@github.com/o/r.git", "p4ssw0rd"),
    ("-----BEGIN RSA PRIVATE KEY-----\nMIIabc\n-----END RSA PRIVATE KEY-----", "MIIabc"),
]


@pytest.mark.parametrize(("text", "secret"), KNOWN_SECRETS)
def test_redact_secrets_masks_known_patterns(text: str, secret: str) -> None:
    redacted = redact_secrets(text)
    assert secret not in redacted
    assert "[REDACTED]" in redacted


@pytest.mark.parametrize("odd", ["\x00", "\ud83d", "\ufffd"], ids=["nul", "half", "replaced"])
@pytest.mark.parametrize(("text", "secret"), KNOWN_SECRETS)
def test_an_odd_character_before_or_inside_a_secret_never_unmasks_it(
    text: str, secret: str, odd: str
) -> None:
    parts = [secret[i : i + 5] for i in range(len(secret) - 4)]
    for cut in range(len(text)):
        split = f"{text[:cut]}{odd}{text[cut:]}"
        for dump in (split, f"x{odd}{split}", f"x{odd}{text} {split}"):
            once = redact_secrets(dump)
            for output in (once, redact_secrets(once)):
                shown = output.replace("\ufffd", "")
                assert not [part for part in parts if part in shown]


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("dump x\x00ghp_abcdefgh1234 end", "dump x\ufffd[REDACTED] end"),
        ("a\x00b password=hunter2 c\ud83dd", "a\ufffdb password=[REDACTED] c\ufffdd"),
        ('{"token": "ab\x00cd"} end', '{"token": "[REDACTED]"} end'),
        ("https://a\x00b.example/risk-assessment", "https://a\ufffdb.example/risk-assessment"),
        ("dump ghp_abcd\x00efgh1234 end", "[REDACTED]"),
        ("a PASS\x00WORD=hunter2 b", "[REDACTED]"),
        ("ghp_abcdefgh1234\x00ghp_ijklmnop5678", "[REDACTED]\ufffd[REDACTED]"),
        ("Bearer abcdefgh1234\x00Bearer ijklmnop5678", "[REDACTED]"),
        ('password=\x00"two words" end', "[REDACTED]"),
        ("A=1\x00PASSWORD=hunter2\x00PATH=/bin", "A=1\ufffdPASSWORD=[REDACTED]"),
        ("PASSWORD=hunter2\x00DIR=/x/Application Support/y", "[REDACTED]"),
    ],
    ids=[
        "before",
        "elsewhere",
        "in-a-value",
        "no-secret",
        "in-a-token",
        "in-a-name",
        "between-tokens",
        "between-bearers",
        "before-a-quote",
        "between-variables",
        "value-takes-the-start-of-a-path",
    ],
)
def test_redact_secrets_hides_the_line_of_a_secret_that_an_odd_character_splits(
    text: str, expected: str
) -> None:
    assert redact_secrets(text) == expected
    assert redact_secrets(f"FAILED a\n{text}\nFAILED b") == f"FAILED a\n{expected}\nFAILED b"
    assert redact_secrets(expected) == expected


KEY_BLOCK = "-----BEGIN PRIVATE KEY-----\nMIIabc\n-----END PRIVATE KEY-----"


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        (
            "field \ufffdpassword\ufffd: is required\nFAILED b",
            "[REDACTED]\nFAILED b",
        ),
        ("Le token\ufffd: invalide\nFAILED b", "[REDACTED]\nFAILED b"),
        (
            "token\ufffd: x\nFAILED b\ntoken\ufffd: y",
            "[REDACTED]\nFAILED b\n[REDACTED]",
        ),
        ("PASS\x00WORD:\nhunter2\nFAILED b", "[REDACTED]\nFAILED b"),
        ("sk-ab\x00cdefghij token:\nhunter2\nFAILED b", "[REDACTED]\nFAILED b"),
        ('sk-ab\x00cdefghij pass\x00word="two\nwords"\nFAILED b', "[REDACTED]\nFAILED b"),
        ("<x>/home/a\n</x> sk-ab\x00cdefghij\nFAILED b", "[REDACTED]\nFAILED b"),
        ("*/home/a\nb* sk-ab\x00cdefghij\nFAILED b", "[REDACTED]\nFAILED b"),
        (f"a\ufffdb\n{KEY_BLOCK}\nFAILED b", "a\ufffdb\n[REDACTED]\nFAILED b"),
        (KEY_BLOCK.replace("BEGIN", "BE\x00GIN") + "\nFAILED b", "[REDACTED]\nFAILED b"),
    ],
    ids=[
        "old-quotes",
        "old-space",
        "between-two-hits",
        "value-on-the-next-line",
        "whole-name-before-the-next-line",
        "quoted-value-over-two-lines",
        "tag-closed-on-the-hidden-line",
        "star-closed-on-the-hidden-line",
        "beside-a-key",
        "splits-a-key",
    ],
)
def test_an_odd_character_leaves_the_other_lines_readable(text: str, expected: str) -> None:
    assert redact_secrets(text) == expected


def test_redact_secrets_keeps_plain_text_and_json() -> None:
    plain = (
        "input_tokens: 120, max_tokens=100, commit=4ae13bbf, risk-assessment done,"
        " see https://github.com/o/r"
    )
    assert redact_secrets(plain) == plain
    redacted = redact_secrets(json.dumps({"token": "abcdef123456", "n": 1}))
    assert json.loads(redacted) == {"token": "[REDACTED]", "n": 1}


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ('cmd --api-key "super_secret_999"', 'cmd --api-key "[REDACTED]"'),
        (
            r'{"type":"result","result":"{\"api_key\":\"my_secret_123\"}"}',
            r'{"type":"result","result":"{\"api_key\":\"[REDACTED]\"}"}',
        ),
        (r'{"token": "abc\"secret_tail"}', '{"token": "[REDACTED]"}'),
        ('{"token": null, "ok": 1}', '{"token": null, "ok": 1}'),
    ],
)
def test_redact_secrets_masks_quoted_values_exactly(text: str, expected: str) -> None:
    assert redact_secrets(text) == expected


@pytest.mark.parametrize(
    ("command", "expected"),
    [
        (("npm", "test", "--", "a b", "it's", ""), """npm test -- 'a b' 'it'"'"'s' ''"""),
        (("run", "token", "secret", "--token", "null"), "run token secret --token null"),
        (("run", "--token", "abc", "x y"), "run --token [REDACTED] 'x y'"),
        (("run", "--password", "it's a b", "x"), "run --password [REDACTED] x"),
        (("run", "--api-key", "sk-Zq9Zq9Zq9.tail/b", "x"), "run --api-key [REDACTED] x"),
        (("set", "API_TOKEN=", "ghp_Zq9Zq9Zq9-tail", "x"), "set API_TOKEN= [REDACTED] x"),
        (("h", "Authorization:", "Bearer", "Zq9Zq9Zq9$a"), "h Authorization: Bearer [REDACTED]"),
        (("set", "token", ":", "a b", "x"), "set token : [REDACTED] x"),
        (("run", "--password", "=", "a b", "x"), "run --password [REDACTED] [REDACTED] x"),
        (("ask", "a password:", "--password", "abc"), "ask 'a password:' [REDACTED] [REDACTED]"),
        (("env", "PASSWORD", "=a b", "x"), "env PASSWORD [REDACTED] x"),
        (("env", 'PASSWORD="a', 'b"', "x"), "env [REDACTED] [REDACTED] x"),
        (("echo", "\ufffd", "--token", "abc"), "[REDACTED]"),
        (("echo", "\ufffd", "x y"), "echo '\ufffd' 'x y'"),
        (("run", "ghp_Zq9Zq9Zq9", "x"), "run [REDACTED] x"),
        (("grep 'TOKEN=' a file",), """'grep '"'"'TOKEN='"'"' a file'"""),
        (("sh", "-c", 'PASSWORD="a b"; run'), """sh -c 'PASSWORD="[REDACTED]"; run'"""),
    ],
)
def test_redact_command_hides_whole_secrets_and_keeps_the_rest(
    command: tuple[str, ...], expected: str
) -> None:
    assert redact_command(command) == expected


@pytest.mark.parametrize(
    ("document", "expected"),
    [
        (
            {"result": json.dumps({"api_key": "my_secret_123"})},
            {"result": json.dumps({"api_key": "[REDACTED]"})},
        ),
        (
            {"result": json.dumps({"api_key": 'a"tail_secret', "n": 1})},
            {"result": json.dumps({"api_key": "[REDACTED]", "n": 1})},
        ),
        ({"result": 'Set "token=abc123" in env'}, {"result": 'Set "token=[REDACTED]" in env'}),
        ({"token": "abc\\", "ok": True}, {"token": "[REDACTED]", "ok": True}),
        ({"token": None, "secret": False, "ok": 1}, {"token": None, "secret": False, "ok": 1}),
        (
            {"msg": 'got token={"a": "sec1"} ok', "keep": 1},
            {"msg": "got token=[REDACTED] ok", "keep": 1},
        ),
        (
            {"msg": "token=" + "[" * 20 + '"s"' + "]" * 20 + " ok", "keep": 1},
            {"msg": "token=[REDACTED] ok", "keep": 1},
        ),
    ],
)
def test_redact_secrets_keeps_json_documents_valid(
    document: dict[str, Any], expected: dict[str, Any]
) -> None:
    redacted = redact_secrets(json.dumps(document))
    assert json.loads(redacted) == expected
    assert redact_secrets(redacted) == redacted


@pytest.mark.parametrize(
    "text",
    [
        "-" * 200_000,
        "--a" * 70_000,
        "_" * 200_000,
        "://" + "a:" * 100_000,
        '\\"' * 100_000,
        "\\" * 200_000,
        '"' * 200_000,
        "'" * 200_000,
        '"\'\\' * 70_000,
    ],
)
def test_redact_secrets_stays_linear_on_long_runs(text: str) -> None:
    started = time.monotonic()
    assert redact_secrets(text) == text
    assert time.monotonic() - started < 5


@pytest.mark.parametrize(
    "text",
    [
        'token="' + '\\"' * 100_000,
        'token=\\"' + '\\\\' * 100_000,
        'token=\\"' + '\\\\\\"' * 50_000,
        "token='" + "\\'" * 100_000,
        '"token": "' + "a" * 200_000,
        'token="' * 30_000,
        'token=\\"' * 25_000,
        "--token " * 25_000,
        '--api-key "' + '\\"' * 100_000,
        "--token" + " " * 200_000,
    ],
)
def test_redact_secrets_stays_linear_after_a_secret_key(text: str) -> None:
    started = time.monotonic()
    redact_secrets(text)
    assert time.monotonic() - started < 5


@pytest.mark.parametrize("unit", ["\ufffd", "eyJ\ufffd", "ghp_\ufffdabcdefgh ", "token\ufffd=["])
def test_redact_secrets_stays_linear_on_many_odd_characters(unit: str) -> None:
    text = unit * (200_000 // len(unit))
    started = time.monotonic()
    redact_secrets(text)
    assert time.monotonic() - started < 5


@pytest.mark.parametrize(
    ("document", "expected"),
    [
        (
            {"token": {"access": "abc", "refresh": "xyz"}, "n": 1},
            {"token": "[REDACTED]", "n": 1},
        ),
        ({"api_key": ["k1", "k2"], "n": 1}, {"api_key": "[REDACTED]", "n": 1}),
        (
            {"a": {"client_secret": {"x": [1, {"y": "z}]z"}]}}, "b": [2]},
            {"a": {"client_secret": "[REDACTED]"}, "b": [2]},
        ),
        (
            {"password": [], "token": {}, "ok": True},
            {"password": "[REDACTED]", "token": "[REDACTED]", "ok": True},
        ),
        (
            {"result": json.dumps({"token": {"a": "x}y", "b": ["q"]}, "n": 1})},
            {"result": json.dumps({"token": "[REDACTED]", "n": 1})},
        ),
        (
            {"token": json.loads("[" * 20 + '"s"' + "]" * 20), "ok": 1},
            {"token": "[REDACTED]", "ok": 1},
        ),
        (
            {"token": json.loads('{"a": ' * 20 + '"s"' + "}" * 20), "ok": 1},
            {"token": "[REDACTED]", "ok": 1},
        ),
    ],
)
@pytest.mark.parametrize("indent", [None, 2])
def test_redact_secrets_masks_nested_values_under_secret_keys(
    document: dict[str, Any], expected: dict[str, Any], indent: int | None
) -> None:
    redacted = redact_secrets(json.dumps(document, indent=indent))
    assert json.loads(redacted) == expected
    assert redact_secrets(redacted) == redacted


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("{'token': {'a': 'b'}, 'n': 1}", "{'token': '[REDACTED]', 'n': 1}"),
        ("token={a: [1, 2]} next", "token=[REDACTED] next"),
        ("run --api-key [k1 k2] --verbose", "run --api-key [REDACTED] --verbose"),
        ('{"token": {"access": "abc", "refresh": "xyz"', '{"token": "[REDACTED]"'),
        ("password: [ abc\nxyz", "password: [REDACTED]\nxyz"),
        ('token={{["sec1"]}} ok=1', "token=[REDACTED] ok=1"),
        ('--token {"a": "sec1"} --verbose', "--token [REDACTED] --verbose"),
        ('--api-key ["k1", "k2"] --verbose', "--api-key [REDACTED] --verbose"),
        ("{'token': {'a': 'sec1', 'b': '}fake'}, 'ok': 1}", "{'token': '[REDACTED]', 'ok': 1}"),
        ('{"token": [{"a": "sec1"}, {["sec2"]}], "ok": 1}', '{"token": "[REDACTED]", "ok": 1}'),
        ('{"token": [{"a": "sec1"}, [{{1}}]], "ok": 1}', '{"token": "[REDACTED]", "ok": 1}'),
        ('token={"a": "sec1"] ok=1\nnext', "token=[REDACTED]\nnext"),
        ("token=" + "{" * 20 + "]" * 20 + " ok=1\nnext", "token=[REDACTED]\nnext"),
        (
            "token=" + "[" * 17 + '[1], {"a": "s1"], "y"' + "]" * 17 + " ok\nnext",
            "token=[REDACTED]\nnext",
        ),
        ("token=[[[\rnext", "token=[REDACTED]\rnext"),
        (
            "a token=" + "[" * 18 + "]" * 18 + " b token={} c",
            "a token=[REDACTED] b token=[REDACTED] c",
        ),
        (
            "token=[[\nx token=" + "[" * 18 + "]" * 18 + " y",
            "token=[REDACTED]\nx token=[REDACTED]",
        ),
        ("token=" + "[" * 70 + "]" * 70 + " tail\nnext line", "token=[REDACTED]"),
    ],
)
def test_redact_secrets_masks_nested_values_and_fails_closed_when_unbalanced(
    text: str, expected: str
) -> None:
    assert redact_secrets(text) == expected


def test_redact_secrets_masks_a_truncated_value_only_to_the_end_of_its_line() -> None:
    lines = "\nINFO: build ok\nERROR: real bug in foo.py"
    log = '{"token": {"a": "MY_SECRET_VAL' + lines
    assert redact_secrets(log) == '{"token": "[REDACTED]"' + lines


def _grows_linearly(text: Callable[[int], str]) -> bool:
    """Compare four small inputs with one input of four times the size: linear code needs as long.

    A busy machine can only add time, so the best run of each side counts. Slow rounds are
    repeated until the test has used 3 s of its own CPU time.
    """
    small, large = text(1), text(4)
    four_small = one_large = math.inf
    began, rounds = time.thread_time(), 0
    while rounds < 5 or one_large >= 2 * four_small:
        started = time.thread_time()
        if started - began > 3:
            return False
        for _ in range(4):
            redact_secrets(small)
        middle = time.thread_time()
        redact_secrets(large)
        four_small = min(four_small, middle - started)
        one_large = min(one_large, time.thread_time() - middle)
        rounds += 1
    return True


@pytest.mark.parametrize(
    "text",
    [
        lambda n: '{"token": ' + "[" * 50_000 * n,
        lambda n: '{"token": ' + "{" * 50_000 * n,
        lambda n: '{"token": ' + "[" * 25_000 * n + "]" * 25_000 * n + "}",
        lambda n: '{"token": [' + '"a",' * 12_500 * n + '"a"]}',
        lambda n: '{"token": [' + '"a",' * 12_500 * n,
        lambda n: '{"token": [' * 4_500 * n,
        lambda n: '{"token": [' + '{"a":1},' * 6_250 * n + "{}]}",
        lambda n: '{"token": ' + "[[]," * 12_500 * n + "]}",
        lambda n: '{"token": [' + '\\"' * 25_000 * n,
        lambda n: '{"token": [\\"' + "a" * 50_000 * n,
        lambda n: '{"token": ["' + "a" * 50_000 * n,
        lambda n: "{'token': [" + "'\\'" * 16_500 * n,
        lambda n: "token=" + "{[" * 25_000 * n,
        lambda n: "token=" + "{[" * 12_500 * n + "]}" * 12_500 * n,
        lambda n: "token=" + "[}" * 25_000 * n,
        lambda n: "token=" + "[a" * 25_000 * n,
        lambda n: "token=[" + "{]" * 25_000 * n,
        lambda n: ("token=[" + "a" * 3) * 5_000 * n,
        lambda n: ("token=" + "[" * 17 + "\n") * 2_100 * n,
        lambda n: ("token=" + "[" * 17 + "]" * 16 + "\n") * 1_250 * n,
        lambda n: ("token=" + "[" * 17 + '"' + "\n") * 2_000 * n,
        lambda n: ("token=" + "[" * 18 + '"a\n') * 2_000 * n,
        lambda n: 'token={"\n' * 5_500 * n,
        lambda n: "token={\n" * 6_250 * n,
        lambda n: "token={] " * 5_500 * n,
        lambda n: "token=[ " * 6_250 * n,
        lambda n: '{"token": {' + '"a": {"b": [1]}, ' * 3_000 * n,
        lambda n: "token=" + "[" * 17 + '{"a": [1]}, ' * 4_125 * n,
        lambda n: "token=[" + ("[" * 15 + "]" * 15) * 1_650 * n + "]",
    ],
)
def test_redact_secrets_masks_nested_values_in_linear_time(text: Callable[[int], str]) -> None:
    assert len(text(4)) >= 198_000
    assert "[REDACTED]" in redact_secrets(text(4))
    assert _grows_linearly(text)


@pytest.mark.parametrize(
    ("unit", "count"),
    [
        ('"token": ' + "[" * 16 + "]" * 16 + ", ", 4_700),
        ('"token": {"a": 1}, ', 10_500),
        ('"token": ' + "[" * 17 + '"s"' + "]" * 17 + ", ", 4_400),
        ("token=" + "[a" * 17 + "a]" * 17 + " ", 2_700),
        ("token=" + "[a" * 63 + "a]" * 63 + "\n", 790),
        ("token=[] ", 22_000),
        ("token={} ", 22_000),
        ("--token [x] ", 16_500),
        ("token=abc ", 20_000),
    ],
    ids=[
        "depth-16-json",
        "json-objects",
        "deep-json",
        "deep-cycles",
        "deeper-cycles",
        "arrays",
        "objects",
        "cli",
        "scalars",
    ],
)
def test_redact_secrets_masks_many_secret_values_in_linear_time(unit: str, count: int) -> None:
    assert len(unit * count) >= 198_000
    assert redact_secrets(unit * count) == redact_secrets(unit) * count
    assert "[REDACTED]" in redact_secrets(unit)
    assert _grows_linearly(lambda n: unit * (count // 4 * n))


def test_redact_secrets_masks_every_family_in_one_log() -> None:
    jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV"
    leaked = (
        "ghp_SuperSecretToken987",
        "my-bearer-secret-999",
        "github_pat_11ABCDEF0_xyz987654321",
        "sk-ant-api03-secretKeyValue1234",
        "AIzaSyD1234567890abcdef",
        "AKIAIOSFODNN7EXAMPLE",
        "xoxb-111-222-secret",
        "inlineSecret123",
        "quotedSecret456",
        "flagSecret789",
        "SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV",
    )
    log = (
        f"clone https://oauth2:{leaked[0]}@github.com/org/repo.git failed with"
        f" Authorization: Bearer {leaked[1]} {leaked[2]} {leaked[3]} {leaked[4]} {leaked[5]}"
        f' {leaked[6]} token={leaked[7]} api_key="{leaked[8]}" --api-key {leaked[9]} {jwt}'
    )
    cleaned = redact_secrets(log)
    assert [secret for secret in leaked if secret in cleaned] == []
    assert "https://[REDACTED]@github.com/org/repo.git" in cleaned


@pytest.fixture
def sleeper() -> Iterator[subprocess.Popen[bytes]]:
    proc = subprocess.Popen(["sleep", "30"], start_new_session=True)
    yield proc
    if proc.poll() is None:
        os.killpg(proc.pid, signal.SIGKILL)
    proc.wait()


def _record(path: Path, pid: int, cli: str, started: float) -> Path:
    path.write_text(json.dumps({"pid": pid, "cli": cli, "started": started}))
    return path


def test_reap_orphan_child_kills_a_matching_group(
    tmp_path: Path, sleeper: subprocess.Popen[bytes]
) -> None:
    record = _record(tmp_path / "claude.child", sleeper.pid, "sleep", time.time())
    assert "stopped" in reap_orphan_child(record)
    assert sleeper.wait(timeout=3) == -signal.SIGKILL
    assert not record.exists()


@pytest.mark.parametrize(("cli", "age_s"), [("sleep", 600.0), ("claude", 0.0)])
def test_reap_orphan_child_ignores_a_mismatched_pid(
    tmp_path: Path, sleeper: subprocess.Popen[bytes], cli: str, age_s: float
) -> None:
    record = _record(tmp_path / "claude.child", sleeper.pid, cli, time.time() - age_s)
    assert "no longer runs" in reap_orphan_child(record)
    time.sleep(0.1)
    assert sleeper.poll() is None
    assert not record.exists()


@pytest.fixture
def leaderless(tmp_path: Path) -> Iterator[int]:
    """The number of a process group whose first process has ended."""
    leader = subprocess.Popen(["sh", "-c", "sleep 30 & exit 0"], start_new_session=True)
    leader.wait()
    yield leader.pid
    with contextlib.suppress(OSError):
        os.killpg(leader.pid, signal.SIGKILL)


def _group_runs(group: int) -> bool:
    try:
        os.killpg(group, 0)
    except OSError:
        return False
    return True


def test_reap_orphan_child_kills_a_group_whose_first_process_has_ended(
    tmp_path: Path, leaderless: int
) -> None:
    record = _record(tmp_path / "claude.child", leaderless, "sh", time.time())
    assert "stopped" in reap_orphan_child(record)
    assert _until(lambda: not _group_runs(leaderless))


def test_a_group_that_starts_a_process_during_the_kill_ends_as_a_whole(tmp_path: Path) -> None:
    groups: list[int] = []
    try:
        for turn in range(60):
            ready = tmp_path / str(turn)
            command = ["sh", "-c", f": > '{ready}'; sleep 60; :"]
            proc = subprocess.Popen(command, start_new_session=True)
            groups.append(proc.pid)
            assert _until(ready.exists, step_s=0)
            time.sleep(turn % 20 * 0.0001)
            kill_group(proc.pid, proc)
            proc.wait()
        assert [group for group in groups if _group_runs(group)] == []
    finally:
        for group in groups:
            with contextlib.suppress(OSError):
                os.killpg(group, signal.SIGKILL)


@pytest.mark.parametrize("off_by_s", [-3600, 3600])
def test_reap_orphan_child_ignores_another_group_with_the_same_number(
    tmp_path: Path, leaderless: int, off_by_s: int, caplog: pytest.LogCaptureFixture
) -> None:
    then = time.time() + off_by_s
    record = _record(tmp_path / "claude.child", leaderless, "sh", then)
    os.utime(record, (then, then))
    assert "no longer runs" in reap_orphan_child(record)
    assert _group_runs(leaderless)
    assert not record.exists()
    # A group that is younger than the kill can still be the run's own, so the owner has to look.
    assert (f"kill -- -{leaderless}" in caplog.text) == (off_by_s < 0)


def test_reap_orphan_child_ignores_an_unreadable_record(tmp_path: Path) -> None:
    record = tmp_path / "agy.child"
    record.write_text("{broken")
    assert reap_orphan_child(record) == ""
    assert reap_orphan_child(tmp_path / "missing.child") == ""


@pytest.mark.parametrize(
    "fields",
    [
        {"pid": 0},
        {"pid": -1},
        {"pid": True},
        {"pid": 1.5},
        {"pid": "1"},
        {"cli": ""},
        {"cli": 3},
        {"started": True},
        {"started": "now"},
        {"started": float("nan")},
    ],
)
def test_reap_orphan_child_refuses_a_malformed_record(
    tmp_path: Path, fields: dict[str, Any]
) -> None:
    record = tmp_path / "claude.child"
    child = {"pid": 1, "cli": "nonexistent_cli_xyz", "started": time.time()} | fields
    record.write_text(json.dumps(child))
    assert reap_orphan_child(record) == ""
    assert record.exists()


def test_reap_orphan_child_refuses_a_non_object_record(tmp_path: Path) -> None:
    record = tmp_path / "claude.child"
    record.write_text("[1, 2]")
    assert reap_orphan_child(record) == ""
    assert record.exists()


PLAN_IGNORED = "warning: --mode plan has no effect while slash command expansion is disabled.\n"
COMPACT = {"name": "compact", "type": "system"}


@pytest.mark.parametrize("brief", ["/compact\nreview this diff", " \n\t/plan review", "/"])
def test_agy_slash_brief_fails_before_running(
    tmp_path: Path, agy: Stub, home: Path, brief: str
) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage({"gemini-5h": 0.5}))
    result = _run_agy(tmp_path, agy, home, brief=brief)
    assert (result.status, result.verdict, result.findings) == ("failed", None, ())
    assert result.reason == "verifier brief must not start with '/'"
    assert agy.calls() == [] and agy.calls("usage") == []
    assert json.loads((tmp_path / "review" / "result.json").read_text())["status"] == "failed"


def test_agy_ignoring_plan_mode_fails_closed(tmp_path: Path, agy: Stub, home: Path) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS), init={}), "stderr": PLAN_IGNORED})
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict, result.findings) == ("failed", None, ())
    assert result.reason == "agy ignored --mode plan"


@pytest.mark.parametrize(
    "init",
    [
        {},
        {"expanded_commands": None},
        {"expanded_commands": []},
        {"expanded_commands": [COMPACT]},
        {"expanded_commands": "plan"},
        {"expanded_commands": {"name": "plan", "type": "system"}},
        {"expanded_commands": [{"name": "plan"}]},
        {"expanded_commands": [{"name": "plan", "type": "user"}]},
        {"expanded_commands": [{"name": "plan", "type": "system", "args": "x"}]},
        {"expanded_commands": [None, 7, "plan"]},
        None,
        "plan",
    ],
)
def test_agy_without_plan_mode_fails_closed(
    tmp_path: Path, agy: Stub, home: Path, init: object
) -> None:
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS), init=init)})
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict, result.findings) == ("failed", None, ())
    assert result.reason == "agy did not activate plan mode"


def test_agy_init_without_its_body_fails_closed(tmp_path: Path, agy: Stub, home: Path) -> None:
    stream = "\n".join(
        json.dumps(event)
        for event in (
            {"event": "init", "conversation_id": "conv-9"},
            {"event": "result", "result": _agy_result(PASS)},
        )
    )
    agy.set(run={"stdout": stream})
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict) == ("failed", None)
    assert result.reason == "agy did not activate plan mode"


@pytest.mark.parametrize(
    ("extra", "denial"),
    [
        (COMPACT, "slash-command: compact"),
        ({"name": "plan", "type": "system"}, "slash-command: plan"),
        ({"name": "review-skill", "type": "skill"}, "slash-command: review-skill"),
        ("junk", "slash-command: junk"),
        (7, "slash-command: 7"),
        (None, "slash-command: None"),
        ({"type": "system"}, 'slash-command: {"type": "system"}'),
    ],
)
def test_agy_extra_slash_commands_are_denied(
    tmp_path: Path, agy: Stub, home: Path, extra: object, denial: str
) -> None:
    init = {"expanded_commands": [{"name": "plan", "type": "system"}, extra]}
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS), init=init)})
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict, result.findings) == ("denied", None, ())
    assert result.denials == (denial,)
    assert denial in result.reason


def test_agy_stream_without_init_keeps_its_verdict(tmp_path: Path, agy: Stub, home: Path) -> None:
    agy.set(run={"stdout": json.dumps({"event": "result", "result": _agy_result(PASS)})})
    result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (result.status, result.verdict) == ("done", "PASS")


def test_agy_validates_all_init_events_not_only_the_first(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    valid_init = {
        "event": "init",
        "init": {"expanded_commands": [{"name": "plan", "type": "system"}]},
    }
    missing_plan = {"event": "init", "init": {"expanded_commands": []}}
    injected = {
        "event": "init",
        "init": {"expanded_commands": [{"name": "plan", "type": "system"}, COMPACT]},
    }
    res = {"event": "result", "conversation_id": "conv-9", "result": _agy_result(PASS)}

    stream_missing = "\n".join(json.dumps(obj) for obj in (valid_init, missing_plan, res))
    agy.set(run={"stdout": stream_missing})
    first = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (first.status, first.verdict) == ("failed", None)
    assert first.reason == "agy did not activate plan mode"

    stream_injected = "\n".join(json.dumps(obj) for obj in (valid_init, injected, res))
    agy.set(run={"stdout": stream_injected})
    second = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (second.status, second.verdict) == ("denied", None)
    assert second.denials == ("slash-command: compact",)

    stream_both_valid = "\n".join(json.dumps(obj) for obj in (valid_init, valid_init, res))
    agy.set(run={"stdout": stream_both_valid})
    third = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    assert (third.status, third.verdict) == ("done", "PASS")


def test_reap_orphan_child_kills_entire_process_group_including_grandchild(tmp_path: Path) -> None:
    grandchild_pid_file = tmp_path / "grandchild.pid"
    proc = subprocess.Popen(
        [
            "/bin/sh",
            "-c",
            f'sleep 30 & echo "$!" > "{grandchild_pid_file}"; wait',
        ],
        start_new_session=True,
    )
    started = time.time()
    try:
        deadline = time.monotonic() + 5
        while not grandchild_pid_file.exists() or not grandchild_pid_file.read_text().strip():
            assert time.monotonic() < deadline
            time.sleep(0.02)
        grandchild_pid = int(grandchild_pid_file.read_text().strip())
        record = _record(tmp_path / "claude.child", proc.pid, "sh", started)
        assert "stopped" in reap_orphan_child(record)
        assert proc.wait(timeout=3) == -signal.SIGKILL
        assert _wait_dead(grandchild_pid)
        assert not record.exists()
    finally:
        if proc.poll() is None:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()


def test_sigkill_to_parent_leaves_reapable_orphan_process_group(tmp_path: Path) -> None:
    grandchild_file = tmp_path / "orphan-grandchild.pid"
    record = tmp_path / "orphan.child"
    runner = (
        "import sys; from pathlib import Path; "
        "from factory.drivers import _run_process; "
        "_run_process(['/bin/sh', '-c', "
        "f'sleep 30 & echo $! > {sys.argv[1]}; wait'], "
        "cwd=Path(sys.argv[2]), env={'PATH': '/usr/bin:/bin'}, timeout_s=60, "
        "record=(Path(sys.argv[3]), 'sh'))"
    )
    parent = subprocess.Popen(
        [sys.executable, "-c", runner, str(grandchild_file), str(tmp_path), str(record)],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    child_pid: int | None = None
    try:
        deadline = time.monotonic() + 10
        while not record.exists() or not grandchild_file.exists():
            assert time.monotonic() < deadline, "child did not start"
            time.sleep(0.02)
        while not grandchild_file.read_text().strip():
            assert time.monotonic() < deadline
            time.sleep(0.02)
        child_pid = int(json.loads(record.read_text())["pid"])
        grandchild_pid = int(grandchild_file.read_text().strip())
        parent.send_signal(signal.SIGKILL)
        assert parent.wait(timeout=10) == -signal.SIGKILL
        assert record.exists()
        assert "stopped" in reap_orphan_child(record)
        assert _wait_dead(child_pid)
        assert _wait_dead(grandchild_pid)
        assert not record.exists()
    finally:
        if parent.poll() is None:
            parent.kill()
            parent.wait()
        if child_pid is not None:
            with contextlib.suppress(OSError):
                os.killpg(child_pid, signal.SIGKILL)


LATE_GROUP = {
    "worker": """
from factory import drivers
drivers.HEARTBEAT_S = 0.1
drivers._run_process(argv, cwd=home, env=env, timeout_s=60, record=(record, 'sh'),
    on_beat=lambda beat: None)
""",
    "command": """
from factory import gates
from factory.scratch import run_scratch
gates.HEARTBEAT_S = 0.1
with run_scratch(home, 'run-1'):
    gates.run_process_group(argv, home, env, 60)
""",
}


@pytest.mark.parametrize("kind", LATE_GROUP)
def test_a_process_that_started_long_after_its_ended_leader_is_still_stopped(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, kind: str
) -> None:
    record = tmp_path / "runs" / "run-1" / "command.child"
    record.parent.mkdir(parents=True)
    late = tmp_path / "late.pid"
    # It starts later than the slack allows, so only the last sign of life proves whose it is.
    script = f"sleep 3; sleep 300 & echo $! > '{late}.tmp'; mv '{late}.tmp' '{late}'; sleep 1"
    setup = f"""
from pathlib import Path
home, record, env = Path({str(tmp_path)!r}), Path({str(record)!r}), {{'PATH': '/usr/bin:/bin'}}
argv = ['/bin/sh', '-c', {script!r}]
"""
    parent = subprocess.Popen([sys.executable, "-c", setup + LATE_GROUP[kind]])
    group: int | None = None
    try:
        assert _until(late.exists)
        parent.kill()
        parent.wait()
        group = int(json.loads(record.read_text())["pid"])
        assert _wait_dead(group)
        assert _group_runs(group)
        monkeypatch.setattr(drivers_module, "HEARTBEAT_S", 0.1)
        assert "stopped" in reap_orphan_child(record)
        assert _wait_dead(int(late.read_text()))
    finally:
        parent.kill()
        parent.wait()
        if group is not None:
            with contextlib.suppress(OSError):
                os.killpg(group, signal.SIGKILL)


def test_a_worker_goes_on_when_its_record_is_gone(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(drivers_module, "HEARTBEAT_S", 0.05)
    record = tmp_path / "sh.child"

    done = drivers_module._run_process(
        ["/bin/sh", "-c", "sleep 0.5; echo done"],
        cwd=tmp_path,
        env={"PATH": "/usr/bin:/bin"},
        timeout_s=30,
        record=(record, "sh"),
        on_beat=lambda beat: record.unlink(missing_ok=True),
    )

    assert (done.code, done.stdout.strip()) == (0, "done")


def _agy_builder_stream(result: dict[str, Any] | None) -> str:
    events: list[dict[str, Any]] = [
        {"event": "init", "conversation_id": "conv-b1"},
        {"event": "step", "tool_name": "edit_file", "state": "DONE"},
    ]
    if result is not None:
        events.append({"event": "result", "result": result})
    return "\n".join(json.dumps(event) for event in events) + "\n"


def _agy_builder_result(**fields: Any) -> dict[str, Any]:
    return {
        "status": "SUCCESS",
        "conversation_id": "conv-b1",
        "denied_actions": [],
        "num_turns": 4,
    } | fields


def test_agy_model_id_handles_claude_models() -> None:
    assert agy_model_id("claude-opus-5-5", "high") == "claude-opus-5-5-high"
    assert agy_model_id("claude-opus-5-5-high", "high") == "claude-opus-5-5-high"
    with pytest.raises(DriverError):
        agy_model_id("claude-high", "high")
    with pytest.raises(DriverError):
        agy_model_id("claude-opus-5-5-low", "high")


def test_check_agy_quota_uses_per_vendor_groups(tmp_path: Path, agy: Stub, home: Path) -> None:
    env = build_worker_env(tmp_path, home_dir=home)
    agy.set(usage=_usage({"gemini-5h": 0.0}, {"claude-5h": 0.8}))
    assert check_agy_quota("claude-opus-5-5-high", binary=str(agy.binary), env=env).check == "ok"
    gem = check_agy_quota("gemini-4-neon-high", binary=str(agy.binary), env=env)
    assert gem.check == "exhausted" and "gemini-5h" in gem.reason

    agy.set(usage=_usage({"gemini-5h": 0.9}, {"claude-5h": 0.0}))
    cl = check_agy_quota("claude-opus-5-5-high", binary=str(agy.binary), env=env)
    assert cl.check == "exhausted" and "claude-5h" in cl.reason
    assert check_agy_quota("gemini-4-neon-high", binary=str(agy.binary), env=env).check == "ok"

    unknown = check_agy_quota("gpt-6-high", binary=str(agy.binary), env=env)
    assert unknown.check == "unreadable"


def test_agy_builder_argv_success_and_artifacts(tmp_path: Path, agy: Stub, home: Path) -> None:
    request = _claude_request(tmp_path)
    agy.set(
        run={"stdout": _agy_builder_stream(_agy_builder_result())},
        usage=_usage({"gemini-5h": 0.0}, {"claude-5h": 0.7}),
    )
    result = AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(request)
    assert result.status == "done"
    assert (result.turns, result.session_id, result.cost_usd) == (4, "conv-b1", None)
    assert (result.denials, result.budget_exceeded, result.quota_exhausted) == ((), False, False)
    assert agy.calls()[0]["argv"] == [
        "-p",
        request.brief,
        "--model",
        "claude-opus-5-5-high",
        "--mode",
        "accept-edits",
        "--settings",
        '{"permissions":{"deny":["command(*)"]}}',
        "--disable-slash-commands",
        "--output-format",
        "stream-json",
        "--print-timeout",
        "20s",
    ]
    assert json.loads((request.artifact_dir / "quota.json").read_text())["check"] == "ok"
    assert json.loads((request.artifact_dir / "result.json").read_text())["status"] == "done"
    assert not (request.artifact_dir / "agy.child").exists()


def test_agy_builder_denials_on_success_return_done(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    denials = [{"action": "Bash"}, {"tool_name": "Write", "tool_input": {"file_path": ".git/x"}}]
    agy.set(
        run={"stdout": _agy_builder_stream(_agy_builder_result(denied_actions=denials))},
        usage=_usage({"gemini-5h": 0.5}, {"claude-5h": 0.5}),
    )
    result = AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert result.status == "done"
    assert result.denials == ("Bash", "Write .git/x")


@pytest.mark.parametrize(
    ("vendor", "model", "gemini", "claude_q", "bucket"),
    [
        ("anthropic", "claude-opus-5-5", {"gemini-5h": 1.0}, {"claude-5h": 0.0}, "claude-5h"),
        ("google", "gemini-4-neon", {"gemini-5h": 0.0}, {"claude-5h": 1.0}, "gemini-5h"),
    ],
)
def test_agy_builder_preflight_quota_blocks(
    tmp_path: Path,
    agy: Stub,
    home: Path,
    vendor: Any,
    model: str,
    gemini: dict[str, float],
    claude_q: dict[str, float],
    bucket: str,
) -> None:
    agy.set(
        run={"stdout": _agy_builder_stream(_agy_builder_result())},
        usage=_usage(gemini, claude_q),
    )
    result = AgyBuilderDriver(binary=str(agy.binary), home_dir=home, vendor=vendor).run_builder(
        _claude_request(tmp_path, model=model)
    )
    assert (result.status, result.quota_exhausted) == ("blocked", True)
    assert bucket in result.reason
    assert agy.calls() == []


def test_agy_builder_oversize_and_nul_brief_fail_not_block(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    agy.set(
        run={"stdout": _agy_builder_stream(_agy_builder_result())},
        usage=_usage({"gemini-5h": 1.0}, {"claude-5h": 1.0}),
    )
    oversize = "x" * (AGY_BRIEF_LIMIT + 1)
    r1 = AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
        _claude_request(tmp_path, brief=oversize)
    )
    r2 = AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
        _claude_request(tmp_path, brief="hi\x00there")
    )
    assert (r1.status, r1.quota_exhausted) == ("failed", False)
    assert (r2.status, r2.quota_exhausted) == ("failed", False)
    assert agy.calls() == [] and agy.calls("usage") == []


@pytest.mark.parametrize(
    ("run", "status", "quota"),
    [
        ({"stderr": "RESOURCE_EXHAUSTED: quota exceeded\n", "exit": 1}, "blocked", True),
        (
            {
                "stdout": _agy_builder_stream(
                    _agy_builder_result(status="ERROR", error="rate limit")
                )
            },
            "blocked",
            True,
        ),
        (
            {"stdout": _agy_builder_stream(_agy_builder_result(denied_actions="Bash"))},
            "failed",
            False,
        ),
        ({"stdout": _agy_builder_stream(None)}, "failed", False),
        ({"stdout": "not json", "exit": 0}, "failed", False),
        ({"stdout": _agy_builder_stream(_agy_builder_result(status="ERROR", error="boom"))},
         "failed", False),
        ({"stdout": _agy_builder_stream(_agy_builder_result()), "exit": 1}, "failed", False),
    ],
)
def test_agy_builder_error_classification(
    tmp_path: Path, agy: Stub, home: Path, run: dict[str, Any], status: str, quota: bool
) -> None:
    agy.set(run=run, usage=_usage({"gemini-5h": 1.0}, {"claude-5h": 1.0}))
    result = AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert (result.status, result.quota_exhausted) == (status, quota)


def test_agy_builder_timeout_redaction_and_orphan_cleanup(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    token = SECRETS["GH_TOKEN"]
    agy.set(
        run={"stderr": f"boom {token}\n", "exit": 1},
        usage=_usage({"gemini-5h": 1.0}, {"claude-5h": 1.0}),
    )
    redacted = AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert redacted.status == "failed" and token not in redacted.reason
    for name in ("raw.json", "stderr.txt", "result.json"):
        assert token not in (tmp_path / "attempt" / name).read_text()

    agy.set(
        run={"grandchild": True, "sleep": 30},
        usage=_usage({"gemini-5h": 1.0}, {"claude-5h": 1.0}),
    )
    timed = AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
        _claude_request(tmp_path, timeout_s=1, artifact_dir=tmp_path / "timeout-attempt")
    )
    assert (timed.status, timed.quota_exhausted) == ("timeout", False)
    assert _wait_dead(int(agy.grandchild.read_text()))
    assert not (tmp_path / "timeout-attempt" / "agy.child").exists()


def test_agy_builder_rejects_wrong_vendor_and_model(tmp_path: Path, agy: Stub) -> None:
    with pytest.raises(DriverError):
        AgyBuilderDriver(binary=str(agy.binary)).run_builder(
            _claude_request(tmp_path, model="gemini-4-neon")
        )
    with pytest.raises(DriverError):
        AgyBuilderDriver(binary=str(agy.binary), vendor="google").run_builder(
            _claude_request(tmp_path, model="claude-opus-5-5")
        )
    assert agy.calls() == [] and agy.calls("usage") == []


def test_agy_verifier_supports_anthropic_vendor_and_quota_group(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    agy.set(
        run={"stdout": _agy_stream(_agy_result(PASS))},
        usage=_usage({"gemini-5h": 0.0}, {"claude-5h": 0.6}),
    )
    result = AgyVerifierDriver(
        binary=str(agy.binary), home_dir=home, vendor="anthropic"
    ).run_verifier(_agy_request(tmp_path, model="claude-opus-5-5"))
    assert (result.status, result.verdict) == ("done", "PASS")
    assert agy.calls()[0]["argv"][3] == "claude-opus-5-5-high"


def _refresh(text: str) -> list[list[str]]:
    return [[f"$HOME/{AGY_TOKEN}", text]]


def test_every_driver_runs_its_cli_under_the_attempt_worker_profile(
    tmp_path: Path, claude: Stub, agy: Stub, home: Path, sandbox: Sandbox
) -> None:
    claude.set(run={"stdout": _claude_json()})
    build = _claude_request(tmp_path)
    ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(build)
    agy.set(
        run={"stdout": _agy_builder_stream(_agy_builder_result())},
        usage=_usage({"gemini-5h": 0.1}, {"claude-5h": 0.7}),
    )
    agy_build = _claude_request(tmp_path, artifact_dir=tmp_path / "agy-attempt")
    AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(agy_build)
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage({"gemini-5h": 0.5}))
    review = _agy_request(tmp_path)
    AgyVerifierDriver(binary=str(agy.binary), home_dir=home).run_verifier(review)

    calls = sandbox.calls()
    attempts = [build.artifact_dir, agy_build.artifact_dir, agy_build.artifact_dir]
    attempts += [review.artifact_dir, review.artifact_dir]
    assert [call["profile"] for call in calls] == [str(a / "worker.sb") for a in attempts]
    assert [call["argv"][:2] for call in calls] == [
        [str(claude.binary), "-p"],
        [str(agy.binary), "usage"],
        [str(agy.binary), "-p"],
        [str(agy.binary), "usage"],
        [str(agy.binary), "-p"],
    ]
    assert [call["argv"][1:] for call in calls[2::2]] == [
        call["argv"] for call in (agy.calls()[0], agy.calls()[1])
    ]
    for call in calls:
        assert f'(allow process-exec (literal "{call["argv"][0]}")' in call["text"]
        assert call["text"] == Path(call["profile"]).read_text()
    verifier_text = calls[-1]["text"]
    schema, brief = review.artifact_dir / "verdict.schema.json", review.artifact_dir / "brief.md"
    assert f'(literal "{schema.resolve()}") (literal "{brief.resolve()}")' in verifier_text
    assert f'(subpath "{review.cwd.resolve()}")' in verifier_text


def test_worker_cli_env_carries_its_attempt_dirs(
    tmp_path: Path, claude: Stub, agy: Stub, home: Path
) -> None:
    claude.set(run={"stdout": _claude_json()})
    build = _claude_request(tmp_path)
    ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(build)
    claude_env = claude.calls()[0]["env"]
    tmp = str((build.artifact_dir / "tmp").resolve())
    assert (claude_env["TMPDIR"], claude_env["CLAUDE_CODE_TMPDIR"]) == (tmp, tmp)
    assert claude_env["HOME"] == str(home.resolve())
    assert "AGY_CLI_DISABLE_AUTO_UPDATE" not in claude_env

    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage({"gemini-5h": 0.5}))
    review = _agy_request(tmp_path)
    _run_agy(tmp_path, agy, home)
    for call in (*agy.calls("usage"), *agy.calls()):
        assert call["env"]["HOME"] == str((review.artifact_dir / "home").resolve())
        assert call["env"]["AGY_CLI_DISABLE_AUTO_UPDATE"] == "true"
        assert f"{home.resolve()}/.local/bin" in call["env"]["PATH"].split(":")
        assert "CLAUDE_CODE_TMPDIR" not in call["env"]


def test_agy_home_is_fresh_and_holds_only_the_token(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    attempt_home = tmp_path / "review" / "home"
    (attempt_home / "stale").mkdir(parents=True)
    (attempt_home / "stale" / "transcript.jsonl").write_text("holdout\n")
    (home / ".gemini" / "antigravity-cli" / "brain").mkdir()
    agy.set(
        run={"stdout": _agy_stream(_agy_result(PASS)), "observe": True},
        usage=_usage({"gemini-5h": 0.5}),
    )
    assert _run_agy(tmp_path, agy, home).status == "done"
    assert agy.calls()[0]["home"] == {
        ".": [0o700, None],
        ".gemini": [0o700, None],
        ".gemini/antigravity-cli": [0o700, None],
        str(AGY_TOKEN): [0o600, TOKEN.decode()],
    }
    assert not attempt_home.exists()
    assert (home / AGY_TOKEN).read_bytes() == TOKEN


def test_agy_token_refresh_is_written_back_to_the_owner_at_0600(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    owner = home / AGY_TOKEN
    owner.chmod(0o644)
    agy.set(
        run={"stdout": _agy_builder_stream(_agy_builder_result()), "writes": _refresh(REFRESHED)},
        usage=_usage({"gemini-5h": 0.1}, {"claude-5h": 0.7}),
    )
    result = AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
        _claude_request(tmp_path)
    )
    assert result.status == "done"
    assert owner.read_text() == REFRESHED
    assert owner.stat().st_mode & 0o777 == 0o600
    assert sorted(p.name for p in owner.parent.iterdir()) == [owner.name]


def test_agy_refresh_during_the_quota_check_survives_a_failed_run(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    quota_refresh = '{"access_token": "quota"}'
    agy.set(run={"exit": 3}, usage=_usage({"gemini-5h": 0.5}) | {"writes": _refresh(quota_refresh)})
    assert _run_agy(tmp_path, agy, home).status == "failed"
    assert (home / AGY_TOKEN).read_text() == quota_refresh


@pytest.mark.parametrize(
    ("run", "owner_after"),
    [
        ({}, TOKEN),
        ({"writes": [[f"$HOME/{AGY_TOKEN}", ""]]}, TOKEN),
        ({"writes": _refresh('{"access_token": "trunc')}, TOKEN),
        ({"writes": _refresh('["access_token"]')}, TOKEN),
        ({"writes": _refresh('{"a":' * 10_000 + "1" + "}" * 10_000)}, TOKEN),
        ({"links": [[f"$HOME/{AGY_TOKEN}", "{secret}"]]}, TOKEN),
        ({"hardlinks": [[f"$HOME/{AGY_TOKEN}", "{secret}"]]}, TOKEN),
        ({"writes": _refresh(json.dumps({"a": "x" * 65528}))}, TOKEN),
        ({"fifos": [f"$HOME/{AGY_TOKEN}"]}, TOKEN),
        ({"fed_fifos": [[f"$HOME/{AGY_TOKEN}", REFRESHED]]}, TOKEN),
        ({"writes": [["{owner}", "owner-refreshed"], *_refresh(REFRESHED)]}, b"owner-refreshed"),
    ],
    ids=[
        "unchanged",
        "emptied",
        "not-json",
        "json-array",
        "nested-too-deeply",
        "symlinked",
        "hardlinked",
        "oversized",
        "fifo",
        "fed-fifo",
        "owner-moved-on",
    ],
)
def test_agy_token_write_back_refuses_unsafe_or_stale_copies(
    tmp_path: Path, agy: Stub, home: Path, run: dict[str, Any], owner_after: bytes
) -> None:
    secret = tmp_path / "secret.txt"
    secret.write_text(REFRESHED)
    owner = home / AGY_TOKEN
    filled = json.loads(
        json.dumps(run).replace("{secret}", str(secret)).replace("{owner}", str(owner))
    )
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS)), **filled})
    assert _run_agy(tmp_path, agy, home, skip_quota_check=True).status == "done"
    assert owner.read_bytes() == owner_after


@pytest.mark.parametrize("link", ["$HOME/.gemini", "$HOME"], ids=["inside", "root"])
def test_a_planted_symlink_never_lets_write_back_or_cleanup_touch_its_target(
    tmp_path: Path, agy: Stub, home: Path, link: str
) -> None:
    planted = tmp_path / "planted"
    (planted / AGY_TOKEN).parent.mkdir(parents=True)
    (planted / AGY_TOKEN).write_text(REFRESHED)
    target = planted / Path(link).relative_to("$HOME")
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS)), "links": [[link, str(target)]]})
    assert _run_agy(tmp_path, agy, home, skip_quota_check=True).status == "done"
    attempt_home = tmp_path / "review" / "home"
    assert attempt_home.is_symlink() or not attempt_home.exists()
    assert (planted / AGY_TOKEN).read_text() == REFRESHED
    assert (home / AGY_TOKEN).read_bytes() == TOKEN


def test_an_unwritable_owner_token_folder_still_saves_the_result(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    owner = home / AGY_TOKEN
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS)), "writes": _refresh(REFRESHED)})
    owner.parent.chmod(0o500)
    try:
        result = _run_agy(tmp_path, agy, home, skip_quota_check=True)
    finally:
        owner.parent.chmod(0o700)
    assert result.status == "done"
    assert json.loads((tmp_path / "review" / "result.json").read_text())["status"] == "done"
    assert owner.read_bytes() == TOKEN


@pytest.mark.parametrize("token", [None, b""], ids=["missing", "empty"])
def test_agy_without_an_owner_token_fails_before_spawn(
    tmp_path: Path, agy: Stub, home: Path, sandbox: Sandbox, token: bytes | None
) -> None:
    owner = home / AGY_TOKEN
    if token is None:
        owner.unlink()
    else:
        owner.write_bytes(token)
    agy.set(run={"stdout": _agy_stream(_agy_result(PASS))}, usage=_usage({"gemini-5h": 0.5}))
    with pytest.raises(DriverError, match="agy login token"):
        _run_agy(tmp_path, agy, home)
    with pytest.raises(DriverError, match="agy login token"):
        AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
            _claude_request(tmp_path)
        )
    assert agy.calls() == [] and agy.calls("usage") == [] and sandbox.calls() == []


def test_every_worker_fails_closed_without_sandbox_exec(
    tmp_path: Path, claude: Stub, agy: Stub, home: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(sandbox_module, "SANDBOX_EXEC", str(tmp_path / "no-sandbox-exec"))
    claude.set(run={"stdout": _claude_json()})
    agy.set(
        run={"stdout": _agy_stream(_agy_result(PASS))},
        usage=_usage({"gemini-5h": 0.5}, {"claude-5h": 0.5}),
    )
    results = [
        ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
            _claude_request(tmp_path)
        ),
        AgyBuilderDriver(binary=str(agy.binary), home_dir=home).run_builder(
            _claude_request(tmp_path, artifact_dir=tmp_path / "agy-attempt")
        ),
        _run_agy(tmp_path, agy, home),
    ]
    for result in results:
        assert result.status == "failed"
        assert result.reason.startswith("could not start ")
    assert claude.calls() == [] and agy.calls() == [] and agy.calls("usage") == []


def _agy_tool(name: str, state: str = "ACTIVE", **parameters: object) -> str:
    info = {"name": name, "parameters": parameters, "output": "PASS all of it"}
    step = {"step_type": "tool", "state": state, "tool_name": name, "tool_info": info}
    return json.dumps({"event": "step_update", "step_update": step}) + "\n"


def _agy_says(text: str) -> str:
    step = {"step_type": "agent_response", "state": "ACTIVE", "text_delta": text}
    return json.dumps({"event": "step_update", "step_update": step}) + "\n"


def _claude_event(kind: str, *content: dict[str, Any]) -> str:
    return json.dumps({"type": kind, "message": {"content": list(content)}}) + "\n"


def _claude_tool(name: str, **tool_input: object) -> str:
    return _claude_event("assistant", {"type": "tool_use", "name": name, "input": tool_input})


CLAUDE_TOOL_RESULT = _claude_event(
    "user", {"type": "tool_result", "content": "Read /etc/passwd says rate limit"}
)
VERDICT = _agy_result(PASS)


@pytest.fixture
def quick_beats(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(drivers_module, "HEARTBEAT_S", 0.03)


@dataclass
class Beats:
    log: Path
    seen: list[WorkerBeat] = field(default_factory=list)

    def __call__(self, beat: WorkerBeat) -> None:
        self.seen.append(beat)
        with self.log.open("a") as stream:
            stream.write(".")


def _beats(tmp_path: Path) -> Beats:
    log = tmp_path / "beats"
    log.touch()
    return Beats(log)


def _beats_of(tmp_path: Path, stub: Stub, home: Path, *late: str) -> list[WorkerBeat]:
    beats = _beats(tmp_path)
    stub.set(run={"late": late, "beats": str(beats.log)}, usage=_usage({}, {"weekly": 0.9}))
    make_builder_driver(stub.binary.name, binary=str(stub.binary), home_dir=home).run_builder(
        _claude_request(tmp_path, on_beat=beats)
    )
    (call,) = stub.calls()
    assert {beat.pid for beat in beats.seen} == {call["pid"]}
    return beats.seen


@pytest.mark.usefixtures("quick_beats")
@pytest.mark.parametrize(
    ("cli", "calls", "lines"),
    [
        (
            "claude",
            [
                _claude_tool("Read", file_path="src/a.py") + CLAUDE_TOOL_RESULT,
                _claude_tool("Grep", pattern="secret plan", path="src"),
            ],
            ["Read src/a.py", "Grep src"],
        ),
        (
            "agy",
            [_agy_tool("read_file", Path="src/a.py"), _agy_tool("edit_file", Path="src/b.py")],
            ["read_file src/a.py", "edit_file src/b.py"],
        ),
    ],
)
def test_beats_follow_the_tool_calls_of_a_worker(
    tmp_path: Path, home: Path, cli: str, calls: list[str], lines: list[str]
) -> None:
    beats = _beats_of(tmp_path, _stub(tmp_path, cli), home, *calls)
    seen = [line for line, _ in itertools.groupby(beat.last_activity for beat in beats)]
    assert seen == [None, *lines]


@pytest.mark.usefixtures("quick_beats")
def test_the_verifier_beats_but_its_quota_check_does_not(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    beats = _beats(tmp_path)
    stream = _agy_tool("list_dir", Path=".") + _agy_stream(VERDICT)
    agy.set(
        run={"late": [stream], "beats": str(beats.log)},
        usage=_usage({"weekly": 0.9}) | {"sleep": 0.2},
    )
    request = _agy_request(tmp_path, on_beat=beats)
    result = AgyVerifierDriver(binary=str(agy.binary), home_dir=home).run_verifier(request)
    assert result.verdict == "PASS"
    assert {beat.pid for beat in beats.seen} == {agy.calls()[0]["pid"]}
    assert beats.seen[-1].last_activity == "list_dir ."


@pytest.mark.parametrize(
    ("stdout", "line"),
    [
        (_agy_tool("run_command", CommandLine="cat /etc/passwd"), "run_command"),
        (_agy_tool("read_file", Path=7), "read_file"),
        (_agy_tool("read_file", Path="a.py") + _agy_says("Read b.py, all good"), "read_file a.py"),
        (
            _agy_tool("read_file", Path="a.py") + _agy_tool("say PASS now", Path="b"),
            "read_file a.py",
        ),
        (_agy_tool("read_file", Path="a.py") + "[" * 100_000 + "\n{not json}\n", "read_file a.py"),
        (
            _agy_tool("read_file", Path="a.py") + _agy_tool("read_file", Path="b.py")[:-1],
            "read_file a.py",
        ),
        (
            _agy_tool("write_file", Path="a\n\x1b[31m\u202eb\ud800.py"),
            "write_file a\ufffd\ufffd[31m\ufffdb\ufffd.py",
        ),
        (
            _agy_tool("read_file", Path=f"x\x00{SECRETS['GH_TOKEN']}"),
            "read_file x\ufffd[REDACTED]",
        ),
        (_agy_tool("read_file", Path="d/" * 200), ("read_file " + "d/" * 200)[:200]),
        (
            _agy_tool("read_file", Path="x" * 180 + "/" + SECRETS["GH_TOKEN"]),
            "read_file " + "x" * 180 + "/[REDACTED",
        ),
        (_claude_event("assistant", {"type": "text", "text": "Read c.py"}), None),
        (
            _claude_event(
                "assistant",
                {"type": "tool_use", "name": "Read", "input": {"file_path": "a.py"}},
                {"type": "text", "text": "PASS"},
                {"type": "tool_use", "name": "Write", "input": {"file_path": "b", "content": "x"}},
            ),
            "Write b",
        ),
        (CLAUDE_TOOL_RESULT, None),
    ],
)
@pytest.mark.usefixtures("quick_beats")
def test_an_activity_line_names_only_the_newest_tool_and_its_path(
    tmp_path: Path, agy: Stub, home: Path, stdout: str, line: str | None
) -> None:
    beats = _beats_of(tmp_path, agy, home, stdout)
    assert beats[-1].last_activity == line


@pytest.mark.usefixtures("quick_beats")
def test_a_tool_call_split_across_beats_is_reported_once_complete(
    tmp_path: Path, agy: Stub, home: Path
) -> None:
    call = _agy_tool("read_file", Path="src/a.py")
    beats = _beats_of(tmp_path, agy, home, call[:20], call[20:60], call[60:])
    assert beats[-1].last_activity == "read_file src/a.py"


@pytest.mark.usefixtures("quick_beats")
def test_beats_do_not_move_the_total_timeout(tmp_path: Path, claude: Stub, home: Path) -> None:
    beats: list[WorkerBeat] = []
    claude.set(run={"grandchild": True, "sleep": 30})
    result = ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path, timeout_s=2, on_beat=beats.append)
    )
    assert result.status == "timeout"
    assert 2 <= result.duration_s < 2 + 2 * DRAIN_S
    assert len(beats) > 5
    assert _wait_dead(int(claude.grandchild.read_text()))


def test_the_first_beat_comes_at_the_spawn(tmp_path: Path, claude: Stub, home: Path) -> None:
    beats: list[WorkerBeat] = []
    claude.set(run={"stdout": _claude_json()})
    ClaudeBuilderDriver(binary=str(claude.binary), home_dir=home).run_builder(
        _claude_request(tmp_path, on_beat=beats.append)
    )
    assert beats == [WorkerBeat(pid=claude.calls()[0]["pid"], last_activity=None)]
