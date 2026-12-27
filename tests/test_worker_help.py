import importlib.util
import json
import re
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest
from worker_rig import WORKER, WorkerRig, help_rows


@pytest.fixture
def rig(tmp_path: Path) -> Iterator[WorkerRig]:
    rig = WorkerRig(tmp_path)
    yield rig
    rig.close()


@pytest.fixture(scope="module")
def worker() -> Any:
    spec = importlib.util.spec_from_file_location("worker_for_help", WORKER)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_help_prints_the_same_text_for_both_flags_and_exits_0(rig: WorkerRig) -> None:
    long, short = rig.cli("--help"), rig.cli("-h")
    assert (long.code, long.err) == (0, "")
    assert long == short
    for form in ("[--pane] <job.json>", "--wait <job.json>", "--check-quota <agy model id>"):
        assert f"worker.py {form}" in long.out
    assert (rig.files(), rig.calls()) == ([], [])


def test_help_describes_every_job_field_the_code_reads(worker: Any) -> None:
    fields = help_rows("Job fields")
    read = re.findall(r'\bjob(?:\[|\.get\()"(\w+)"', WORKER.read_text(encoding="utf-8"))
    assert {*worker.Job.__annotations__, *read} == set(fields)
    optional = {name for name, text in fields.items() if text.startswith("Optional")}
    assert optional == set(fields) - set(worker.REQUIRED)
    assert "default 600" in fields["timeout_s"]
    assert "default 20" in fields["max_turns"]


def test_help_shows_an_allow_rule_for_each_cli_that_matches_a_command_with_arguments() -> None:
    rules = re.findall(r"`(\w+\(.+?\))`", help_rows("Job fields")["allow"])
    assert rules == ["Bash(git commit *)", "command(git commit)"]
    assert "For omp, `git commit *`:" in help_rows("Job fields")["allow"]


def test_the_schema_that_help_shows_asks_for_an_answer_the_runner_accepts(worker: Any) -> None:
    _, _, rest = worker.help_text().partition("\nSmallest file for schema_path\n")
    schema = json.loads(rest.split("\n\n")[0])
    assert schema["required"] == list(schema["properties"]) == ["status", "summary"]
    assert set(schema["properties"]["status"]["enum"]) == {"done", "blocked"}
    for status in schema["properties"]["status"]["enum"]:
        answer = {"status": status, "summary": "why"}
        output = json.dumps({"status": "SUCCESS", "structured_output": answer})
        parsed = worker.HARNESS["antigravity"].parse({}, output, "")
        assert worker.classify(parsed, 0) == (status, "why")


def test_help_describes_every_state_and_status_key(worker: Any) -> None:
    assert list(help_rows("States")) == list(worker.STATES)
    assert list(help_rows("Status file")) == list(worker.Result.__annotations__)


def test_help_gives_the_flags_of_each_access_level(worker: Any) -> None:
    levels = help_rows("Access levels")
    assert levels.keys() == worker.CLAUDE_ACCESS.keys() == worker.AGY_ACCESS.keys()
    assert levels.keys() == worker.OMP_ACCESS.keys()
    for level, mode in (("read", "always-ask"), ("edit", "write"), ("owner-approved", "yolo")):
        assert f"--approval-mode {mode}" in levels[level].split("omp: ")[1]
    assert "--permission-mode dontAsk --allowedTools Read,Glob,Grep" in levels["read"]
    assert "--mode accept-edits" in levels["edit"]
    assert "--dangerously-skip-permissions" in levels["owner-approved"]


def test_help_lists_the_exit_codes_of_a_run_a_stop_and_a_wait() -> None:
    run = help_rows("Exit codes of a run")
    assert run.keys() == {"0", "2", "129", "130", "143"}
    assert ("SIGHUP" in run["129"], "SIGINT" in run["130"], "SIGTERM" in run["143"]) == (True,) * 3
    assert help_rows("Exit codes of --wait").keys() == {"0", "1", "2"}
