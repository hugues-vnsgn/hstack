from __future__ import annotations

import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from typing import NamedTuple, Optional, TypedDict

STATES = ("done", "blocked", "denied", "failed", "timeout")
EFFORTS = ("low", "medium", "high", "xhigh")
REQUIRED = ("id", "harness", "brief", "cwd", "model", "effort", "access", "schema_path", "out_dir")
FLAGS = ("trim_claude", "skip_quota_check")
GRACE_S = 30
DRAIN_S = 2
POLL_S = 1
EMPTY_MCP = '{"mcpServers":{}}'
AGY_BRIEF_LIMIT = 128_000 if os.name == "posix" else 24_000
EDIT_ACCESS = ("edit", "owner-approved")
NEW_PROCESS_GROUP = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0x200)
FORWARDED = tuple(getattr(signal, name) for name in ("SIGTERM", "SIGHUP") if hasattr(signal, name))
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
    timeout_s: float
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


def claude_command(job: Job, prompt: str, schema_text: str) -> tuple:
    flags, tools = CLAUDE_ACCESS[job["access"]]
    cmd = [shutil.which("claude") or "claude", "-p",
           "--model", job["model"], "--effort", job["effort"],
           "--output-format", "json", "--json-schema", schema_text,
           "--no-session-persistence", "--permission-prompts", "none",
           "--max-turns", str(job["max_turns"]), *flags]
    tools = tools + job["allow"]
    if tools:
        cmd += ["--allowedTools", ",".join(tools)]
    if trims_claude(job):
        cmd += ["--setting-sources", "project", "--strict-mcp-config", "--mcp-config", EMPTY_MCP]
    if job.get("plugin_dir"):
        cmd += ["--plugin-dir", job["plugin_dir"]]
    return cmd, prompt


def model_effort(model: str) -> Optional[str]:
    return next((effort for effort in EFFORTS if model.endswith("-" + effort)), None)


def agy_model(job: Job) -> str:
    model = job["model"]
    return model if model_effort(model) else f"{model}-{job['effort']}"


def agy_brief_problem(prompt: str) -> str:
    size = len(prompt.encode("utf-8"))
    if size <= AGY_BRIEF_LIMIT:
        return ""
    return (f"brief is {size} bytes, over the {AGY_BRIEF_LIMIT}-byte limit for the agy -p argument "
            "on this OS, and agy reads no plain-text brief from stdin")


def claude_on_agy(model: str) -> str:
    if not model.startswith("claude-"):
        return ""
    return f"agy runs no claude-* model for hStack: start {model} through the Claude Code CLI, with harness claude"


def agy_command(job: Job, prompt: str, schema_text: str) -> tuple:
    cmd = [shutil.which("agy") or "agy", "-p", prompt, "--model", agy_model(job),
           "--output-format", "json", "--json-schema", job["schema_path"],
           "--print-timeout", f"{job['timeout_s']}s", *AGY_ACCESS[job["access"]]]
    if job["allow"]:
        cmd += ["--settings", json.dumps({"permissions": {"allow": job["allow"]}})]
    return cmd, None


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


def build_command(job: Job, prompt: str, schema_text: str) -> tuple:
    return HARNESS[job["harness"]][0](job, prompt, schema_text)


def trims_claude(job: Job) -> bool:
    return job["harness"] == "claude" and job.get("trim_claude", True)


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
    return HARNESS[harness][1](last_result(stdout), stderr)


def exists_under(root: Path, entry: object) -> bool:
    if not isinstance(entry, str) or not entry:
        return False
    path = (root / entry).resolve()
    return (path == root or root in path.parents) and path.exists()


def check_files(job: Job, state: str, reason: str, structured: object) -> tuple:
    if state != "done" or job["access"] not in EDIT_ACCESS:
        return state, reason
    listed = structured.get("files_changed") or []
    if not isinstance(listed, list):
        return "failed", "files_changed is not a list"
    root = Path(job["cwd"]).resolve()
    missing = [str(entry) for entry in listed if not exists_under(root, entry)]
    if missing:
        return "failed", "files_changed lists paths missing under cwd: " + ", ".join(missing)
    return state, reason


def classify(p: Parsed, code: int) -> tuple:
    if p.denials:
        return "denied", "permission denials: " + ", ".join(p.denials)
    if p.harness_error:
        return "failed", p.harness_error
    if code != 0:
        return "failed", f"harness exited {code}"
    if not isinstance(p.structured, dict):
        return "failed", "no structured_output"
    if p.structured.get("status") in ("done", "blocked"):
        return p.structured["status"], str(p.structured.get("summary", ""))
    return "failed", "structured_output has no done or blocked status"


def check_job(job: object) -> Job:
    if not isinstance(job, dict):
        raise ValueError("job is not a JSON object")
    missing = [key for key in REQUIRED if key not in job]
    if missing:
        raise ValueError("job is missing " + ", ".join(missing))
    blank = [key for key in REQUIRED if not isinstance(job[key], str) or not job[key]]
    if blank:
        raise ValueError("job needs a non-empty string in " + ", ".join(blank))
    if job["harness"] not in HARNESS:
        raise ValueError("unknown harness " + job["harness"])
    if job["access"] not in CLAUDE_ACCESS:
        raise ValueError("unknown access " + job["access"])
    if job["effort"] not in EFFORTS:
        raise ValueError("unknown effort " + job["effort"])
    if model_effort(job["model"]) not in (None, job["effort"]):
        raise ValueError(f"model {job['model']} does not run at effort {job['effort']}")
    job = {"timeout_s": 600, "max_turns": 12, **job, "allow": [] if job.get("allow") is None else job["allow"]}
    if isinstance(job["timeout_s"], bool) or not isinstance(job["timeout_s"], (int, float)) or job["timeout_s"] <= 0:
        raise ValueError("timeout_s must be a positive number")
    if isinstance(job["max_turns"], bool) or not isinstance(job["max_turns"], int) or job["max_turns"] <= 0:
        raise ValueError("max_turns must be a positive integer")
    if not isinstance(job["allow"], list) or not all(isinstance(rule, str) for rule in job["allow"]):
        raise ValueError("allow must be a list of strings")
    if job.get("plugin_dir") is not None and not isinstance(job["plugin_dir"], str):
        raise ValueError("plugin_dir must be a string")
    wrong = [key for key in FLAGS if not isinstance(job.get(key, False), bool)]
    if wrong:
        raise ValueError("job needs true or false in " + ", ".join(wrong))
    return job


def write_failure(raw: object, error: Exception, started: float) -> Optional[Result]:
    if not isinstance(raw, dict) or not all(isinstance(raw.get(key), str) and raw[key] for key in ("id", "out_dir")):
        return None
    result: Result = {key: raw[key] for key in ("id", "harness", "model", "effort", "access")
                      if isinstance(raw.get(key), str)}
    result.update(state="failed", reason=f"{type(error).__name__}: {error}", exit=None,
                  duration_s=round(time.monotonic() - started, 2))
    out_dir = Path(raw["out_dir"])
    out_dir.mkdir(parents=True, exist_ok=True)
    write_atomic(out_dir / f"{raw['id']}.status.json", json.dumps(result, indent=2) + "\n")
    return result


def quota_group(model: str) -> Optional[str]:
    return next((group for prefix, group in QUOTA_GROUPS if model.startswith(prefix)), None)


def child_env() -> dict:
    return {**os.environ, "HINDSIGHT_DISABLE_HOOKS": "1"}


def read_usage() -> dict:
    agy = shutil.which("agy") or "agy"
    done = subprocess.run([agy, "usage", "--output-format", "json"], stdin=subprocess.DEVNULL,
                          capture_output=True, encoding="utf-8", errors="replace", timeout=GRACE_S,
                          env=child_env())
    return last_result(done.stdout)


def check_quota(model: str, usage: Optional[dict] = None) -> dict:
    group = quota_group(model)
    report = {"model": model, "available": True, "group": group, "buckets": [], "check": "ok", "reason": ""}
    if group is None:
        return {**report, "check": "unknown-model", "reason": f"no agy quota group for {model}"}
    try:
        usage = read_usage() if usage is None else usage
        buckets = next((g["buckets"] for g in usage["command"]["data"]["groups"] if g["name"] == group), None)
        if buckets is None:
            return {**report, "check": "unreadable", "reason": f"agy usage lists no {group} group"}
        report["buckets"] = [{"id": b["id"], "remaining_fraction": float(b["remaining_fraction"]),
                              "reset_time": b.get("reset_time")} for b in buckets]
    except (OSError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired) as error:
        return {**report, "check": "unreadable", "reason": f"agy usage unreadable: {type(error).__name__}"}
    empty = [b for b in report["buckets"] if b["remaining_fraction"] <= 0]
    if not empty:
        return report
    reason = "; ".join(f"{b['id']} at 0%, resets {b['reset_time'] or 'no reset shown'}" for b in empty)
    return {**report, "available": False, "check": "exhausted", "reason": reason}


def write_atomic(path: Path, text: str) -> None:
    handle, temporary = tempfile.mkstemp(dir=path.parent, prefix=path.name, suffix=".tmp")
    try:
        with os.fdopen(handle, "w", encoding="utf-8") as stream:
            stream.write(text)
        os.replace(temporary, path)
    except BaseException:
        try:
            os.unlink(temporary)
        except OSError:
            pass
        raise


def stop(process: subprocess.Popen) -> None:
    if os.name != "posix":
        try:
            killed = subprocess.run(["taskkill", "/T", "/F", "/PID", str(process.pid)], stdin=subprocess.DEVNULL,
                                    capture_output=True, timeout=GRACE_S).returncode == 0
        except (OSError, subprocess.TimeoutExpired):
            killed = False
        if not killed:
            process.kill()
        return
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except OSError:
        pass


def forward_signals(process: subprocess.Popen) -> dict:
    if threading.current_thread() is not threading.main_thread():
        return {}

    def handler(signum: int, frame: object) -> None:
        stop(process)
        raise SystemExit(128 + signum)
    return {signum: signal.signal(signum, handler) for signum in FORWARDED}


def decoded(output: object) -> str:
    if isinstance(output, bytes):
        return output.decode("utf-8", errors="replace")
    return output or ""


def feed(process: subprocess.Popen, text: str) -> None:
    stream, process.stdin = process.stdin, None

    def write() -> None:
        try:
            with stream:
                stream.write(text)
        except OSError:
            pass
    threading.Thread(target=write, daemon=True).start()


def wait(process: subprocess.Popen, timeout_s: float, stdin_text: Optional[str]) -> tuple:
    previous = forward_signals(process)
    deadline = time.monotonic() + timeout_s
    try:
        if stdin_text is not None:
            feed(process, stdin_text)
        while True:
            try:
                stdout, stderr = process.communicate(timeout=max(0, min(POLL_S, deadline - time.monotonic())))
                return process.returncode, stdout, stderr, False
            except subprocess.TimeoutExpired:
                pass
            exited = process.poll() is not None
            if exited or time.monotonic() >= deadline:
                break
        if not exited:
            stop(process)
        try:
            stdout, stderr = process.communicate(timeout=DRAIN_S)
        except subprocess.TimeoutExpired as held:
            process.stdout.close()
            process.stderr.close()
            process.wait()
            stdout, stderr = decoded(held.output), decoded(held.stderr)
        return (process.returncode if exited else None), stdout, stderr, not exited
    finally:
        for signum, handler in previous.items():
            signal.signal(signum, signal.SIG_DFL if handler is None else handler)


def execute(job: Job, cmd: list, stdin_text: Optional[str], out_dir: Path) -> dict:
    limit = job["timeout_s"] + GRACE_S
    stdin = subprocess.DEVNULL if stdin_text is None else subprocess.PIPE
    group = {"start_new_session": True} if os.name == "posix" else {"creationflags": NEW_PROCESS_GROUP}
    try:
        process = subprocess.Popen(cmd, cwd=job["cwd"], stdin=stdin, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, encoding="utf-8", errors="replace",
                                   env=child_env(), **group)
    except OSError as error:
        code, stdout, stderr, timed_out = None, "", str(error), False
    else:
        code, stdout, stderr, timed_out = wait(process, limit, stdin_text)
    (out_dir / f"{job['id']}.raw.json").write_text(stdout, encoding="utf-8")
    (out_dir / f"{job['id']}.stderr.txt").write_text(stderr, encoding="utf-8")
    if timed_out:
        return {"exit": None, "state": "timeout", "reason": f"no exit within {limit} s"}
    if code is None:
        return {"exit": None, "state": "failed", "reason": f"could not start {cmd[0]}: {stderr}"}
    try:
        parsed = parse_output(job["harness"], stdout, stderr)
    except ValueError:
        return {"exit": code, "state": "failed",
                "reason": "stdout is not JSON: " + (stdout[:200] + stderr[:200]).strip()}
    state, reason = check_files(job, *classify(parsed, code), parsed.structured)
    return {"exit": code, "state": state, "reason": reason,
            **{key: value for key, value in parsed._asdict().items() if key != "harness_error"}}


def run_job(job: Job) -> Result:
    out_dir = Path(job["out_dir"])
    out_dir.mkdir(parents=True, exist_ok=True)
    prompt = Path(job["brief"]).read_text(encoding="utf-8")
    schema_text = Path(job["schema_path"]).read_text(encoding="utf-8")
    cmd, stdin_text = build_command(job, prompt, schema_text)
    result: Result = {key: job[key] for key in ("id", "harness", "model", "effort", "access")}
    result["argv_flags"] = [arg for arg in cmd[1:] if arg.startswith("--") and arg != prompt]
    started = time.monotonic()
    quota = None
    agy = job["harness"] == "antigravity"
    blocked = claude_on_agy(job["model"]) if agy else ""
    refused = agy_brief_problem(prompt) if agy and not blocked else ""
    if agy and not (blocked or refused):
        quota = {"check": "skipped", "available": True} if job.get("skip_quota_check") else check_quota(agy_model(job))
        result["quota_check"] = quota["check"]
    if blocked:
        result.update(exit=None, state="blocked", reason=blocked)
    elif refused:
        result.update(exit=None, state="failed", reason=refused)
    elif quota and not quota["available"]:
        result.update(exit=None, state="blocked", reason="agy quota: " + quota["reason"])
    else:
        result.update(execute(job, cmd, stdin_text, out_dir))
    result["duration_s"] = round(time.monotonic() - started, 2)
    write_atomic(out_dir / f"{job['id']}.status.json", json.dumps(result, indent=2) + "\n")
    return result


def main(argv: Optional[list] = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if len(args) == 2 and args[0] == "--check-quota":
        print(json.dumps(check_quota(args[1]), indent=2))
        return 0
    if len(args) != 1:
        print("usage: worker.py <job.json> | worker.py --check-quota <agy model id>", file=sys.stderr)
        return 2
    started = time.monotonic()
    raw = None
    try:
        raw = json.loads(Path(args[0]).read_text(encoding="utf-8"))
        result = run_job(check_job(raw))
    except Exception as error:
        print("worker.py: " + str(error), file=sys.stderr)
        try:
            result = write_failure(raw, error, started)
        except OSError as unwritable:
            print("worker.py: " + str(unwritable), file=sys.stderr)
            return 2
        if result is None:
            return 2
    print(result["id"], result["state"], f"{result['duration_s']} s", result.get("reason", "")[:120])
    return 0


if __name__ == "__main__":
    sys.exit(main())
