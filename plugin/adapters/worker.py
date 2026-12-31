from __future__ import annotations

import codecs
try:
    import fcntl
except ImportError:
    fcntl = None
import json
try:
    import msvcrt
except ImportError:
    msvcrt = None
import os
from pathlib import Path
import re
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import textwrap
import threading
import time
from typing import Callable, Mapping, NamedTuple, Optional, TypedDict

STATES = ("done", "blocked", "denied", "failed", "timeout")
EFFORTS = ("low", "medium", "high", "xhigh")
REQUIRED = ("id", "harness", "brief", "cwd", "model", "effort", "access", "schema_path", "out_dir")
PATHS = ("brief", "cwd", "schema_path", "out_dir", "plugin_dir")
FLAGS = ("trim_claude", "skip_quota_check", "isolated", "review")
DEFAULTS = {"timeout_s": 600, "max_turns": 20, "max_cost_usd": 1}
GRACE_S = 30
DRAIN_S = 2
POLL_S = 1
WAIT_START_S = 10.0
WAIT_POLL_S = 0.1
LOCK_TRIES = 6
CHILD_START_SLACK_S = 2
EMPTY_MCP = '{"mcpServers":{}}'
AGY_BRIEF_LIMIT = 128_000 if os.name == "posix" else 24_000
EDIT_ACCESS = ("edit", "owner-approved")
# The first match wins: a bot chat sets the last variable too, and a bot's worker chat sets it beside a handle.
ORCA_PLACES = (
    ("pane", ("ORCA_TERMINAL_HANDLE", "ORCA_PANE_KEY", "ORCA_TAB_ID")),
    ("bot", ("ORCA_BOT_TOOLS_TOKEN",)),
    ("chat", ("ORCA_STRUCTURED_SESSION",)),
)
HOSTS = Path(__file__).absolute().parent / "hosts"
# What an isolated CLI needs to start and find its own login. Everything else in the environment may be a secret.
ISOLATED_ENV = ("HOME", "USER", "LOGNAME", "PATH", "SHELL", "TMPDIR", "LANG", "LC_ALL", "TERM", "CLAUDE_CONFIG_DIR",
                "USERPROFILE", "USERNAME", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "PATHEXT", "SYSTEMROOT", "COMSPEC")
PANE_HOLD = "This pane stays open so you can read the run. Press Enter to close it."
NEW_PROCESS_GROUP = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0x200)
STOP_SIGNALS = tuple(getattr(signal, name) for name in ("SIGTERM", "SIGHUP", "SIGINT") if hasattr(signal, name))
QUOTA_GROUPS = (("gemini-", "Gemini Models"), ("claude-", "Claude and GPT models"), ("gpt-", "Claude and GPT models"))
TOOL_PATH_KEYS = ("Path", "path", "file_path", "TargetFile", "DirectoryPath", "SearchPath")
TOOL_TEXT_KEYS = ("toolSummary", "Query", "query", "Pattern", "pattern", "Role", "TypeName", "Action")
SECRET_PATTERN = re.compile(
    r"(?i)(?:bearer\s+\S+|basic\s+\S+|gh[pousr]_\w+|github_pat_\w+|sk-[A-Za-z0-9_-]{8,}"
    r"|AIza[0-9A-Za-z_-]{10,}|AKIA[0-9A-Z]{8,}|xox[baprs]-\S+|eyJ[A-Za-z0-9_-]{10,}\."
    r"|private\s+key|(?:token|secret|password|passwd|api[_-]?key|authorization)\s*[:=]"
    r"|--(?:token|secret|password|api-key)\b|://[^/\s:@]+:[^/\s@]+@)"
)
OWN_CLI_MODEL = re.compile(r"claude|anthropic|opus|sonnet|haiku|fable|gemini", re.I)
OMP_REFUSAL = re.compile(r'Tool "[^"]+" (?:requires approval|is blocked by) ')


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
    max_cost_usd: float
    allow: list
    plugin_dir: str
    skip_quota_check: bool
    trim_claude: bool
    isolated: bool
    review: bool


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
    signal: str


class Stopped(BaseException):
    def __init__(self, signum: int):
        super().__init__(signum)
        self.signum = signum
        self.name = signal.Signals(signum).name
        self.reason = "stopped by Ctrl-C (SIGINT)" if self.name == "SIGINT" else f"stopped by {self.name}"


def raise_stopped(signum: int, frame: object) -> None:
    raise Stopped(signum)


class Parsed(NamedTuple):
    harness_error: str
    structured: object
    text: Optional[str]
    denials: list
    usage: dict
    session: Optional[str]


CLAUDE_ACCESS = {
    "read": (["--permission-mode", "dontAsk"], ["Read", "Glob", "Grep"]),
    "edit": (["--permission-mode", "acceptEdits"], ["Read", "Glob", "Grep"]),
    "owner-approved": (["--permission-mode", "bypassPermissions"], []),
}

# agy reads outside cwd and runs commands in plan mode unless its settings say no.
AGY_ISOLATED = {
    "allowNonWorkspaceAccess": False,
    "permissions": {"deny": ["command(*)", "mcp(*)", "read_url(*)", "execute_url(*)", "download_url(*)"]},
}
# No setting turns off agy's web search and subagents. An agent's own tool list does, but keeps the MCP resource tools.
AGY_READER = """\
---
name: {name}
description: Reads the files of one project and answers.
tools: [read_file, finish]
model: inherit
mainAgent: true
subagent: false
---

Do the task in the message. You can only read files of the project.
"""
# Every other step of an isolated job fails it after the run.
AGY_QUIET_STEPS = {("tool", "read_file"), ("user_input", None), ("system_message", None), ("agent_response", None),
                   ("finish", None), ("finish", "finish")}

AGY_ACCESS = {
    "read": ["--mode", "plan"],
    "edit": ["--mode", "accept-edits"],
    "owner-approved": ["--dangerously-skip-permissions"],
}

# omp's own default mode is yolo, so every level names its mode.
OMP_ACCESS = {
    "read": (["--approval-mode", "always-ask"], ["read", "grep", "glob"]),
    "edit": (["--approval-mode", "write"], ["read", "grep", "glob", "edit", "write"]),
    "owner-approved": (["--approval-mode", "yolo"], ["read", "grep", "glob", "edit", "write", "bash"]),
}
# Settings that could start another model, or load the user's own skills into the job.
OMP_SETTINGS = {
    "retry": {"modelFallback": False},
    "advisor": {"enabled": False},
    "skills": {"enablePiUser": False, "enableAgentsUser": False},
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
    if job.get("isolated"):
        cmd += ["--restricted", "--tools", ",".join(tools), "--max-budget-usd", str(job["max_cost_usd"])]
    if job.get("trim_claude", True):
        cmd += ["--setting-sources", "project", "--strict-mcp-config", "--mcp-config", EMPTY_MCP]
    if job.get("plugin_dir"):
        cmd += ["--plugin-dir", job["plugin_dir"]]
    return cmd, prompt


def claude_access(access: str) -> list:
    flags, tools = CLAUDE_ACCESS[access]
    return [*flags, *(["--allowedTools", ",".join(tools)] if tools else [])]


def model_effort(model: str) -> Optional[str]:
    return next((effort for effort in EFFORTS if model.endswith("-" + effort)), None)


def agy_model(job: Job) -> str:
    model = job["model"]
    return model if model_effort(model) else f"{model}-{job['effort']}"


def agy_brief_problem(prompt: str) -> str:
    size = len(prompt.encode("utf-8"))
    if size <= AGY_BRIEF_LIMIT:
        return ""
    return f"brief is {size} bytes, over the {AGY_BRIEF_LIMIT}-byte limit of an antigravity job on this OS"


def claude_on_agy(model: str) -> str:
    if not model.startswith("claude-"):
        return ""
    return f"agy runs no claude-* model for hStack: start {model} through the Claude Code CLI, with harness claude"


def agy_command(job: Job, prompt: str, schema_text: str) -> tuple:
    # Every user of the machine can read an argument, and an isolated job quotes strangers. agy takes no plain text on
    # stdin, only this event.
    isolated = job.get("isolated")
    given, stdin_text = ((["--input-format", "stream-json"],
                          json.dumps({"event": "user", "message": {"content": prompt}}) + "\n")
                         if isolated else (["-p", prompt], None))
    cmd = [shutil.which("agy") or "agy", *given, "--model", agy_model(job),
           "--output-format", "stream-json", "--json-schema", job["schema_path"],
           "--print-timeout", f"{job['timeout_s']}s", *AGY_ACCESS[job["access"]]]
    if isolated:
        folder = Path(job["out_dir"]) / f"{job['id']}.agent"
        # A name that the project cannot know, or its own agent of that name could replace this one.
        name = f"hstack-reader-{secrets.token_hex(4)}"
        agent = folder / ".agents" / "agents" / f"{name}.md"
        agent.parent.mkdir(parents=True, exist_ok=True)
        write_atomic(agent, AGY_READER.format(name=name))
        cmd += ["--no-server", "--sandbox", "--settings", json.dumps(AGY_ISOLATED),
                "--add-dir", str(folder), "--agent", name]
    elif job["allow"]:
        cmd += ["--settings", json.dumps({"permissions": {"allow": job["allow"]}})]
    return cmd, stdin_text


def agy_strayed(job: Job, stdout: str) -> list:
    """The steps of an isolated job that did more than read files and answer."""
    try:
        steps = [event.get("step_update") for event in json_objects(stdout)]
    except ValueError:
        return []
    kinds = {(step.get("step_type"), step.get("tool_name")) for step in steps if isinstance(step, dict)}
    return sorted(str(tool or kind) for kind, tool in kinds - AGY_QUIET_STEPS)


def omp_access(access: str) -> list:
    flags, tools = OMP_ACCESS[access]
    return ["--no-tools", "--tools", ",".join(tools), *flags]


def omp_closed_paths(cwd: Path) -> list:
    """Everything beside the way from the root to cwd. omp closes named paths, and has no setting for an open one."""
    def target(entry: Path) -> Path:
        try:
            return entry.resolve()
        except RuntimeError:  # A link that leads to itself, up to Python 3.12.
            return entry

    way = [cwd, *cwd.parents]
    beside = (entry for folder in cwd.parents for entry in folder.iterdir() if entry not in way)
    # omp follows a closed link, so a link to the way or into cwd would close a part of the project.
    return sorted(str(entry) for entry in beside
                  if target(entry) not in way and not target(entry).is_relative_to(cwd))


def omp_start(job: Job) -> str:
    """An empty folder, because omp reads files such as .env in the folder it starts in."""
    if not job.get("isolated"):
        return job["cwd"]
    empty = Path(job["out_dir"]) / f"{job['id']}.start"
    empty.mkdir(exist_ok=True)
    return str(empty)


def omp_settings(job: Job) -> dict:
    if job.get("isolated"):
        return {**OMP_SETTINGS, "fetch": {"enabled": False}, "tools": {"restrictedFolders": omp_closed_paths(Path(job["cwd"]).resolve())}}
    if not job["allow"] or job["access"] == "owner-approved":
        return OMP_SETTINGS
    # The first match wins, so the last rule keeps a project's own .omp/config.yml from allowing more.
    rules = [{"match": rule, "approval": "allow"} for rule in job["allow"]] + [{"match": "*", "approval": "prompt"}]
    return {**OMP_SETTINGS, "tools": {"approval": {"bash": "prompt"}}, "bash": {"patterns": rules}}


def omp_command(job: Job, prompt: str, schema_text: str) -> tuple:
    flags, tools = OMP_ACCESS[job["access"]]
    if job["allow"] and "bash" not in tools:
        tools = [*tools, "bash"]
    settings = Path(job["out_dir"]) / f"{job['id']}.omp.yml"
    write_atomic(settings, json.dumps(omp_settings(job), indent=2) + "\n")
    project = ["--untrusted-project", "--cwd", str(Path(job["cwd"]).resolve())] if job.get("isolated") else []
    return [shutil.which("omp") or "omp", "-p", "--model", job["model"], "--thinking", job["effort"], *project,
            "--mode", "json", "--output-schema", job["schema_path"],
            "--no-session", "--no-title", "--no-prewalk", "--config", str(settings),
            "--max-time", str(job["timeout_s"]), "--max-cost", str(job["max_cost_usd"]),
            "--no-tools", "--tools", ",".join(tools), *flags], prompt


def orca_place(env: Mapping) -> str:
    """Where Orca runs this session: "pane", "bot", "chat" or "". It never returns a value, because one is a secret."""
    return next((place for place, names in ORCA_PLACES if any(env.get(name) for name in names)), "")


def orca_refusal(job: Job) -> dict:
    """In Orca a worker opens as itself, so this runner starts only a code review or an isolated job there."""
    place = orca_place(os.environ)
    if not place or job.get("review") or job.get("isolated"):
        return {}
    page = ""
    if place != "bot":
        page = "orca-worker.md"
        cli = "agy" if job["harness"] == "antigravity" else job["harness"]
        start = f"read hosts/{page} and start the {cli} CLI in its own terminal"
    elif job["harness"] == "omp":
        start = "a bot chat starts no omp worker, so take the role's next alternative"
    else:
        page = "orca-bot-start.md"
        start = f"read hosts/{page} and run `orca orchestration worker-start`"
    # print_summary cuts a long reason, so the next step comes first and the full path last.
    return {"state": "blocked", "reason": f"in Orca, {start}. worker.py starts only a code review whose verdict counts "
                                          "there, with the job field review" + (f". The page: {HOSTS / page}" if page else "")}


def model_not_for_omp(model: str) -> str:
    *providers, name = model.split("/")
    if OWN_CLI_MODEL.search(name) or "anthropic" in map(str.lower, providers):
        return (f"omp runs no Claude or Gemini model for hStack, because its provider bills per token: start {model} "
                "through its own CLI, with harness claude or antigravity")
    return ""


def omp_refusal(job: Job, prompt: str) -> dict:
    blocked = model_not_for_omp(job["model"])
    if blocked:
        return {"state": "blocked", "reason": blocked}
    if "/" not in job["model"]:
        return {"state": "failed", "reason": f"omp needs an exact <provider>/<model-id>, and guesses at {job['model']}"}
    return {}


def agy_refusal(job: Job, prompt: str) -> dict:
    blocked = claude_on_agy(job["model"])
    if blocked:
        return {"state": "blocked", "reason": blocked}
    # Only an argument has the limit, and a job that Orca starts another way needs its own reason.
    too_long = "" if job.get("isolated") or orca_refusal(job) else agy_brief_problem(prompt)
    return {"state": "failed", "reason": too_long} if too_long else {}


def claude_error(d: dict) -> str:
    if d.get("is_error") or d.get("api_error"):
        return "claude reported an error: " + str(d.get("api_error") or d.get("result") or "is_error")
    if d.get("subtype") not in (None, "success"):
        return "claude reported subtype " + str(d["subtype"])
    return ""


def claude_parse(job: Job, stdout: str, stderr: str) -> Parsed:
    d = last_result(stdout)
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


def agy_parse(job: Job, stdout: str, stderr: str) -> Parsed:
    d = last_result(stdout)
    if "event" in d and "status" not in d:
        return Parsed(
            harness_error="agy stream ended without a result event",
            structured=None,
            text=None,
            denials=["stderr: auto-denied"] if "auto-denied" in stderr else [],
            usage={"input": None, "output": None, "cache_read": None, "cache_create": None,
                   "cost_usd": None, "turns": None},
            session=d.get("conversation_id"))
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


def omp_answer(event: dict) -> Optional[dict]:
    """The details of a yield call that omp accepted. Its status is success or aborted."""
    if event.get("type") != "tool_execution_end" or event.get("toolName") != "yield" or event.get("isError"):
        return None
    return event["result"]["details"]


def omp_error(events: list, messages: list, stderr: str) -> str:
    """Why omp ended without an answer."""
    aborted = [answer["error"] for answer in map(omp_answer, events) if answer and answer.get("error")]
    notices = [event["message"] for event in events if event.get("type") == "notice" and event.get("level") == "error"]
    errors = [message["errorMessage"] for message in messages[-1:] if message.get("errorMessage")]
    printed = re.findall(r"(?im)^error: (.+)$", stderr)
    return "omp ended without an answer: " + next(iter(aborted + notices + errors + printed), "no reason shown")


def omp_outside(job: Job, stdout: str) -> list:
    """The paths outside cwd that an edit job changed. omp's write mode lets its tools leave cwd."""
    if job["access"] != "edit":
        return []
    try:
        paths = omp_writes(json_objects(stdout))
    except ValueError:
        return []
    return [path for path in paths if "://" in path or not is_under(Path(job["cwd"]), path)]


def omp_writes(events: list) -> list:
    """The paths that the write and edit tools changed, without omp's own local:// notes."""
    given = {event["toolCallId"]: event["args"] for event in events if event.get("type") == "tool_execution_start"}
    paths = []
    for event in events:
        if event.get("type") != "tool_execution_end" or event.get("isError"):
            continue
        if event["toolName"] == "write":
            paths.append(given[event["toolCallId"]]["path"])
        elif event["toolName"] == "edit":
            paths += event["result"]["details"].get("editedPaths", [])
    return [path for path in paths if not path.startswith("local://")]


def omp_parse(job: Job, stdout: str, stderr: str) -> Parsed:
    events = json_objects(stdout)
    messages = [event["message"] for event in events
                if event.get("type") == "message_end" and event["message"].get("role") == "assistant"]
    ended = [event for event in events if event.get("type") == "tool_execution_end" and event.get("isError")]
    answers = [answer for answer in map(omp_answer, events) if answer and answer.get("status") == "success"]
    texts = ["".join(part["text"] for part in message["content"] if part["type"] == "text").strip()
             for message in messages]
    usage = [message["usage"] for message in messages]
    return Parsed(
        harness_error="" if answers else omp_error(events, messages, stderr),
        structured=answers[-1].get("data") if answers else None,
        text=next((text for text in reversed(texts) if text), None),
        denials=[event["toolName"] for event in ended
                 if any(OMP_REFUSAL.match(part.get("text", "")) for part in event["result"]["content"])],
        usage={"input": sum(u["input"] for u in usage), "output": sum(u["output"] for u in usage),
               "cache_read": sum(u["cacheRead"] for u in usage), "cache_create": sum(u["cacheWrite"] for u in usage),
               "cost_usd": sum(u["cost"]["total"] for u in usage), "turns": len(messages)},
        session=next((event["id"] for event in events if event.get("type") == "session"), None))


def unwrap_result(value: dict) -> Optional[dict]:
    if value.get("type") == "result":
        return value
    if value.get("event") == "result" and isinstance(value.get("result"), dict):
        return value["result"]
    return None


def json_objects(stdout: str) -> list:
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
    if not objects:
        raise ValueError("stdout holds no JSON object")
    return objects


def last_result(stdout: str) -> dict:
    objects = json_objects(stdout)
    results = [unwrapped for value in objects for unwrapped in (unwrap_result(value),) if unwrapped is not None]
    if results:
        return results[-1]
    last = objects[-1]
    if "event" in last and "conversation_id" not in last:
        session = next((o["conversation_id"] for o in reversed(objects)
                        if isinstance(o.get("conversation_id"), str)), None)
        if session is not None:
            return {**last, "conversation_id": session}
    return last


def is_under(root: Path, entry: str) -> bool:
    root = root.resolve()
    path = (root / os.path.expanduser(entry)).resolve()
    return path == root or root in path.parents


def exists_under(root: Path, entry: object) -> bool:
    return isinstance(entry, str) and bool(entry) and is_under(root, entry) and (root / entry).exists()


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


def names_a_file(job_id: str) -> bool:
    return job_id.isprintable() and Path(job_id).name == job_id


def check_id(job_id: str) -> None:
    if not names_a_file(job_id):
        raise ValueError(f"id {job_id!r} must be one file name of printable characters, with no path separator")


def read_job(path: Path) -> object:
    raw = json.loads(path.read_text(encoding="utf-8"))
    if isinstance(raw, dict):
        raw.update({key: os.path.expanduser(raw[key]) for key in PATHS if isinstance(raw.get(key), str)})
    return raw


def check_job(job: object) -> Job:
    if not isinstance(job, dict):
        raise ValueError("job is not a JSON object")
    missing = [key for key in REQUIRED if key not in job]
    if missing:
        raise ValueError("job is missing " + ", ".join(missing))
    blank = [key for key in REQUIRED if not isinstance(job[key], str) or not job[key]]
    if blank:
        raise ValueError("job needs a non-empty string in " + ", ".join(blank))
    check_id(job["id"])
    if job["harness"] not in HARNESS:
        raise ValueError("unknown harness " + job["harness"])
    if job["access"] not in CLAUDE_ACCESS:
        raise ValueError("unknown access " + job["access"])
    if job["effort"] not in EFFORTS:
        raise ValueError("unknown effort " + job["effort"])
    if "/" not in job["model"] and model_effort(job["model"]) not in (None, job["effort"]):
        raise ValueError(f"model {job['model']} does not run at effort {job['effort']}")
    job = {**DEFAULTS, **job, "allow": [] if job.get("allow") is None else job["allow"]}
    for key in ("timeout_s", "max_cost_usd"):
        if isinstance(job[key], bool) or not isinstance(job[key], (int, float)) or job[key] <= 0:
            raise ValueError(f"{key} must be a positive number")
    if isinstance(job["max_turns"], bool) or not isinstance(job["max_turns"], int) or job["max_turns"] <= 0:
        raise ValueError("max_turns must be a positive integer")
    if not isinstance(job["allow"], list) or not all(isinstance(rule, str) for rule in job["allow"]):
        raise ValueError("allow must be a list of strings")
    if job.get("plugin_dir") is not None and not isinstance(job["plugin_dir"], str):
        raise ValueError("plugin_dir must be a string")
    wrong = [key for key in FLAGS if not isinstance(job.get(key, False), bool)]
    if wrong:
        raise ValueError("job needs true or false in " + ", ".join(wrong))
    if job.get("isolated"):
        opens = [name for name, on in (("access " + job["access"], job["access"] != "read"), ("allow", job["allow"]),
                                       ("plugin_dir", job.get("plugin_dir")),
                                       ("trim_claude false", not job.get("trim_claude", True))) if on]
        if opens:
            raise ValueError("an isolated job only reads, so it takes no " + ", ".join(opens))
    return {**job, **{key: str(Path(job[key]).absolute()) for key in PATHS if job.get(key)}}


def has_output_target(raw: object) -> bool:
    return (isinstance(raw, dict) and all(isinstance(raw.get(key), str) and raw[key] for key in ("id", "out_dir"))
            and names_a_file(raw["id"]))


def write_failure(raw: object, error: BaseException, started: float) -> Optional[Result]:
    if not has_output_target(raw):
        return None
    result: Result = {key: raw[key] for key in ("id", "harness", "model", "effort", "access")
                      if isinstance(raw.get(key), str)}
    detail = ({"reason": error.reason, "signal": error.name} if isinstance(error, Stopped)
              else {"reason": f"{type(error).__name__}: {error}"})
    result.update(state="failed", exit=None, duration_s=round(time.monotonic() - started, 2), **detail)
    out_dir = Path(raw["out_dir"])
    out_dir.mkdir(parents=True, exist_ok=True)
    write_atomic(out_dir / f"{raw['id']}.status.json", json.dumps(result, indent=2) + "\n")
    return result


def quota_group(model: str) -> Optional[str]:
    return next((group for prefix, group in QUOTA_GROUPS if model.startswith(prefix)), None)


def child_env(isolated: bool = False) -> dict:
    given = {name: os.environ[name] for name in ISOLATED_ENV if name in os.environ} if isolated else os.environ
    return {**given, "HINDSIGHT_DISABLE_HOOKS": "1", "HSTACK_WORKER": "1"}


def read_usage(isolated: bool = False) -> dict:
    agy = shutil.which("agy") or "agy"
    done = subprocess.run([agy, "usage", "--output-format", "json"], stdin=subprocess.DEVNULL,
                          capture_output=True, encoding="utf-8", errors="replace", timeout=GRACE_S,
                          env=child_env(isolated))
    return last_result(done.stdout)


def check_quota(model: str, usage: Optional[dict] = None, isolated: bool = False) -> dict:
    group = quota_group(model)
    report = {"model": model, "available": True, "group": group, "buckets": [], "check": "ok", "reason": ""}
    if group is None:
        return {**report, "check": "unknown-model", "reason": f"no agy quota group for {model}"}
    try:
        usage = read_usage(isolated) if usage is None else usage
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


def stop_and_reap(process: subprocess.Popen) -> None:
    stop(process)
    try:
        process.wait(timeout=DRAIN_S)
    except subprocess.TimeoutExpired:
        pass


class RunnerLock:
    def __init__(self, fd: int, path: Path):
        self.fd = fd
        self.path = path

    def release(self, unlink: bool = True) -> None:
        if self.fd < 0:
            return
        fd, self.fd = self.fd, -1
        if fcntl is not None:
            if unlink:
                try:
                    os.unlink(self.path)
                except OSError:
                    pass
            try:
                os.close(fd)
            except OSError:
                pass
            return
        if msvcrt is not None:
            try:
                os.lseek(fd, 0, os.SEEK_SET)
                msvcrt.locking(fd, msvcrt.LK_UNLCK, 1)
            except OSError:
                pass
        try:
            os.close(fd)
        except OSError:
            pass
        if unlink:
            try:
                os.unlink(self.path)
            except OSError:
                pass


def acquire_lock(out_dir: Path, job_id: str) -> RunnerLock:
    out_dir.mkdir(parents=True, exist_ok=True)
    path = out_dir / f"{job_id}.lock"
    fd = os.open(path, os.O_CREAT | os.O_RDWR, 0o644)
    try:
        for attempt in range(LOCK_TRIES):
            try:
                if fcntl is not None:
                    fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                elif msvcrt is not None:
                    os.lseek(fd, 0, os.SEEK_SET)
                    msvcrt.locking(fd, msvcrt.LK_NBLCK, 1)
                break
            except OSError:
                if attempt == LOCK_TRIES - 1:
                    raise
                time.sleep(0.01)
        os.ftruncate(fd, 0)
        os.lseek(fd, 0, os.SEEK_SET)
        os.write(fd, f"{os.getpid():<16}\n".encode("ascii"))
    except BaseException:
        os.close(fd)
        raise
    (out_dir / f"{job_id}.status.json").unlink(missing_ok=True)
    return RunnerLock(fd, path)


def lock_state(path: Path) -> str:
    try:
        fd = os.open(path, os.O_RDWR)
    except FileNotFoundError:
        return "absent"
    except OSError:
        return "running"
    try:
        if fcntl is not None:
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except OSError:
                return "running"
            empty = os.fstat(fd).st_size == 0
            try:
                fcntl.flock(fd, fcntl.LOCK_UN)
            except OSError:
                pass
            return "absent" if empty else "dead"
        if msvcrt is not None:
            try:
                os.lseek(fd, 0, os.SEEK_SET)
                msvcrt.locking(fd, msvcrt.LK_NBLCK, 1)
            except OSError:
                return "running"
            empty = os.fstat(fd).st_size == 0
            try:
                os.lseek(fd, 0, os.SEEK_SET)
                msvcrt.locking(fd, msvcrt.LK_UNLCK, 1)
            except OSError:
                pass
            return "absent" if empty else "dead"
        return "dead"
    finally:
        try:
            os.close(fd)
        except OSError:
            pass


def elapsed_s(text: str) -> int:
    days, _, clock = text.rpartition("-")
    seconds = 0
    for part in clock.split(":"):
        seconds = seconds * 60 + int(part)
    return seconds + int(days or 0) * 86400


def runs_cli(pid: int, cli: str, started: float) -> bool:
    try:
        done = subprocess.run(["ps", "-o", "etime=", "-o", "comm=", "-p", str(pid)], stdin=subprocess.DEVNULL,
                              capture_output=True, encoding="utf-8", errors="replace", timeout=GRACE_S)
        fields = done.stdout.strip().split(None, 1)
        if len(fields) != 2 or Path(fields[1]).name != cli:
            return False
        return abs(time.time() - elapsed_s(fields[0]) - started) <= CHILD_START_SLACK_S
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return False


def stop_leftover(record: Path) -> str:
    if os.name != "posix":
        return ""
    try:
        child = json.loads(record.read_text(encoding="utf-8"))
        pid, cli, started = int(child["pid"]), str(child["cli"]), float(child["started"])
    except (OSError, ValueError, KeyError, TypeError):
        return ""
    record.unlink(missing_ok=True)
    if not runs_cli(pid, cli, started):
        return f"; its {cli} (pid {pid}) no longer runs"
    try:
        os.killpg(pid, signal.SIGKILL)
    except OSError as error:
        return f"; could not stop its leftover {cli} (pid {pid}): {error.strerror}"
    return f"; stopped its leftover {cli} (pid {pid}) and its process group"


def check_wait_job(raw: object) -> None:
    if not isinstance(raw, dict):
        raise ValueError("job is not a JSON object")
    missing = [key for key in ("id", "out_dir") if key not in raw]
    if missing:
        raise ValueError("job is missing " + ", ".join(missing))
    blank = [key for key in ("id", "out_dir") if not isinstance(raw[key], str) or not raw[key]]
    if blank:
        raise ValueError("job needs a non-empty string in " + ", ".join(blank))
    check_id(raw["id"])
    if not Path(raw["out_dir"]).is_absolute():
        raise ValueError(f"--wait needs an absolute out_dir, got {raw['out_dir']!r}: "
                         "the runner and the waiter resolve a relative one against their own cwd")
    timeout_s = raw.get("timeout_s", DEFAULTS["timeout_s"])
    if isinstance(timeout_s, bool) or not isinstance(timeout_s, (int, float)) or timeout_s <= 0:
        raise ValueError("timeout_s must be a positive number")


def fresh_status(path: Path, job_mtime: float) -> Optional[Result]:
    try:
        if path.stat().st_mtime + 0.001 < job_mtime:
            return None
        return json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return None


def wait_job(raw: object, job_mtime: float = 0.0, start_s: Optional[float] = None,
             poll_s: Optional[float] = None) -> Result:
    check_wait_job(raw)
    wait_start = WAIT_START_S if start_s is None else start_s
    wait_poll = WAIT_POLL_S if poll_s is None else poll_s
    out_dir = Path(raw["out_dir"])
    status_path = out_dir / f"{raw['id']}.status.json"
    lock_path = out_dir / f"{raw['id']}.lock"
    lost = f"lost runner for {raw['id']}: exited without writing {status_path.name}"
    started = time.monotonic()
    seen_running = False
    while True:
        status = fresh_status(status_path, job_mtime)
        if status is not None:
            return status
        state = lock_state(lock_path)
        status = fresh_status(status_path, job_mtime)
        if status is not None:
            return status
        if state == "running":
            seen_running = True
        elif state == "dead":
            try:
                stale = bool(job_mtime) and lock_path.stat().st_mtime + 0.001 < job_mtime
            except OSError:
                stale = False
            if seen_running or not stale:
                raise RuntimeError(lost + stop_leftover(out_dir / f"{raw['id']}.child"))
        elif seen_running:
            raise RuntimeError(lost + stop_leftover(out_dir / f"{raw['id']}.child"))
        if not seen_running and time.monotonic() - started >= wait_start:
            raise RuntimeError(f"lost runner for {raw['id']}: did not start within {wait_start} s")
        time.sleep(wait_poll)


def clean_detail(value: str) -> str:
    compact = " ".join(value.split())
    if not compact or SECRET_PATTERN.search(compact):
        return ""
    return compact[:97] + "..." if len(compact) > 100 else compact


def display_path(raw_path: str, cwd: str) -> str:
    compact = " ".join(raw_path.split())
    if not compact or SECRET_PATTERN.search(compact):
        return ""
    try:
        root = Path(cwd).resolve()
        resolved = (root / compact).resolve() if not Path(compact).is_absolute() else Path(compact).resolve()
        if resolved == root:
            return "."
        if root in resolved.parents:
            return resolved.relative_to(root).as_posix()
    except (OSError, ValueError):
        pass
    return "..." + compact[-197:] if len(compact) > 200 else compact


def line_span(params: dict) -> str:
    start = params.get("StartLine")
    end = params.get("EndLine")
    has_start = isinstance(start, int) and not isinstance(start, bool)
    has_end = isinstance(end, int) and not isinstance(end, bool)
    if has_start and has_end:
        return f":{start}-{end}"
    if has_start:
        return f":{start}"
    if has_end:
        return f":1-{end}"
    return ""


def format_tool_step(step: dict, cwd: str) -> Optional[str]:
    info = step.get("tool_info") if isinstance(step.get("tool_info"), dict) else {}
    name = step.get("tool_name") or info.get("name") or "tool"
    if not isinstance(name, str) or not name or name == "finish":
        return None
    if step.get("state") == "ERROR":
        return f"[tool] {name} failed"
    params = info.get("parameters") if isinstance(info.get("parameters"), dict) else {}
    path_key = next((k for k in TOOL_PATH_KEYS if isinstance(params.get(k), str) and params[k]), None)
    base_path = display_path(params[path_key], cwd) if path_key else ""
    shown_path = base_path + line_span(params) if base_path else ""
    query_key = next((k for k in ("Query", "query", "Pattern", "pattern")
                      if isinstance(params.get(k), str) and params[k]), None)
    if path_key in ("SearchPath", "DirectoryPath") and query_key:
        query = clean_detail(params[query_key])
        detail = f"{query} in {shown_path}" if query and shown_path else (shown_path or query)
    elif shown_path:
        detail = shown_path
    else:
        text_key = next((k for k in TOOL_TEXT_KEYS if isinstance(params.get(k), str) and params[k]), None)
        detail = clean_detail(params[text_key]) if text_key else ""
    return f"[tool] {name} {detail}" if detail else f"[tool] {name}"


def shown_answer(text: str) -> str:
    try:
        value = json.loads(text)
    except ValueError:
        return text
    return value["summary"] if isinstance(value, dict) and isinstance(value.get("summary"), str) else text


def show(line: str, stream: object) -> None:
    """Print a line. A terminal that is gone or cannot encode it never changes how the run ends."""
    if stream is None:
        return
    encoding = getattr(stream, "encoding", None) or "utf-8"
    try:
        print(line.encode(encoding, "backslashreplace").decode(encoding), file=stream, flush=True)
    except OSError:
        # Python flushes the unwritten rest at exit, and exits 120 if that fails too.
        devnull = os.open(os.devnull, os.O_WRONLY)
        os.dup2(devnull, stream.fileno())
        os.close(devnull)


class Progress:
    """Shows a run's steps in its pane. Each CLI's own class reads that CLI's events."""

    def __init__(self, out: object, cwd: str):
        self.out = out
        self.cwd = cwd
        self.pending = ""
        self.answer = ""
        self.seen_tools: set = set()
        self.unindexed_tool_active = False
        self.lock = threading.Lock()
        self.closed = False

    def feed(self, chunk: str) -> None:
        with self.lock:
            if self.closed:
                return
            self.pending += chunk
            while "\n" in self.pending:
                line, self.pending = self.pending.split("\n", 1)
                self.handle_line(line)

    def finish(self) -> None:
        with self.lock:
            self.closed = True
            if self.pending:
                self.handle_line(self.pending)
                self.pending = ""
            if self.answer:
                show(shown_answer(self.answer).rstrip("\n"), self.out)

    def handle_line(self, raw_line: str) -> None:
        stripped = raw_line.strip()
        if not stripped.startswith("{"):
            return
        try:
            payload = json.loads(stripped)
        except ValueError:
            return
        if isinstance(payload, dict):
            self.handle_event(payload)

    def handle_event(self, payload: dict) -> None:
        raise NotImplementedError


class AgyProgress(Progress):
    def handle_event(self, payload: dict) -> None:
        if payload.get("event") != "step_update":
            return
        step = payload.get("step_update")
        if not isinstance(step, dict):
            return
        step_type = step.get("step_type")
        if step_type == "tool":
            index = step.get("step_index")
            state = step.get("state")
            if index is not None:
                if index in self.seen_tools and state != "ERROR":
                    return
                self.seen_tools.add(index)
            elif state == "DONE" and self.unindexed_tool_active:
                self.unindexed_tool_active = False
                return
            else:
                self.unindexed_tool_active = state == "ACTIVE"
            formatted = format_tool_step(step, self.cwd)
            if formatted:
                show(formatted, self.out)
        elif step_type == "agent_response":
            delta = step.get("text_delta")
            if isinstance(delta, str):
                self.answer += delta


class OmpProgress(Progress):
    def handle_event(self, payload: dict) -> None:
        answer = omp_answer(payload)
        if answer:
            self.answer = json.dumps(answer["data"]) if "data" in answer else str(answer.get("error", ""))
        name = payload.get("toolName")
        started, failed = payload.get("type") == "tool_execution_start", payload.get("isError")
        if name == "yield" or not (started or failed):
            return
        step = {"tool_name": name, "state": "ERROR" if failed else "ACTIVE",
                "tool_info": {"parameters": payload.get("args")}}
        show(format_tool_step(step, self.cwd), self.out)


class Harness(NamedTuple):
    command: Callable                    # (job, prompt, schema_text) -> (argv, stdin text or None)
    parse: Callable                      # (job, stdout, stderr) -> Parsed
    access: Callable                     # (access level) -> the flags it gives the CLI
    refusal: Callable = lambda job, prompt: {}  # the state and reason that end the job before the CLI starts, or {}
    model: Callable = lambda job: job["model"]  # the model id that the CLI gets
    has_quota: bool = False
    progress: Optional[type] = None
    outside: Callable = lambda job, stdout: []  # the paths outside cwd that the job changed against its access level
    start: Callable = lambda job: job["cwd"]    # the folder the CLI is started in
    strayed: Callable = lambda job, stdout: []  # the tools an isolated job used and should not have had


HARNESS: dict = {
    "claude": Harness(claude_command, claude_parse, claude_access),
    "antigravity": Harness(agy_command, agy_parse, AGY_ACCESS.get, agy_refusal, agy_model, True, AgyProgress,
                           strayed=agy_strayed),
    "omp": Harness(omp_command, omp_parse, omp_access, omp_refusal, progress=OmpProgress, outside=omp_outside,
                   start=omp_start),
}


def is_tty(stream: object) -> bool:
    try:
        if getattr(stream, "isatty", lambda: False)() is not True:
            return False
        fd = stream.fileno()
        return type(fd) is int and os.isatty(fd)
    except (AttributeError, OSError, TypeError, ValueError):
        return False


def hold_pane() -> None:
    try:
        if is_tty(sys.stdin):
            show(PANE_HOLD, sys.stdout)
            try:
                sys.stdin.readline()
            except (EOFError, OSError):
                pass
            return
        threading.Event().wait()
    except Stopped:
        pass


def feed(process: subprocess.Popen, text: str) -> None:
    stream, process.stdin = process.stdin, None

    def write() -> None:
        try:
            data = memoryview(text.encode("utf-8"))
            written = 0
            with stream:
                while written < len(data):
                    count = stream.write(data[written:])
                    if not count:
                        break
                    written += count
        except OSError:
            pass
    threading.Thread(target=write, daemon=True).start()


def pump(stream: object, chunks: list, lock: threading.Lock, stopped: threading.Event,
         on_chunk: Optional[Callable[[str], None]] = None) -> threading.Thread:
    decoder = codecs.getincrementaldecoder("utf-8")("replace")

    def keep(text: str) -> None:
        nonlocal on_chunk
        if not text:
            return
        with lock:
            if stopped.is_set():
                return
            chunks.append(text)
        if on_chunk is not None:
            try:
                on_chunk(text)
            except Exception:
                on_chunk = None

    def read() -> None:
        try:
            while True:
                data = stream.read(4096)
                if not data:
                    break
                keep(decoder.decode(data))
            keep(decoder.decode(b"", final=True))
        except (OSError, ValueError):
            pass
        finally:
            try:
                stream.close()
            except OSError:
                pass

    thread = threading.Thread(target=read, daemon=True)
    thread.start()
    return thread


def wait(process: subprocess.Popen, timeout_s: float, stdin_text: Optional[str],
         progress: Optional[Progress] = None) -> tuple:
    deadline = time.monotonic() + timeout_s
    lock = threading.Lock()
    stopped = threading.Event()
    out_chunks: list = []
    err_chunks: list = []
    out_thread = pump(process.stdout, out_chunks, lock, stopped, progress.feed if progress is not None else None)
    err_thread = pump(process.stderr, err_chunks, lock, stopped)
    exited = False
    if stdin_text is not None:
        feed(process, stdin_text)
    while True:
        try:
            process.wait(timeout=max(0, min(POLL_S, deadline - time.monotonic())))
            exited = True
            break
        except subprocess.TimeoutExpired:
            if time.monotonic() >= deadline:
                break
    if not exited:
        stop_and_reap(process)
    drain_deadline = time.monotonic() + DRAIN_S
    for thread in (out_thread, err_thread):
        thread.join(timeout=max(0, drain_deadline - time.monotonic()))
    stopped.set()
    if progress is not None:
        try:
            progress.finish()
        except Exception:
            pass
    with lock:
        stdout, stderr = "".join(out_chunks), "".join(err_chunks)
    return (process.returncode if exited else None), stdout, stderr, not exited


def execute(job: Job, cmd: list, flags: list, stdin_text: Optional[str], out_dir: Path,
            progress: Optional[Progress] = None) -> dict:
    limit = job["timeout_s"] + GRACE_S
    stdin = subprocess.DEVNULL if stdin_text is None else subprocess.PIPE
    group = {"start_new_session": True} if os.name == "posix" else {"creationflags": NEW_PROCESS_GROUP}
    try:
        process = subprocess.Popen(cmd, cwd=HARNESS[job["harness"]].start(job), stdin=stdin, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, bufsize=0, env=child_env(job.get("isolated", False)),
                                   **group)
    except OSError as error:
        return {"exit": None, "state": "failed", "reason": f"could not start {cmd[0]}: {error}"}
    record = out_dir / f"{job['id']}.child"
    try:
        if os.name == "posix":
            write_atomic(record, json.dumps({"pid": process.pid, "cli": Path(cmd[0]).name,
                                             "started": time.time()}) + "\n")
        code, stdout, stderr, timed_out = wait(process, limit, stdin_text, progress)
    except Stopped:
        stop_and_reap(process)
        raise
    finally:
        record.unlink(missing_ok=True)
    (out_dir / f"{job['id']}.raw.json").write_text(stdout, encoding="utf-8")
    (out_dir / f"{job['id']}.stderr.txt").write_text(stderr, encoding="utf-8")
    if timed_out:
        result = {"argv_flags": flags, "exit": None, "state": "timeout", "reason": f"no exit within {limit} s"}
    else:
        result = judge(job, flags, code, stdout, stderr)
    outside = HARNESS[job["harness"]].outside(job, stdout)
    if outside:
        # Before every other reason, because git status in the checkout does not show these files.
        result["reason"] = f"edit access changed files outside cwd: {', '.join(outside)}; {result['reason']}"
        result["state"] = "timeout" if timed_out else "failed"
    strayed = HARNESS[job["harness"]].strayed(job, stdout) if job.get("isolated") else []
    if strayed:
        result["reason"] = f"an isolated job used {', '.join(strayed)}; {result['reason']}"
        result["state"] = "timeout" if timed_out else "failed"
    return result


def judge(job: Job, flags: list, code: int, stdout: str, stderr: str) -> dict:
    try:
        parsed = HARNESS[job["harness"]].parse(job, stdout, stderr)
    except ValueError:
        return {"argv_flags": flags, "exit": code, "state": "failed",
                "reason": "stdout is not JSON: " + (stdout[:200] + stderr[:200]).strip()}
    state, reason = check_files(job, *classify(parsed, code), parsed.structured)
    return {"argv_flags": flags, "exit": code, "state": state, "reason": reason,
            **{key: value for key, value in parsed._asdict().items() if key != "harness_error"}}


def run_job(job: Job, out: Optional[object] = None) -> Result:
    out_dir = Path(job["out_dir"])
    prompt = Path(job["brief"]).read_text(encoding="utf-8")
    schema_text = Path(job["schema_path"]).read_text(encoding="utf-8")
    harness = HARNESS[job["harness"]]
    result: Result = {key: job[key] for key in ("id", "harness", "model", "effort", "access")}
    started = time.monotonic()
    refused = harness.refusal(job, prompt) or orca_refusal(job)
    progress = harness.progress(out, job["cwd"]) if out is not None and harness.progress and not refused else None
    if progress is not None:
        show(f"[{job['id']}] {harness.model(job)} ({job['access']})", out)
    if harness.has_quota and not refused:
        quota = ({"check": "skipped", "available": True}
                 if job.get("skip_quota_check") else check_quota(harness.model(job), isolated=job.get("isolated", False)))
        result["quota_check"] = quota["check"]
        if not quota["available"]:
            refused = {"state": "blocked", "reason": "agy quota: " + quota["reason"]}
    if refused:
        result.update(exit=None, **refused)
    else:
        cmd, stdin_text = harness.command(job, prompt, schema_text)
        flags = [arg for arg in cmd[1:] if arg.startswith("--") and arg != prompt]
        result.update(execute(job, cmd, flags, stdin_text, out_dir, progress=progress))
    result["duration_s"] = round(time.monotonic() - started, 2)
    write_atomic(out_dir / f"{job['id']}.status.json", json.dumps(result, indent=2) + "\n")
    return result


def print_summary(result: Result) -> None:
    reason = " ".join(result.get("reason", "").split())[:120]
    show(f"{result['id']} {result['state']} {result['duration_s']} s {reason}", sys.stdout)


def run_file(path: str, out: Optional[object]) -> Optional[Result]:
    started = time.monotonic()
    raw = None
    lock = None
    stopped = None
    try:
        raw = read_job(Path(path))
        if has_output_target(raw):
            lock = acquire_lock(Path(raw["out_dir"]), raw["id"])
        result = run_job(check_job(raw), out=out)
    except (Exception, Stopped) as error:
        if isinstance(error, Stopped):
            stopped = error
        else:
            show(f"worker.py: {error}", sys.stderr)
        result = None
        if lock is not None:
            try:
                result = write_failure(raw, error, started)
            except OSError as unwritable:
                show(f"worker.py: {unwritable}", sys.stderr)
    finally:
        if lock is not None:
            lock.release(unlink=True)
    if result is not None:
        print_summary(result)
    if stopped is not None:
        raise stopped
    return result


SMALLEST_SCHEMA = """\
  {"type": "object", "required": ["status", "summary"], "additionalProperties": false, "properties":
   {"status": {"type": "string", "enum": ["done", "blocked"]}, "summary": {"type": "string"}}}"""


def help_section(title: str, names: object, about: dict, note: str = "") -> str:
    names = list(names)
    width = max(len(name) for name in names) + 4
    rows = [textwrap.fill(about[name], 100, initial_indent=f"  {name}".ljust(width), subsequent_indent=" " * width,
                          break_long_words=False, break_on_hyphens=False) for name in names]
    return "\n".join([title, *([textwrap.fill(note, 100)] if note else []), *rows])


def access_flags(access: str) -> str:
    return "; ".join(f"{name}: {' '.join(harness.access(access))}" for name, harness in HARNESS.items()) + "."


def help_text() -> str:
    edits = " or ".join(EDIT_ACCESS)
    commands = {
        "<job.json>": (
            "Run the job, write its status file last and print one summary line. In Orca this runs only a job with "
            "review or isolated."),
        "--pane": (
            "The same run in a terminal pane, started as `worker.py --pane <job.json>; exit`. An antigravity "
            "or omp job prints `[<id>] <model> (<access>)`, a `[tool] <name> <detail>` line per tool step and the "
            "answer at the end. A claude job prints no progress. On done the runner exits, and `; exit` closes the "
            f"pane. On any other result, a bad job file included, it prints `{PANE_HOLD}` and holds until Enter or a signal. "
            "Ctrl-C stops the run, writes its status file and holds. SIGTERM or SIGHUP stops the run and writes its "
            "status file without a hold. Without --pane the runner never holds."),
        "--wait": (
            "Wait in another shell for this job's status file. A status file older than the job file does not count. "
            "There is no deadline while the runner holds its lock. After a runner's SIGKILL on macOS or Linux, --wait "
            "stops the CLI it left, named in <out_dir>/<id>.child, and the `lost runner` line says so."),
        "--check-quota": (
            "Print model, available, group, buckets, check and reason as JSON, and run no job. available is false only "
            "when check is exhausted, which means a bucket is empty. check is unreadable when `agy usage` fails or "
            "changed shape, and unknown-model when no quota group fits the id. Neither blocks a start."),
    }
    fields = {
        "id": "Names the files of this run in out_dir, so it is one file name.",
        "harness": f"{', '.join(HARNESS)}.",
        "brief": (
            "Path of the prompt file. claude, omp and an isolated antigravity job get it on stdin. Any other "
            "antigravity job gets it as an argument, which other users of the machine can see, and ends failed before "
            f"agy starts if it is over {AGY_BRIEF_LIMIT:,} bytes, the limit on this OS."),
        "cwd": "Folder the CLI runs in.",
        "model": (
            "Model id for the harness. An antigravity job takes gemini-4-neon or gemini-4-neon-high, and a level in the "
            "id must match effort. A claude-* model with harness antigravity ends blocked before agy starts, and "
            "the reason names the Claude CLI route. An omp job takes the exact <provider>/<model-id> that `omp models` "
            "lists. A Claude or Gemini model there ends blocked before omp starts, because omp's provider bills it per "
            "token."),
        "effort": f"{', '.join(EFFORTS)}.",
        "access": f"{', '.join(CLAUDE_ACCESS)}. See Access levels.",
        "schema_path": (
            "Path of the JSON schema for the answer. Its `status` is done or blocked, with a `summary`. For "
            f"{edits} access it may add `files_changed`, the paths the job created or changed, relative to cwd. Tell "
            "the worker to leave out a file it deleted."),
        "out_dir": "Absolute path of the folder for the result files. --wait refuses a relative one.",
        "timeout_s": (
            f"Optional, default {DEFAULTS['timeout_s']}. Seconds for the run. The deadline is timeout_s plus {GRACE_S} "
            "seconds."),
        "max_turns": f"Optional, default {DEFAULTS['max_turns']}. Turn limit of a claude job.",
        "max_cost_usd": (
            f"Optional, default {DEFAULTS['max_cost_usd']}. Dollars that an omp job or an isolated claude job may spend. "
            "The CLI then sends no new request, and the job ends failed."),
        "allow": (
            "Optional, default none. List of allow rules added to the access level, in the harness's own syntax. For "
            "claude, `Bash(git commit *)`: without the * a rule matches only that exact command. claude needs no rule "
            "for git status, log, diff or show. For antigravity, `command(git commit)`: a command prefix, with no *. For "
            "omp, `git commit *`: without the * it matches only that exact command, and with it never the bare one. "
            "omp refuses a chain, pipe, redirect or variable. Without a rule, an omp job with read or edit access has no "
            "shell tool. With owner-approved access it runs any command, and allow changes nothing."),
        "plugin_dir": "Optional. Folder a claude job loads with --plugin-dir, trimmed or not.",
        "skip_quota_check": (
            "Optional, default false. An antigravity job first checks its model's quota pool. An empty bucket ends the "
            "job blocked, naming the bucket and its reset. An unreadable check never blocks. true skips the check."),
        "trim_claude": (
            "Optional, default true. A claude job loads no user settings, plugins, hooks or MCP servers, and still "
            "loads the project's settings. false keeps the full setup. The runner never passes --bare. An omp job loads "
            "none of the user's MCP servers or skills. By omp's own help it loads no extensions or memory either. "
            "hStack has tried that with a project's extension only."),
        "isolated": (
            "Optional, default false. true is for a brief that quotes text from strangers. The CLI starts without your "
            "environment variables, except names such as HOME and PATH, and gets tools to read files under cwd only. "
            "agy also reads its own plugins. It needs read access, and takes no allow, plugin_dir or trim_claude false. "
            "claude and omp load no MCP server. agy still starts yours and can list and read their resources. An agy "
            "job that did anything but read files and answer ends failed after the run, or timeout past the deadline, and "
            "the reason names the step. "
            "omp closes what lies beside cwd when the job starts, but not what appears there later. Each CLI keeps its "
            "own login."),
        "review": (
            "Optional, default false. true is only for a code review whose verdict counts. In an Orca pane, chat or bot "
            "chat, a job with neither review nor isolated ends blocked before any CLI or quota check starts. The reason "
            "names the page that starts the worker in its own Orca terminal, or through worker-start in a bot chat. "
            "Outside Orca review changes nothing."),
    }
    access = {
        "read": access_flags("read"),
        "edit": access_flags("edit") + (
            " omp's file tools can also write outside cwd. Such a job ends failed, or timeout past the deadline, and the "
            "reason names the paths. Not named: a write by an allowed command, and any in a job that a signal stopped."),
        "owner-approved": access_flags("owner-approved") + " Only when the task states that the owner approved it.",
    }
    states = {
        "done": "The worker answered done.",
        "blocked": "The worker answered blocked, or the runner did not start the CLI: an empty agy quota, a "
                   "Claude or Gemini model on a CLI that hStack does not use for it, or in Orca a job with neither "
                   "review nor isolated.",
        "denied": "A tool was denied, even when the worker answered done or agy reported SUCCESS.",
        "failed": (
            "The CLI did not start, exited non-zero even after a done answer, reported an error or gave no usable "
            f"answer. Or an {edits} job answered done with a files_changed path that is missing under cwd or outside "
            "it, or an omp job with edit access wrote outside cwd, or an isolated agy job did more than read files "
            "and answer. Or a signal stopped the run. Any other error, such "
            "as a bad job field, also ends here, with the exception's type and message in reason."),
        "timeout": (
            f"The CLI had not exited at the deadline, timeout_s plus {GRACE_S} seconds, so the runner stopped it and "
            "its whole process group."),
    }
    status = {
        "id": "From the job.",
        "harness": "From the job.",
        "model": "From the job.",
        "effort": "From the job.",
        "access": "From the job.",
        "argv_flags": "The CLI's flags without their values. Only when the CLI started.",
        "state": f"{', '.join(STATES)}.",
        "reason": "The worker's summary, or why the run ended in this state.",
        "structured": "The answer that follows the schema.",
        "text": "The answer as text.",
        "denials": "The denied tools.",
        "usage": "input, output, cache_read, cache_create, cost_usd and turns.",
        "session": "The CLI's session id.",
        "exit": (
            "The CLI's exit code, or null when it did not start or was stopped. omp exits 3 at max_cost_usd and 4 "
            "when the worker gives up without an answer."),
        "duration_s": "Seconds the job took.",
        "quota_check": "Antigravity only: ok, exhausted, unreadable, unknown-model or skipped.",
        "signal": "Name of the signal. Only after a stop by signal.",
    }
    files = {
        "<id>.raw.json": (
            "The CLI's raw stdout. For antigravity and omp it holds one JSON event per line. For antigravity the last "
            "is the result event."),
        "<id>.stderr.txt": "The CLI's raw stderr.",
        "<id>.omp.yml": "The settings of an omp job, with its allow rules.",
        "<id>.start": "The empty folder an isolated omp job starts in.",
        "<id>.agent": "The folder with the agent of an isolated antigravity job.",
    }
    run_exits = {
        "0": "The status file is written, whatever its state.",
        "2": (
            "No status file is written: bad command line, a job file with no readable id and out_dir, an out_dir that "
            "cannot be written, or another live runner with this id."),
        **{str(128 + signum): f"{signum.name} stopped the run." for signum in STOP_SIGNALS},
    }
    wait_exits = {
        "0": "This run's status file exists. --wait prints the summary line. Read the file for the state.",
        "1": (
            "`lost runner ...`: the runner exited without a status file, or did not start within "
            f"{WAIT_START_S:g} seconds."),
        "2": "The job file is unreadable, or it has no usable id, a relative out_dir or a bad timeout_s.",
    }
    return "\n\n".join([
        "Run one headless Claude Code, Antigravity or omp worker and write its result to <out_dir>/<id>.status.json.",
        "Usage:\n  worker.py [--pane] <job.json>\n  worker.py --wait <job.json>\n"
        "  worker.py --check-quota <agy model id>\n  worker.py --help",
        help_section("Commands", commands, commands),
        help_section("Job fields, a JSON object", Job.__annotations__, fields,
                     "A relative path starts at the folder the runner was started in, not at cwd."),
        "Smallest file for schema_path\n" + SMALLEST_SCHEMA,
        help_section("Access levels, with the flags each CLI gets", CLAUDE_ACCESS, access),
        help_section("States", STATES, states),
        help_section("Status file, <out_dir>/<id>.status.json, written last", Result.__annotations__, status,
                     "structured, text, denials, usage and session appear only when the runner could read the CLI's "
                     "output."),
        help_section("Beside the status file", files, files),
        help_section("Exit codes of a run", run_exits, run_exits,
                     "A signal stops the CLI's process group too. The status file then says failed, with exit null, a "
                     "signal key and a reason that starts with `stopped by`."),
        help_section("Exit codes of --wait", wait_exits, wait_exits),
        "--check-quota and --help exit 0.",
    ])


def main(argv: Optional[list] = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if args in (["--help"], ["-h"]):
        show(help_text(), sys.stdout)
        return 0
    if len(args) == 2 and args[0] == "--check-quota":
        show(json.dumps(check_quota(args[1]), indent=2), sys.stdout)
        return 0
    if len(args) == 2 and args[0] == "--wait":
        try:
            job_path = Path(args[1])
            raw = read_job(job_path)
            job_mtime = job_path.stat().st_mtime
            check_wait_job(raw)
        except (OSError, ValueError) as error:
            show(f"worker.py: {error}", sys.stderr)
            return 2
        try:
            result = wait_job(raw, job_mtime=job_mtime)
        except (OSError, ValueError, RuntimeError) as error:
            show(f"worker.py: {error}", sys.stderr)
            return 1
        print_summary(result)
        return 0
    pane = args[:1] == ["--pane"]
    if pane:
        args = args[1:]
    for signum in STOP_SIGNALS:
        signal.signal(signum, raise_stopped)
    try:
        if len(args) == 1:
            result = run_file(args[0], sys.stdout if pane else None)
        else:
            show("usage: worker.py [--pane] <job.json> | worker.py --wait <job.json> | "
                 "worker.py --check-quota <agy model id>", sys.stderr)
            result = None
    except Stopped as stopped:
        if pane and stopped.name == "SIGINT":
            hold_pane()
        return 128 + stopped.signum
    if pane and (result is None or result["state"] != "done"):
        hold_pane()
    return 2 if result is None else 0


if __name__ == "__main__":
    sys.exit(main())
