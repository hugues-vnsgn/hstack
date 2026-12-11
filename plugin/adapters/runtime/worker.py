"""Run one headless Claude Code or Google Antigravity worker and write its result.

Usage: python3 worker.py <job.json>
       python3 worker.py --check-quota <agy model id>

The runner reads a Job, builds the harness command from the two-row HARNESS table,
runs it with an argument list, turns the CLI's JSON into one Result and writes
<out_dir>/<id>.status.json last, through a temporary file and os.replace. That file
existing means the job finished. The raw stdout and stderr land beside it first.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from typing import Callable, NamedTuple, Optional, TypedDict

STATES = ("done", "blocked", "denied", "failed", "timeout")
EFFORTS = ("low", "medium", "high", "xhigh")
REQUIRED = ("id", "harness", "brief", "cwd", "model", "effort", "access", "schema_path", "out_dir")
GRACE_S = 30
QUOTA_GROUPS = (("gemini-", "Gemini Models"), ("claude-", "Claude and GPT models"), ("gpt-", "Claude and GPT models"))


class Job(TypedDict, total=False):
    id: str
    harness: str
    brief: str
    cwd: str
    model: str
    effort: str
    access: str
    schema_path: str
    out_dir: str
    timeout_s: int
    max_turns: int
    allow: list
    plugin_dir: str
    skip_quota_check: bool
    trim_claude: bool


class Result(TypedDict, total=False):
    id: str
    harness: str
    model: str
    effort: str
    access: str
    argv_flags: list
    state: str
    reason: str
    structured: object
    text: Optional[str]
    denials: list
    usage: dict
    session: Optional[str]
    exit: Optional[int]
    duration_s: float
    quota_check: str


class Parsed(NamedTuple):
    harness_error: str
    structured: object
    text: Optional[str]
    denials: list
    usage: dict
    session: Optional[str]


CLAUDE_ACCESS = {
    "read": (["--permission-mode", "dontAsk"], ["Read", "Glob", "Grep"]),
    "edit": (["--permission-mode", "acceptEdits"], []),
    "owner-approved": (["--permission-mode", "bypassPermissions"], []),
}

AGY_ACCESS = {
    "read": ["--mode", "plan"],
    "edit": ["--mode", "accept-edits"],
    "owner-approved": ["--dangerously-skip-permissions"],
}


def claude_command(job: Job, prompt: str, schema_text: str, mcp_config: Optional[str] = None) -> list:
    flags, tools = CLAUDE_ACCESS[job["access"]]
    cmd = [shutil.which("claude") or "claude", "-p", prompt,
           "--model", job["model"], "--effort", job["effort"],
           "--output-format", "json", "--json-schema", schema_text,
           "--no-session-persistence", "--permission-prompts", "none",
           "--max-turns", str(job.get("max_turns", 12)), *flags]
    tools = tools + list(job.get("allow", []))
    if tools:
        cmd += ["--allowedTools", ",".join(tools)]
    if mcp_config:
        cmd += ["--setting-sources", "project", "--strict-mcp-config", "--mcp-config", mcp_config]
    if job.get("plugin_dir"):
        cmd += ["--plugin-dir", job["plugin_dir"]]
    return cmd


def agy_model(job: Job) -> str:
    model = job["model"]
    if model.endswith(tuple("-" + effort for effort in EFFORTS)):
        return model
    return f"{model}-{job['effort']}"


def agy_command(job: Job, prompt: str, schema_text: str, mcp_config: Optional[str] = None) -> list:
    cmd = [shutil.which("agy") or "agy", "-p", prompt, "--model", agy_model(job),
           "--output-format", "json", "--json-schema", job["schema_path"],
           "--print-timeout", f"{job.get('timeout_s', 600)}s", *AGY_ACCESS[job["access"]]]
    if job.get("allow"):
        cmd += ["--settings", json.dumps({"permissions": {"allow": list(job["allow"])}})]
    return cmd


def claude_error(d: dict) -> str:
    if d.get("is_error") or d.get("api_error"):
        return "claude reported an error: " + str(d.get("api_error") or d.get("result") or "is_error")
    if d.get("subtype") not in (None, "success"):
        return "claude reported subtype " + str(d["subtype"])
    return ""


def claude_parse(d: dict, stderr: str) -> Parsed:
    u = d.get("usage") or {}
    return Parsed(
        harness_error=claude_error(d),
        structured=d.get("structured_output"),
        text=d.get("result"),
        denials=[x.get("tool_name", str(x)) if isinstance(x, dict) else str(x)
                 for x in d.get("permission_denials") or []],
        usage={"input": u.get("input_tokens"), "output": u.get("output_tokens"),
               "cache_read": u.get("cache_read_input_tokens"),
               "cache_create": u.get("cache_creation_input_tokens"),
               "cost_usd": d.get("total_cost_usd"), "turns": d.get("num_turns")},
        session=d.get("session_id"))


def agy_parse(d: dict, stderr: str) -> Parsed:
    u = d.get("usage") or {}
    denials = [x.get("action", str(x)) if isinstance(x, dict) else str(x)
               for x in d.get("denied_actions") or []]
    if not denials and "auto-denied" in stderr:
        denials = ["stderr: auto-denied"]
    status = d.get("status")
    return Parsed(
        harness_error="" if status == "SUCCESS" else f"agy reported status {status}",
        structured=d.get("structured_output"),
        text=d.get("response"),
        denials=denials,
        usage={"input": u.get("input_tokens"), "output": u.get("output_tokens"),
               "cache_read": u.get("cache_read_tokens"), "cache_create": None,
               "cost_usd": None, "turns": d.get("num_turns")},
        session=d.get("conversation_id"))


HARNESS: dict = {
    "claude": (claude_command, claude_parse),
    "antigravity": (agy_command, agy_parse),
}


def build_command(job: Job, prompt: str, schema_text: str, mcp_config: Optional[str] = None) -> list:
    build: Callable = HARNESS[job["harness"]][0]
    return build(job, prompt, schema_text, mcp_config)


def trims_claude(job: Job) -> bool:
    return job["harness"] == "claude" and job.get("trim_claude", True)


def empty_mcp_config() -> str:
    handle, path = tempfile.mkstemp(prefix="hstack-worker-mcp-", suffix=".json")
    with os.fdopen(handle, "w", encoding="utf-8") as stream:
        stream.write('{"mcpServers":{}}')
    return path


def last_result(stdout: str) -> dict:
    decoder = json.JSONDecoder()
    found = []
    index = 0
    while index < len(stdout):
        if stdout[index].isspace():
            index += 1
            continue
        try:
            value, index = decoder.raw_decode(stdout, index)
        except ValueError:
            newline = stdout.find("\n", index)
            index = len(stdout) if newline < 0 else newline + 1
            continue
        found.extend(value if isinstance(value, list) else [value])
    objects = [value for value in found if isinstance(value, dict)]
    results = [value for value in objects if value.get("type") == "result"]
    if results or objects:
        return (results or objects)[-1]
    raise ValueError("stdout holds no JSON object")


def parse_output(harness: str, stdout: str, stderr: str) -> Parsed:
    parse: Callable = HARNESS[harness][1]
    return parse(last_result(stdout), stderr)


def classify(p: Parsed) -> tuple:
    if p.denials:
        return "denied", "permission denials: " + ", ".join(p.denials)
    if p.harness_error:
        return "failed", p.harness_error
    if not isinstance(p.structured, dict):
        return "failed", "no structured_output"
    if p.structured.get("status") in ("done", "blocked"):
        return p.structured["status"], str(p.structured.get("summary", ""))
    return "failed", "structured_output has no done or blocked status"


def load_job(path: str) -> Job:
    job = json.loads(Path(path).read_text(encoding="utf-8"))
    if not isinstance(job, dict):
        raise ValueError("job is not a JSON object")
    missing = [key for key in REQUIRED if key not in job]
    if missing:
        raise ValueError("job is missing " + ", ".join(missing))
    if job["harness"] not in HARNESS:
        raise ValueError("unknown harness " + str(job["harness"]))
    if job["access"] not in CLAUDE_ACCESS:
        raise ValueError("unknown access " + str(job["access"]))
    return job


def quota_group(model: str) -> Optional[str]:
    return next((group for prefix, group in QUOTA_GROUPS if model.startswith(prefix)), None)


def read_usage() -> dict:
    agy = shutil.which("agy") or "agy"
    done = subprocess.run([agy, "usage", "--output-format", "json"], stdin=subprocess.DEVNULL,
                          capture_output=True, encoding="utf-8", errors="replace", timeout=GRACE_S)
    return last_result(done.stdout)


def check_quota(model: str, usage: Optional[dict] = None) -> dict:
    group = quota_group(model)
    report = {"model": model, "available": True, "group": group, "buckets": [], "check": "ok", "reason": ""}
    if group is None:
        return {**report, "check": "unknown-model", "reason": f"no agy quota group for {model}"}
    try:
        usage = read_usage() if usage is None else usage
        buckets = next(g["buckets"] for g in usage["command"]["data"]["groups"] if g["name"] == group)
        report["buckets"] = [{"id": b["id"], "remaining_fraction": float(b["remaining_fraction"]),
                              "reset_time": b.get("reset_time")} for b in buckets]
    except (OSError, ValueError, KeyError, TypeError, StopIteration, subprocess.TimeoutExpired) as error:
        return {**report, "check": "unreadable", "reason": f"agy usage unreadable: {type(error).__name__}"}
    empty = [b for b in report["buckets"] if b["remaining_fraction"] <= 0]
    if not empty:
        return report
    reason = "; ".join(f"{b['id']} at 0%, resets {b['reset_time'] or 'no reset shown'}" for b in empty)
    return {**report, "available": False, "check": "exhausted", "reason": reason}


def write_atomic(path: Path, text: str) -> None:
    handle, temporary = tempfile.mkstemp(dir=path.parent, prefix=path.name, suffix=".tmp")
    with os.fdopen(handle, "w", encoding="utf-8") as stream:
        stream.write(text)
    os.replace(temporary, path)


def stop(process: subprocess.Popen) -> None:
    if os.name == "posix":
        os.killpg(process.pid, signal.SIGKILL)
    else:
        process.kill()


def run(cmd: list, cwd: str, timeout_s: float) -> tuple:
    process = subprocess.Popen(cmd, cwd=cwd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, encoding="utf-8", errors="replace",
                               start_new_session=True)
    try:
        stdout, stderr = process.communicate(timeout=timeout_s)
        return process.returncode, stdout, stderr, False
    except subprocess.TimeoutExpired:
        stop(process)
        stdout, stderr = process.communicate()
        return None, stdout, stderr, True


def execute(job: Job, cmd: list, out_dir: Path) -> dict:
    try:
        code, stdout, stderr, timed_out = run(cmd, job["cwd"], job.get("timeout_s", 600) + GRACE_S)
    except OSError as error:
        code, stdout, stderr, timed_out = None, "", str(error), False
    (out_dir / f"{job['id']}.raw.json").write_text(stdout, encoding="utf-8")
    (out_dir / f"{job['id']}.stderr.txt").write_text(stderr, encoding="utf-8")
    if code is None and not timed_out:
        return {"exit": None, "state": "failed", "reason": f"could not start {cmd[0]}: {stderr}"}
    if timed_out:
        return {"exit": None, "state": "timeout", "reason": f"no exit within {job.get('timeout_s', 600) + GRACE_S} s"}
    try:
        parsed = parse_output(job["harness"], stdout, stderr)
    except ValueError:
        return {"exit": code, "state": "failed",
                "reason": "stdout is not JSON: " + (stdout[:200] + stderr[:200]).strip()}
    state, reason = classify(parsed)
    return {"exit": code, "state": state, "reason": reason, **parsed._asdict()}


def run_job(job: Job) -> Result:
    out_dir = Path(job["out_dir"])
    out_dir.mkdir(parents=True, exist_ok=True)
    prompt = Path(job["brief"]).read_text(encoding="utf-8")
    schema_text = Path(job["schema_path"]).read_text(encoding="utf-8")
    mcp_config = empty_mcp_config() if trims_claude(job) else None
    try:
        cmd = build_command(job, prompt, schema_text, mcp_config)
        result: Result = {key: job[key] for key in ("id", "harness", "model", "effort", "access")}
        result["argv_flags"] = [arg for arg in cmd[3:] if arg.startswith("--")]
        started = time.monotonic()
        quota = None
        if job["harness"] == "antigravity":
            quota = {"check": "skipped", "available": True} if job.get("skip_quota_check") else check_quota(agy_model(job))
            result["quota_check"] = quota["check"]
        if quota and not quota["available"]:
            result.update(exit=None, state="blocked", reason="agy quota: " + quota["reason"])
        else:
            result.update(execute(job, cmd, out_dir))
        result["duration_s"] = round(time.monotonic() - started, 2)
        write_atomic(out_dir / f"{job['id']}.status.json", json.dumps(result, indent=2) + "\n")
        return result
    finally:
        if mcp_config:
            os.unlink(mcp_config)


def main(argv: Optional[list] = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if len(args) == 2 and args[0] == "--check-quota":
        print(json.dumps(check_quota(args[1]), indent=2))
        return 0
    if len(args) != 1:
        print("usage: worker.py <job.json> | worker.py --check-quota <agy model id>", file=sys.stderr)
        return 2
    try:
        result = run_job(load_job(args[0]))
    except (OSError, ValueError) as error:
        print("worker.py: " + str(error), file=sys.stderr)
        return 2
    print(result["id"], result["state"], f"{result['duration_s']} s", result.get("reason", "")[:120])
    return 0


if __name__ == "__main__":
    sys.exit(main())
