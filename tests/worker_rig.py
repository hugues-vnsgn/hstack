import json
import os
import re
import subprocess
import sys
import time
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from functools import cache
from pathlib import Path
from typing import Any

TESTS = Path(__file__).resolve().parent
WORKER = TESTS.parent / "plugin/adapters/worker.py"
WITH_CONSTANTS = """
import importlib.util, json, sys
spec = importlib.util.spec_from_file_location("worker", sys.argv[1])
worker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(worker)
for name, value in json.loads(sys.argv[2]).items():
    getattr(worker, name)
    setattr(worker, name, value)
sys.exit(worker.main(sys.argv[3:]))
"""

BRIEF = "Run `git status` and return the branch name.\n"
SCHEMA = {
    "type": "object",
    "properties": {
        "status": {"type": "string", "enum": ["done", "blocked"]},
        "summary": {"type": "string"},
    },
    "required": ["status", "summary"],
}
USAGE = (TESTS / "fixtures/agy/agy-1.5.28-usage.json").read_text(encoding="utf-8")
STREAM = (TESTS / "fixtures/agy/agy-1.5.31-stream.ndjson").read_text(encoding="utf-8")
OMP_STREAM = (TESTS / "fixtures/omp/omp-19.8.14-stream.ndjson").read_text(encoding="utf-8")
OMP_MODEL = "some-gateway/deepseek/deepseek-v9"
BOT_TOKEN = "bot-token-canary-8c41"
# What Orca sets in each place. A bot chat and a bot's worker have the chat's variable too.
CHAT = {"ORCA_STRUCTURED_SESSION": "chat-1"}
ORCA: dict[str, dict[str, str]] = {
    "pane": {"ORCA_TERMINAL_HANDLE": "term_1", "ORCA_PANE_KEY": "tab:leaf", "ORCA_TAB_ID": "tab"},
    "bot": {"ORCA_BOT_TOOLS_TOKEN": BOT_TOKEN, **CHAT},
    "chat": CHAT,
    "bot's worker": {"ORCA_TERMINAL_HANDLE": "structworker_1", **CHAT},
}


def claude_result(**fields: Any) -> dict[str, Any]:
    return {
        "type": "result",
        "subtype": "success",
        "is_error": False,
        "result": "ok",
        "structured_output": {"status": "done", "summary": "main"},
        "permission_denials": [],
        "usage": {
            "input_tokens": 4,
            "output_tokens": 192,
            "cache_read_input_tokens": 41358,
            "cache_creation_input_tokens": 7,
        },
        "total_cost_usd": 0.0061,
        "num_turns": 3,
        "session_id": "s-1",
        **fields,
    }


def agy_result(**fields: Any) -> dict[str, Any]:
    return {
        "conversation_id": "c-1",
        "status": "SUCCESS",
        "response": '{"status":"done","summary":"main"}',
        "structured_output": {"status": "done", "summary": "main"},
        "num_turns": 1,
        "usage": {"input_tokens": 19906, "output_tokens": 433, "cache_read_tokens": 26955},
        **fields,
    }


def ndjson(*events: Mapping[str, Any]) -> str:
    return "".join(json.dumps(event) + "\n" for event in events)


def agy_stream(*steps: Mapping[str, Any], **result: Any) -> str:
    return ndjson(
        {"event": "init", "conversation_id": "c-1", "init": {}},
        *({"event": "step_update", "step_update": step} for step in steps),
        {"event": "result", "result": agy_result(**result)},
    )


def omp_call(
    tool: str,
    args: Mapping[str, Any],
    text: str = "",
    details: Mapping[str, Any] | None = None,
    is_error: bool = False,
) -> list[dict[str, Any]]:
    """The two events of one tool call, as omp prints them."""
    call = {"toolCallId": f"call_{tool}_{json.dumps(args)}", "toolName": tool}
    result = {"content": [{"type": "text", "text": text}], "details": details or {}}
    return [
        {"type": "tool_execution_start", **call, "args": args},
        {"type": "tool_execution_end", **call, "result": result, "isError": is_error},
    ]


def omp_answer(status: str = "done", **fields: Any) -> list[dict[str, Any]]:
    data = {"status": status, "summary": "main", **fields}
    return omp_call("yield", {"data": data}, details={"data": data, "status": "success"})


def omp_message(text: str = "", **fields: Any) -> dict[str, Any]:
    cost = {"input": 0.001, "output": 0.002, "cacheRead": 0, "cacheWrite": 0, "total": 0.003}
    usage = {"input": 10, "output": 20, "cacheRead": 30, "cacheWrite": 0, "cost": cost}
    content = [{"type": "thinking", "thinking": "..."}, {"type": "text", "text": text}]
    message = {"role": "assistant", "content": content, "usage": usage, **fields}
    return {"type": "message_end", "message": message}


def omp_stream(*events: Mapping[str, Any]) -> str:
    return ndjson({"type": "session", "id": "o-1"}, *events, {"type": "agent_end"})


def usage_with(**fractions: float) -> str:
    usage = json.loads(USAGE)
    for group in usage["command"]["data"]["groups"]:
        for bucket in group["buckets"]:
            bucket["remaining_fraction"] = fractions.get(
                bucket["id"].replace("-", "_"), bucket["remaining_fraction"]
            )
    return json.dumps(usage)


def options(argv: list[str]) -> dict[str, str | None]:
    found: dict[str, str | None] = {}
    for index, arg in enumerate(argv):
        if arg.startswith("-"):
            assert arg not in found, f"{arg} is passed twice"
            following = argv[index + 1 : index + 2]
            found[arg] = following[0] if following and not following[0].startswith("-") else None
    return found


@cache
def help_text() -> str:
    argv = [sys.executable, "-B", str(WORKER), "--help"]
    return subprocess.run(argv, capture_output=True, encoding="utf-8", check=True).stdout


def help_rows(section: str) -> dict[str, str]:
    """The names a section of `worker.py --help` lists, each with its description."""
    _, found, rest = help_text().partition(f"\n{section}")
    assert found, f"--help has no section {section}"
    rows = re.findall(r"^  (\S+) +(.+(?:\n {4,}.+)*)", rest.split("\n\n")[0], re.M)
    return {name: " ".join(text.split()) for name, text in rows}


def alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


def wait_until(condition: Callable[[], object], what: str, timeout_s: float = 10) -> None:
    deadline = time.monotonic() + timeout_s
    while not condition():
        assert time.monotonic() < deadline, f"{what} did not happen in {timeout_s} s"
        time.sleep(0.01)


@dataclass(frozen=True)
class Run:
    code: int
    out: str
    err: str


class WorkerRig:
    def __init__(self, root: Path) -> None:
        self.root = root.resolve()
        self.out_dir = self.root / "out"
        self.workspace = self.root / "ws"
        self.bin = self.root / "bin"
        self.native = self.root / "native"
        for folder in (self.workspace, self.bin, self.native):
            folder.mkdir()
        for name in ("claude", "agy", "omp"):
            # macOS spends about 0.3 s checking each new executable, so the stubs are links.
            (self.bin / name).symlink_to(TESTS / "fake_agent.sh")
            (self.native / name).symlink_to("/bin/bash")
        os.mkfifo(self.root / "silent")
        self.brief = self.root / "brief.md"
        self.brief.write_text(BRIEF)
        self.schema = self.root / "schema.json"
        self.schema.write_text(json.dumps(SCHEMA))
        self.env = {
            "PATH": f"{self.bin}:/usr/bin:/bin",
            "HOME": str(self.root),
            "RIG_MARK": "inherited",
            "RIG_PYTHON": sys.executable,
            "RIG_FAKE_AGENT": str(TESTS / "fake_agent.py"),
            "RIG_ROOT": str(self.root),
        }
        self.plan()
        self._started: list[subprocess.Popen[str]] = []

    def plan(self, stdout: str | Mapping[str, Any] = "", **fields: Any) -> None:
        text = stdout if isinstance(stdout, str) else json.dumps(stdout)
        (self.root / "plan.json").write_text(json.dumps({"stdout": text, **fields}))

    def idle(self, name: str, seconds: int) -> list[str]:
        """A process that ps calls `name`. A renamed sleep exits at once where uutils ships it."""
        wait = 'read -t "$0" <> "$1"'
        return [str(self.native / name), "-c", wait, str(seconds), str(self.root / "silent")]

    def job(self, harness: str = "claude", **fields: Any) -> dict[str, Any]:
        """A job with every required field. A field set to ... is left out."""
        defaults: dict[str, dict[str, Any]] = {
            "antigravity": {"model": "gemini-4-hydrogen", "skip_quota_check": True},
            "omp": {"model": OMP_MODEL},
        }
        job = {
            "id": "job-1",
            "harness": harness,
            "brief": str(self.brief),
            "cwd": str(self.workspace),
            "model": "claude-sonnet-5-5",
            "effort": "low",
            "access": "read",
            "schema_path": str(self.schema),
            "out_dir": str(self.out_dir),
            "timeout_s": 60,
            **defaults.get(harness, {}),
            **fields,
        }
        return {key: value for key, value in job.items() if value is not ...}

    def write_job(self, job: object, name: str = "job.json") -> str:
        path = self.root / name
        path.write_text(job if isinstance(job, str) else json.dumps(job))
        return str(path)

    def argv(self, *args: str, constants: Mapping[str, float] | None = None) -> list[str]:
        if constants is None:
            return [sys.executable, "-B", str(WORKER), *args]
        settings = json.dumps(constants)
        return [sys.executable, "-B", "-c", WITH_CONSTANTS, str(WORKER), settings, *args]

    def start(
        self,
        *args: str,
        constants: Mapping[str, float] | None = None,
        env: Mapping[str, str] | None = None,
        **popen: Any,
    ) -> subprocess.Popen[str]:
        streams = dict.fromkeys(("stdin", "stdout", "stderr"), subprocess.PIPE)
        process = subprocess.Popen(
            self.argv(*args, constants=constants),
            env={**self.env, **(env or {})},
            encoding="utf-8",
            **{**streams, **popen},
        )
        self._started.append(process)
        return process

    def cli(
        self,
        *args: str,
        constants: Mapping[str, float] | None = None,
        env: Mapping[str, str] | None = None,
    ) -> Run:
        process = self.start(*args, constants=constants, env=env)
        out, err = process.communicate(timeout=30)
        return Run(process.returncode, out, err)

    def run(self, job: Mapping[str, Any], stdout: Any = "", **plan: Any) -> dict[str, Any]:
        """The status a job ends in, after a run that exits 0."""
        self.plan(stdout, **plan)
        done = self.cli(self.write_job(job))
        assert done.code == 0, done.err
        return self.status(job["id"])

    def status(self, job_id: str = "job-1") -> dict[str, Any]:
        """The status file, whose keys and state `worker.py --help` must describe."""
        status: dict[str, Any] = json.loads((self.out_dir / f"{job_id}.status.json").read_text())
        assert status.keys() <= help_rows("Status file").keys()
        assert status["state"] in help_rows("States")
        return status

    def files(self) -> list[str]:
        return sorted(path.name for path in self.out_dir.iterdir()) if self.out_dir.exists() else []

    def calls(self) -> list[dict[str, Any]]:
        log = self.root / "calls.jsonl"
        text = log.read_text(encoding="utf-8") if log.exists() else ""
        return [json.loads(line) for line in text.splitlines(keepends=True) if line.endswith("\n")]

    def pid_in(self, name: str) -> int:
        return int((self.root / name).read_text())

    def close(self) -> None:
        (self.root / "release").touch()
        for process in self._started:
            if process.poll() is None:
                process.kill()
            process.communicate()
