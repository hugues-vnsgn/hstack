"""worker.py with harness omp. The shapes of the events come from omp 19.8.14.

The fake omp prints a planned stream. It does not enforce an access level, an allow rule, the
schema or a limit, and it never delays, retries or loses its connection.
"""

import json
import signal
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest
from worker_rig import (
    BRIEF,
    OMP_MODEL,
    OMP_STREAM,
    WorkerRig,
    omp_answer,
    omp_call,
    omp_message,
    omp_stream,
    options,
    wait_until,
)

HEADER = f"[job-1] {OMP_MODEL} (read)"
REFUSED = 'Tool "bash" requires approval but no interactive UI available.\nOptions:\n  1. Set'
LAST_RULE = {"match": "*", "approval": "prompt"}


@pytest.fixture
def rig(tmp_path: Path) -> Iterator[WorkerRig]:
    rig = WorkerRig(tmp_path)
    yield rig
    rig.close()


def started(rig: WorkerRig) -> tuple[dict[str, str | None], dict[str, Any]]:
    """The flags and the settings of the last omp that the runner started."""
    call = rig.calls()[-1]
    assert call["cli"] == "omp"
    flags = options(call["argv"])
    settings = flags.pop("--config")
    assert settings
    return flags, json.loads(Path(settings).read_text(encoding="utf-8"))


@pytest.mark.parametrize(
    ("access", "tools", "mode"),
    [
        ("read", "read,grep,glob", "always-ask"),
        ("edit", "read,grep,glob,edit,write", "write"),
        ("owner-approved", "read,grep,glob,edit,write,bash", "yolo"),
    ],
)
def test_an_omp_job_starts_omp_with_exactly_these_flags(
    rig: WorkerRig, access: str, tools: str, mode: str
) -> None:
    """omp's own default mode is yolo, so a level that names no mode would allow everything."""
    rig.run(rig.job("omp", access=access, effort="xhigh"), omp_stream(*omp_answer()))
    flags, settings = started(rig)
    assert flags == {
        "-p": None,
        "--model": OMP_MODEL,
        "--thinking": "xhigh",
        "--mode": "json",
        "--output-schema": str(rig.schema),
        "--no-session": None,
        "--no-title": None,
        "--no-prewalk": None,
        "--max-time": "60",
        "--max-cost": "1",
        "--no-tools": None,
        "--tools": tools,
        "--approval-mode": mode,
    }
    assert "bash" not in settings
    assert settings["retry"] == {"modelFallback": False}
    assert settings["advisor"] == {"enabled": False}


@pytest.mark.parametrize(
    ("access", "tools", "mode"),
    [
        ("read", "read,grep,glob,bash", "always-ask"),
        ("edit", "read,grep,glob,edit,write,bash", "write"),
    ],
)
def test_an_allow_rule_adds_the_shell_for_that_command_and_no_other(
    rig: WorkerRig, access: str, tools: str, mode: str
) -> None:
    """A project's own .omp/config.yml comes after these rules, so the last one must match all."""
    job = rig.job("omp", access=access, allow=["pytest", "git add *"])
    rig.run(job, omp_stream(*omp_answer()))
    flags, settings = started(rig)
    assert (flags["--tools"], flags["--approval-mode"]) == (tools, mode)
    assert settings["tools"] == {"approval": {"bash": "prompt"}}
    assert settings["bash"]["patterns"] == [
        {"match": "pytest", "approval": "allow"},
        {"match": "git add *", "approval": "allow"},
        LAST_RULE,
    ]


def test_an_owner_approved_job_gets_no_rule_that_would_refuse_a_command(rig: WorkerRig) -> None:
    job = rig.job("omp", access="owner-approved", allow=["pytest"])
    rig.run(job, omp_stream(*omp_answer()))
    assert not started(rig)[1].keys() & {"bash", "tools"}


def test_omp_reads_a_long_brief_on_stdin_and_never_as_an_argument(rig: WorkerRig) -> None:
    brief = BRIEF + "x" * 200_000
    rig.brief.write_text(brief)
    assert rig.run(rig.job("omp"), omp_stream(*omp_answer()), read_delay=0.3)["state"] == "done"
    [call] = rig.calls()
    assert call["stdin"] == brief
    assert brief not in call["argv"]


@pytest.mark.parametrize(
    "model",
    [
        "claude-opus-5-6",
        "gemini-4-neon",
        "some-gateway/anthropic/claude-opus-5.6",
        "some-gateway/Claude-Sonnet-5.6",
        "anthropic/opus",
        "google/gemini-4-neon",
        "some-host/sonnet-5.6",
    ],
)
def test_a_claude_or_gemini_model_ends_blocked_before_omp_starts(
    rig: WorkerRig, model: str
) -> None:
    status = rig.run(rig.job("omp", model=model), omp_stream(*omp_answer()))
    assert (status["state"], status["exit"]) == ("blocked", None)
    assert model in status["reason"]
    assert "own CLI" in status["reason"]
    assert (rig.calls(), rig.files()) == ([], ["job-1.status.json"])


def test_a_model_without_its_provider_never_starts_omp(rig: WorkerRig) -> None:
    """omp matches a bare name loosely, so it could run another model."""
    status = rig.run(rig.job("omp", model="deepseek"), omp_stream(*omp_answer()))
    assert (status["state"], rig.calls()) == ("failed", [])
    assert "<provider>/<model-id>" in status["reason"]


def test_an_omp_model_whose_name_ends_in_a_level_runs_at_any_effort(rig: WorkerRig) -> None:
    job = rig.job("omp", model="some-host/some-medium", effort="high")
    assert rig.run(job, omp_stream(*omp_answer()))["state"] == "done"
    assert started(rig)[0]["--thinking"] == "high"


def test_the_status_file_of_a_real_omp_stream(rig: WorkerRig) -> None:
    (rig.workspace / "out.txt").touch()
    status = rig.run(rig.job("omp", access="edit"), OMP_STREAM)
    summary = status["structured"].pop("summary")
    assert summary.startswith("Read sample.txt (2 lines")
    assert status.pop("duration_s") >= 0
    assert status.pop("argv_flags")
    cost = status["usage"].pop("cost_usd")
    assert 0.0006 < cost < 0.0007
    assert status == {
        "id": "job-1",
        "harness": "omp",
        "model": OMP_MODEL,
        "effort": "low",
        "access": "edit",
        "state": "done",
        "reason": summary,
        "exit": 0,
        "structured": {"status": "done", "files_changed": ["out.txt"]},
        "text": "done",
        "denials": [],
        "usage": {
            "input": 877,
            "output": 357,
            "cache_read": 15104,
            "cache_create": 0,
            "turns": 3,
        },
        "session": "01a2b7dd-a856-7525-8828-16f8100f2187",
    }
    assert rig.files() == [
        "job-1.omp.yml",
        "job-1.raw.json",
        "job-1.status.json",
        "job-1.stderr.txt",
    ]


@pytest.mark.parametrize(
    "text",
    [
        REFUSED,
        'Tool "bash" is blocked by tool policy.\nReason: Blocked by bash pattern: touch *',
        'Tool "bash" is blocked by user policy.\nTo allow: remove "tools.approval.bash: deny"',
    ],
)
def test_a_refused_tool_ends_denied_even_when_the_answer_says_done(
    rig: WorkerRig, text: str
) -> None:
    call = omp_call("bash", {"command": "touch x"}, text, is_error=True)
    status = rig.run(rig.job("omp"), omp_stream(*call, *omp_answer()))
    assert (status["state"], status["denials"]) == ("denied", ["bash"])
    assert status["structured"]["status"] == "done"


def test_a_tool_that_fails_or_prints_the_words_of_a_refusal_is_no_denial(rig: WorkerRig) -> None:
    calls = [
        *omp_call("read", {"path": "gone.md"}, "File not found: gone.md", is_error=True),
        *omp_call("read", {"path": "notes.md"}, REFUSED),
        *omp_call("grep", {"pattern": "x"}, f"notes.md:1: {REFUSED}", is_error=True),
        *omp_call("yield", {}, "Output does not match schema: summary", is_error=True),
    ]
    status = rig.run(rig.job("omp"), omp_stream(*calls, *omp_answer()))
    assert (status["state"], status["denials"]) == ("done", [])


@pytest.mark.parametrize(
    ("access", "path", "state"),
    [
        ("edit", "src/a.py", "done"),
        ("edit", "{ws}/a.py", "done"),
        ("edit", "local://notes.md", "done"),
        ("edit", "../a.py", "failed"),
        ("edit", "~/a.py", "failed"),
        ("edit", "/etc/a", "failed"),
        ("edit", "ssh://host/a.py", "failed"),
        ("owner-approved", "../a.py", "done"),
    ],
)
@pytest.mark.parametrize("tool", ["write", "edit"])
def test_an_edit_job_that_changed_a_file_outside_its_cwd_fails(
    rig: WorkerRig, access: str, path: str, state: str, tool: str
) -> None:
    """omp's write mode lets both tools leave the working directory."""
    path = path.replace("{ws}", str(rig.workspace))
    call = (
        omp_call("write", {"path": path, "content": "x"})
        if tool == "write"
        else omp_call("edit", {"input": "..."}, details={"editedPaths": ["b.py", path]})
    )
    status = rig.run(rig.job("omp", access=access), omp_stream(*call, *omp_answer()))
    assert status["state"] == state
    assert ("outside cwd: " + path in status["reason"]) is (state == "failed")


def test_a_file_outside_the_cwd_is_named_beside_a_denial(rig: WorkerRig) -> None:
    """After a denied run the lead reads `git status`, which shows no file outside the checkout."""
    wrote = omp_call("write", {"path": "../a.py", "content": "x"})
    denied = omp_call("bash", {"command": "touch x"}, REFUSED, is_error=True)
    status = rig.run(rig.job("omp", access="edit"), omp_stream(*wrote, *denied, *omp_answer()))
    assert (status["state"], status["denials"]) == ("failed", ["bash"])
    assert "outside cwd: ../a.py" in status["reason"]
    assert "permission denials: bash" in status["reason"]


def test_a_write_that_failed_outside_the_cwd_changed_nothing(rig: WorkerRig) -> None:
    call = omp_call("write", {"path": "/etc/a", "content": "x"}, "EACCES", is_error=True)
    job = rig.job("omp", access="edit")
    assert rig.run(job, omp_stream(*call, *omp_answer()))["state"] == "done"


GAVE_UP = omp_call("yield", {"error": "no"}, details={"status": "aborted", "error": "I gave up"})
CAPPED = {"type": "notice", "level": "error", "message": "Cost cap reached", "source": "cost-gate"}
LATE = omp_message(stopReason="aborted", errorMessage="Deadline exceeded")
RETRIED = omp_message(stopReason="error", errorMessage="overloaded")


@pytest.mark.parametrize(
    ("events", "plan", "state", "reason"),
    [
        (omp_answer("blocked", summary="needs git"), {}, "blocked", "needs git"),
        ([RETRIED, omp_message("ok"), *omp_answer()], {}, "done", "main"),
        (omp_answer(), {"exit": 4}, "failed", "harness exited 4"),
        (GAVE_UP, {"exit": 4, "stderr": "Error: I gave up\n"}, "failed", "I gave up"),
        ([omp_message(), CAPPED], {"exit": 3}, "failed", "Cost cap reached"),
        ([LATE], {"exit": 1}, "failed", "Deadline exceeded"),
        ([omp_message("text only")], {}, "failed", "without an answer: no reason shown"),
        (
            [],
            {"exit": 1, "stderr": "1 | code\nerror: No API key found for x.\n  at y"},
            "failed",
            "No API key found for x.",
        ),
    ],
    ids=["blocked", "retry", "bad exit", "gave up", "cost", "time", "no answer", "no login"],
)
def test_the_state_of_an_omp_run(
    rig: WorkerRig, events: list[dict[str, Any]], plan: dict[str, Any], state: str, reason: str
) -> None:
    status = rig.run(rig.job("omp"), omp_stream(*events), **plan)
    assert (status["state"], status["exit"]) == (state, plan.get("exit", 0))
    assert reason in status["reason"]


def test_a_model_that_omp_does_not_know_fails_with_omps_own_words(rig: WorkerRig) -> None:
    status = rig.run(rig.job("omp"), "", exit=1, stderr=f'Model "{OMP_MODEL}" not found\n')
    assert status["state"] == "failed"
    assert f'Model "{OMP_MODEL}" not found' in status["reason"]


def test_a_job_sets_its_own_cost_cap(rig: WorkerRig) -> None:
    rig.run(rig.job("omp", max_cost_usd=0.25), omp_stream(*omp_answer()))
    assert started(rig)[0]["--max-cost"] == "0.25"


def shown(rig: WorkerRig, *events: dict[str, Any]) -> list[str]:
    """The pane's lines between the header and the status line of a done run."""
    rig.plan(omp_stream(*events, *omp_answer(summary="All good.")))
    done = rig.cli("--pane", rig.write_job(rig.job("omp")))
    lines = done.out.splitlines()
    assert (done.code, done.err) == (0, "")
    assert (lines[0], lines[-2]) == (HEADER, "All good.")
    assert lines[-1].startswith("job-1 done ")
    return lines[1:-2]


def test_a_pane_shows_each_omp_tool_and_never_a_command_or_a_secret(rig: WorkerRig) -> None:
    lines = shown(
        rig,
        *omp_call("read", {"path": "src/app.py"}),
        *omp_call("grep", {"pattern": "Bearer abc.def", "path": "src"}),
        *omp_call("bash", {"command": "deploy --token abc"}, "exit code 1", is_error=True),
        *omp_call("edit", {"input": "@@:open a.py"}),
        *omp_call("yield", {}, "Output does not match schema", is_error=True),
    )
    assert lines == [
        "[tool] read src/app.py",
        "[tool] grep src",
        "[tool] bash",
        "[tool] bash failed",
        "[tool] edit",
    ]


def test_a_pane_shows_a_step_while_omp_still_runs(rig: WorkerRig) -> None:
    rig.plan(OMP_STREAM, hold_last_line=True)
    runner = rig.start("--pane", rig.write_job(rig.job("omp", access="edit")))
    assert runner.stdout
    lines = [runner.stdout.readline() for _ in range(4)]
    steps = ["read sample.txt", "grep HERON", "write out.txt"]
    assert lines == [f"[job-1] {OMP_MODEL} (edit)\n", *(f"[tool] {step}\n" for step in steps)]
    assert runner.poll() is None
    assert "job-1.status.json" not in rig.files()


def test_a_stopped_omp_job_says_so_and_a_wait_reads_it(rig: WorkerRig) -> None:
    rig.plan(OMP_STREAM, sleep=30)
    path = rig.write_job(rig.job("omp"))
    runner = rig.start(path)
    wait_until(rig.calls, "omp starting")
    runner.send_signal(signal.SIGTERM)
    assert runner.wait(timeout=10) == 128 + signal.SIGTERM
    waited = rig.cli("--wait", path)
    assert waited.out.startswith("job-1 failed ")
    assert rig.status()["reason"] == "stopped by SIGTERM"


def test_an_omp_job_past_its_deadline_ends_in_a_timeout(rig: WorkerRig) -> None:
    rig.plan(OMP_STREAM, sleep=30)
    path = rig.write_job(rig.job("omp", timeout_s=0.3))
    assert rig.cli(path, constants={"GRACE_S": 0}).code == 0
    assert rig.status()["state"] == "timeout"


def test_a_file_outside_the_cwd_is_named_after_a_timeout(rig: WorkerRig) -> None:
    rig.plan(omp_stream(*omp_call("write", {"path": "../a.py", "content": "x"})), sleep=30)
    path = rig.write_job(rig.job("omp", access="edit", timeout_s=1))
    assert rig.cli(path, constants={"GRACE_S": 0}).code == 0
    status = rig.status()
    assert status["state"] == "timeout"
    assert "outside cwd: ../a.py" in status["reason"]


def test_a_gateway_with_claude_in_its_name_runs_another_vendors_model(rig: WorkerRig) -> None:
    job = rig.job("omp", model="claude-gateway/deepseek/deepseek-v9")
    assert rig.run(job, OMP_STREAM)["state"] == "done"
