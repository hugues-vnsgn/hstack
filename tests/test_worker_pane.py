import json
import os
import pty
import signal
import subprocess
import threading
import time
from collections.abc import Iterator, Mapping
from pathlib import Path
from typing import Any

import pytest
from worker_rig import (
    STREAM,
    WorkerRig,
    agy_result,
    agy_stream,
    claude_result,
    wait_until,
)

HOLD = "This pane stays open so you can read the run. Press Enter to close it."
HEADER = "[job-1] gemini-4-hydrogen-low (read)"


@pytest.fixture
def rig(tmp_path: Path) -> Iterator[WorkerRig]:
    rig = WorkerRig(tmp_path)
    yield rig
    rig.close()


def shown(rig: WorkerRig, stdout: str, **env: str) -> list[str]:
    """The pane's lines between the header and the status line of a done run."""
    rig.plan(stdout)
    done = rig.cli("--pane", rig.write_job(rig.job("antigravity")), env=env)
    lines = done.out.splitlines()
    assert (done.code, done.err) == (0, "")
    assert lines[0] == HEADER
    assert lines[-1].startswith("job-1 done ")
    return lines[1:-1]


def tool(name: str, index: int | None = 1, state: str = "ACTIVE", **parameters: Any) -> Any:
    step = {
        "state": state,
        "step_type": "tool",
        "tool_name": name,
        "tool_info": {"name": name, "parameters": parameters},
    }
    return step if index is None else {"step_index": index, **step}


def answer(*deltas: str) -> list[dict[str, str]]:
    return [{"step_type": "agent_response", "text_delta": delta} for delta in deltas]


def test_a_pane_shows_each_tool_while_agy_runs_and_never_the_brief_or_a_secret(
    rig: WorkerRig,
) -> None:
    rig.brief.write_text("BRIEF_BODY: review worker.py and return a verdict.\n")
    rig.plan(STREAM, hold_last_line=True)
    runner = rig.start("--pane", rig.write_job(rig.job("antigravity")))
    assert runner.stdout
    assert [runner.stdout.readline() for _ in range(3)] == [
        f"{HEADER}\n",
        "[tool] read_file plugin/adapters/worker.py:1-80\n",
        "[tool] run_command Git status check\n",
    ]
    assert runner.poll() is None
    assert "job-1.status.json" not in rig.files()
    (rig.root / "release").touch()
    out, err = runner.communicate(timeout=10)
    seconds = rig.status()["duration_s"]
    assert (runner.returncode, err) == (0, "")
    assert out == (
        f"Checked timeout and signal paths.\njob-1 done {seconds} s All checks passed.\n"
    )
    assert (rig.out_dir / "job-1.raw.json").read_text() == STREAM


@pytest.mark.parametrize(
    ("deltas", "expected"),
    [
        (['{"status":"done",', '"summary":"All good."}'], ["All good."]),
        (['{"status":"done","summary":"one\\ntwo\\n"}'], ["one", "two"]),
        (['{"status":"done"}'], ['{"status":"done"}']),
        (['{"status":"done","summary":7}'], ['{"status":"done","summary":7}']),
        (['["summary"]'], ['["summary"]']),
        (["Plain ", "text without a newline"], ["Plain text without a newline"]),
        ([], []),
    ],
    ids=["summary", "two-line summary", "no summary", "a number", "a list", "text", "nothing"],
)
def test_a_pane_shows_a_schema_answer_as_its_summary_and_any_other_answer_as_it_is(
    rig: WorkerRig, deltas: list[str], expected: list[str]
) -> None:
    assert shown(rig, agy_stream(*answer(*deltas))) == expected


def test_a_pane_shows_the_answer_after_every_tool(rig: WorkerRig) -> None:
    steps = [*answer("Early "), tool("read_file", Path="a.py"), *answer("late")]
    assert shown(rig, agy_stream(*steps)) == ["[tool] read_file a.py", "Early late"]


@pytest.mark.parametrize(
    ("name", "parameters", "line"),
    [
        ("read_file", {"Path": "{ws}/src/app.py", "StartLine": 5}, "read_file src/app.py:5"),
        ("read_file", {"Path": "src/app.py", "EndLine": 9}, "read_file src/app.py:1-9"),
        ("list_dir", {"DirectoryPath": "{ws}"}, "list_dir ."),
        ("read_file", {"Path": "/etc/hosts"}, "read_file /etc/hosts"),
        ("grep_search", {"Query": "def main", "SearchPath": "{ws}"}, "grep_search def main in ."),
        ("grep_search", {"Query": "Bearer abc.def", "SearchPath": "{ws}"}, "grep_search ."),
        ("search_web", {"query": "api_key=AIzaSySecretKeyValue12345"}, "search_web"),
        ("read_file", {"Path": "/x/ghp_abcdef1234567890"}, "read_file"),
        ("run_command", {"CommandLine": "git status"}, "run_command"),
        ("run_command", {"toolSummary": "x" * 101}, "run_command " + "x" * 97 + "..."),
        ("run_command", {"toolSummary": "two\nlines"}, "run_command two lines"),
        ("finish", {"summary": "done"}, None),
    ],
)
def test_the_line_a_pane_shows_for_a_tool(
    rig: WorkerRig, name: str, parameters: dict[str, Any], line: str | None
) -> None:
    filled: dict[str, Any] = {
        key: value.replace("{ws}", str(rig.workspace)) if isinstance(value, str) else value
        for key, value in parameters.items()
    }
    expected = [] if line is None else [f"[tool] {line}"]
    assert shown(rig, agy_stream(tool(name, **filled))) == expected


def test_a_pane_shows_a_tool_once_and_again_only_when_it_fails(rig: WorkerRig) -> None:
    steps = [
        tool("run_command", 1, toolSummary="Run tests"),
        tool("run_command", 1, "DONE", toolSummary="Run tests"),
        tool("run_command", 2, toolSummary="Run lint"),
        tool("run_command", 2, "ERROR", toolSummary="Run lint"),
        tool("no_index", None),
        tool("no_index", None, "DONE"),
    ]
    assert shown(rig, agy_stream(*steps)) == [
        "[tool] run_command Run tests",
        "[tool] run_command Run lint",
        "[tool] run_command failed",
        "[tool] no_index",
    ]


def test_a_step_the_pane_cannot_print_costs_neither_the_later_steps_nor_the_capture(
    rig: WorkerRig,
) -> None:
    stream = agy_stream(
        tool("list → files", 1),
        tool("read_file", 2, Path="src/a\0b.py"),
        *answer("y" * 6000),
        tool("next_step", 3),
    )
    lines = shown(rig, stream, PYTHONIOENCODING="ascii")
    assert "[tool] next_step" in lines
    assert not any("files" in line for line in lines)
    assert (rig.out_dir / "job-1.raw.json").read_text() == stream


def test_known_bug_a_finished_run_whose_pane_was_closed_does_not_exit_0(rig: WorkerRig) -> None:
    rig.plan(STREAM, hold_last_line=True)
    runner = rig.start("--pane", rig.write_job(rig.job("antigravity")))
    assert runner.stdout
    runner.stdout.readline()
    runner.stdout.close()
    (rig.root / "release").touch()
    assert runner.wait(timeout=10) != 0
    assert rig.status()["state"] == "done"
    assert (rig.out_dir / "job-1.raw.json").read_text() == STREAM


def test_only_an_antigravity_pane_shows_progress(rig: WorkerRig) -> None:
    rig.plan(STREAM)
    plain = rig.cli(rig.write_job(rig.job("antigravity")))
    rig.plan("".join(STREAM.splitlines(keepends=True)[:-1]) + json.dumps(claude_result()))
    claude = rig.cli("--pane", rig.write_job(rig.job()))
    for done in (plain, claude):
        assert done.code == 0
        assert done.out.startswith("job-1 done ")
        assert done.out.count("\n") == 1


class Pane:
    def __init__(self, rig: WorkerRig, *args: str, **start: Any) -> None:
        self.master, slave = pty.openpty()
        self.captured = b""
        self.runner: subprocess.Popen[str] = rig.start(
            *args, stdin=slave, stdout=slave, stderr=slave, **start
        )
        os.close(slave)
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self) -> None:
        while True:
            try:
                chunk = os.read(self.master, 4096)
            except OSError:
                return
            if not chunk:
                return
            self.captured += chunk

    @property
    def text(self) -> str:
        return self.captured.decode("utf-8", "replace").replace("\r\n", "\n")

    def wait_until_held(self) -> None:
        wait_until(lambda: HOLD in self.text, "the pane staying open")
        time.sleep(0.1)
        assert self.runner.poll() is None

    def press_enter(self) -> int:
        os.write(self.master, b"\n")
        return self.close()

    def close(self) -> int:
        code = self.runner.wait(timeout=10)
        self.reader.join(timeout=0.5)
        return code


def test_a_done_pane_closes_by_itself(rig: WorkerRig) -> None:
    rig.plan(STREAM)
    pane = Pane(rig, "--pane", rig.write_job(rig.job("antigravity")))
    assert pane.close() == 0
    assert "Checked timeout and signal paths.\n" in pane.text
    assert "job-1 done " in pane.text
    assert HOLD not in pane.text


BLOCKED = {"structured_output": {"status": "blocked", "summary": "missing fixture"}}
DENIED = {"denied_actions": [{"action": "command", "display_name": "Bash"}]}


@pytest.mark.parametrize(
    ("state", "result", "plan", "job"),
    [
        ("blocked", BLOCKED, {}, {}),
        ("blocked", {}, {}, {"model": "claude-sonnet-5-5"}),
        ("denied", DENIED, {}, {}),
        ("failed", {"status": "ERROR"}, {}, {}),
        ("timeout", {}, {"sleep": 10}, {"timeout_s": 0.3}),
    ],
)
def test_a_pane_whose_run_is_not_done_stays_open_until_enter_while_wait_returns(
    rig: WorkerRig,
    state: str,
    result: Mapping[str, Any],
    plan: Mapping[str, Any],
    job: Mapping[str, Any],
) -> None:
    rig.plan(agy_result(**result), **plan)
    path = rig.write_job(rig.job("antigravity", **job))
    pane = Pane(rig, "--pane", path, constants={"GRACE_S": 0})
    waited = rig.cli("--wait", path)
    assert (waited.code, waited.err) == (0, "")
    assert waited.out.startswith(f"job-1 {state} ")
    pane.wait_until_held()
    assert waited.out in pane.text
    assert "job-1.lock" not in rig.files()
    assert pane.press_enter() == 0


def test_a_pane_whose_job_cannot_run_stays_open_and_then_exits_2(rig: WorkerRig) -> None:
    pane = Pane(rig, "--pane", rig.write_job(rig.job("antigravity", out_dir=None)))
    pane.wait_until_held()
    assert "worker.py: " in pane.text
    assert pane.press_enter() == 2


def test_ctrl_c_stops_the_run_and_keeps_the_pane_open(rig: WorkerRig) -> None:
    rig.plan(STREAM, sleep=30)
    pane = Pane(rig, "--pane", rig.write_job(rig.job("antigravity")))
    wait_until(rig.calls, "agy starting")
    pane.runner.send_signal(signal.SIGINT)
    pane.wait_until_held()
    assert rig.status()["signal"] == "SIGINT"
    assert pane.press_enter() == 130


@pytest.mark.parametrize("signum", [signal.SIGTERM, signal.SIGHUP])
def test_any_other_stop_signal_closes_a_running_pane(
    rig: WorkerRig, signum: signal.Signals
) -> None:
    rig.plan(STREAM, sleep=30)
    pane = Pane(rig, "--pane", rig.write_job(rig.job("antigravity")))
    wait_until(rig.calls, "agy starting")
    pane.runner.send_signal(signum)
    assert pane.close() == 128 + signum
    assert HOLD not in pane.text


def test_closing_a_held_pane_exits_with_the_runs_own_code(rig: WorkerRig) -> None:
    rig.plan(agy_result(**DENIED))
    pane = Pane(rig, "--pane", rig.write_job(rig.job("antigravity")))
    pane.wait_until_held()
    pane.runner.send_signal(signal.SIGHUP)
    assert pane.close() == 0


def test_a_run_that_is_not_done_stays_open_without_a_terminal_until_a_signal(
    rig: WorkerRig,
) -> None:
    rig.plan(agy_result(**DENIED))
    path = rig.write_job(rig.job("antigravity"))
    runner = rig.start("--pane", path)
    assert rig.cli("--wait", path).out.startswith("job-1 denied ")
    time.sleep(0.3)
    assert runner.poll() is None
    runner.send_signal(signal.SIGTERM)
    out, _ = runner.communicate(timeout=10)
    assert runner.returncode == 0
    assert HOLD not in out


def test_without_the_pane_flag_a_run_in_an_orca_terminal_never_stays_open(rig: WorkerRig) -> None:
    rig.plan(agy_result(**DENIED))
    orca = {"ORCA_TERMINAL_HANDLE": "term_shell", "ORCA_PANE_KEY": "tab:leaf"}
    pane = Pane(rig, rig.write_job(rig.job("antigravity")), env=orca)
    assert pane.close() == 0
    assert pane.text.startswith("job-1 denied ")
    assert pane.text.count("\n") == 1
