import json
import shlex
import sys
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest
from worker_rig import (
    BRIEF,
    OMP_MODEL,
    SCHEMA,
    TESTS,
    WorkerRig,
    agy_result,
    agy_stream,
    claude_result,
    omp_answer,
    omp_stream,
    options,
)

ANSWERS: dict[str, Any] = {
    "claude": claude_result(),
    "antigravity": agy_result(),
    "omp": omp_stream(*omp_answer()),
}


@pytest.fixture
def rig(tmp_path: Path) -> Iterator[WorkerRig]:
    """A rig whose home folder does not hold the workspace, and whose stubs need no variable."""
    rig = WorkerRig(tmp_path)
    home = rig.root / "homes/me"
    home.mkdir(parents=True)
    rig.env |= {"HOME": str(home), "BENNY_CANARY": "secret-7391", "GH_TOKEN": "secret-7392"}
    fake = [sys.executable, "-I", "-S", str(TESTS / "fake_agent.py"), str(rig.root)]
    for name in ("claude", "agy", "omp"):
        stub = rig.bin / name
        stub.unlink()
        stub.write_text(f'#!/bin/sh\nexec {shlex.join([*fake, name])} "$@"\n')
        stub.chmod(0o755)
    yield rig
    rig.close()


@pytest.mark.parametrize("harness", ANSWERS)
def test_an_isolated_cli_gets_no_variable_of_the_caller_but_a_few_names(
    rig: WorkerRig, harness: str
) -> None:
    rig.run(rig.job(harness), ANSWERS[harness])
    assert rig.run(rig.job(harness, isolated=True), ANSWERS[harness])["state"] == "done"
    plain, isolated = [set(call["env_names"]) for call in rig.calls()]
    assert {"BENNY_CANARY", "GH_TOKEN"} <= plain
    # A shell adds the last names itself.
    assert isolated - {"PWD", "SHLVL", "_", "OLDPWD", "LC_CTYPE", "__CF_USER_TEXT_ENCODING"} == {
        "HINDSIGHT_DISABLE_HOOKS",
        "HSTACK_WORKER",
        "HOME",
        "PATH",
    }


def test_the_quota_check_of_an_isolated_job_gets_no_secret_either(rig: WorkerRig) -> None:
    rig.run(rig.job("antigravity", isolated=True, skip_quota_check=False), agy_result())
    usage, run = rig.calls()
    assert usage["argv"][0] == "usage"
    for call in (usage, run):
        assert not {"BENNY_CANARY", "GH_TOKEN"} & set(call["env_names"])


def test_an_isolated_claude_job_loses_the_shell_and_the_folders_outside(rig: WorkerRig) -> None:
    rig.run(rig.job(isolated=True, max_cost_usd=0.5), claude_result())
    assert options(rig.calls()[0]["argv"]) == {
        "-p": None,
        "--model": "claude-sonnet-5-5",
        "--effort": "low",
        "--output-format": "json",
        "--json-schema": json.dumps(SCHEMA),
        "--no-session-persistence": None,
        "--permission-prompts": "none",
        "--max-turns": "20",
        "--permission-mode": "dontAsk",
        "--allowedTools": "Read,Glob,Grep",
        "--restricted": None,
        "--tools": "Read,Glob,Grep",
        "--max-budget-usd": "0.5",
        "--setting-sources": "project",
        "--strict-mcp-config": None,
        "--mcp-config": '{"mcpServers":{}}',
    }


def test_an_isolated_agy_job_joins_no_server_and_leaves_its_folder_for_nothing(
    rig: WorkerRig,
) -> None:
    rig.run(rig.job("antigravity", isolated=True), agy_result())
    flags = options(rig.calls()[0]["argv"])
    assert json.loads(flags.pop("--settings") or "") == {
        "allowNonWorkspaceAccess": False,
        "permissions": {
            "deny": ["command(*)", "mcp(*)", "read_url(*)", "execute_url(*)", "download_url(*)"]
        },
    }
    assert flags == {
        "-p": BRIEF,
        "--model": "gemini-4-hydrogen-low",
        "--output-format": "stream-json",
        "--json-schema": str(rig.schema),
        "--print-timeout": "60s",
        "--mode": "plan",
        "--no-server": None,
        "--sandbox": None,
    }


def test_an_isolated_agy_job_that_searched_the_web_fails_and_names_the_tool(rig: WorkerRig) -> None:
    def tool(name: str) -> dict[str, Any]:
        return {"step_type": "tool", "state": "DONE", "tool_name": name}

    searched = agy_stream(tool("read_file"), tool("search_web"))
    status = rig.run(rig.job("antigravity", isolated=True), searched)
    assert status["state"] == "failed"
    assert status["reason"].startswith("an isolated job used search_web; ")
    read = agy_stream(tool("read_file"), tool("grep_search"), tool("list_dir"))
    assert rig.run(rig.job("antigravity", isolated=True), read)["state"] == "done"
    assert rig.run(rig.job("antigravity"), searched)["state"] == "done"


def test_an_isolated_omp_job_starts_outside_the_project_with_the_home_folders_closed(
    rig: WorkerRig,
) -> None:
    rig.run(rig.job("omp", isolated=True), omp_stream(*omp_answer()))
    [call] = rig.calls()
    flags = options(call["argv"])
    settings = json.loads(Path(flags.pop("--config") or "").read_text(encoding="utf-8"))
    assert call["cwd"] == str(rig.out_dir)
    assert flags["--cwd"] == str(rig.workspace)
    assert "--untrusted-project" in flags
    assert (flags["--model"], flags["--tools"]) == (OMP_MODEL, "read,grep,glob")
    assert flags["--approval-mode"] == "always-ask"
    assert settings["fetch"] == {"enabled": False}
    assert settings["retry"] == {"modelFallback": False}
    closed = settings["tools"]["restrictedFolders"]
    assert closed == [str(rig.root / "homes"), "/Volumes", "/etc", "/private/etc"]


def test_an_isolated_omp_job_in_the_home_folder_says_where_to_put_the_project(
    rig: WorkerRig,
) -> None:
    project = rig.root / "homes/me/project"
    project.mkdir()
    status = rig.run(rig.job("omp", isolated=True, cwd=str(project)))
    assert (status["state"], rig.calls()) == ("failed", [])
    assert "check the project out in a temporary folder" in status["reason"]
    answered = rig.run(rig.job("omp", cwd=str(project)), omp_stream(*omp_answer()))
    assert answered["state"] == "done"


@pytest.mark.parametrize(
    ("fields", "named"),
    [
        ({"access": "edit"}, "access edit"),
        ({"access": "owner-approved"}, "access owner-approved"),
        ({"allow": ["Bash(git log *)"]}, "allow"),
        ({"plugin_dir": "/opt/plugin"}, "plugin_dir"),
        ({"trim_claude": False}, "trim_claude false"),
    ],
)
def test_an_isolated_job_that_asks_for_more_than_reading_starts_nothing(
    rig: WorkerRig, fields: dict[str, Any], named: str
) -> None:
    status = rig.run(rig.job(isolated=True, **fields), claude_result())
    assert (status["state"], rig.calls()) == ("failed", [])
    assert status["reason"].endswith(f"an isolated job only reads, so it takes no {named}")
