import json
import re
import shlex
import sys
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest
from worker_rig import (
    BRIEF,
    OMP_MODEL,
    ORCA,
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
    [call] = rig.calls()
    flags = options(call["argv"])
    name = flags["--agent"]
    assert name and re.fullmatch(r"hstack-reader-[0-9a-f]{8}", name)
    assert json.loads(flags.pop("--settings") or "") == {
        "allowNonWorkspaceAccess": False,
        "permissions": {
            "deny": ["command(*)", "mcp(*)", "read_url(*)", "execute_url(*)", "download_url(*)"]
        },
    }
    assert flags == {
        "--input-format": "stream-json",
        "--model": "gemini-4-hydrogen-low",
        "--output-format": "stream-json",
        "--json-schema": str(rig.schema),
        "--print-timeout": "60s",
        "--mode": "plan",
        "--no-server": None,
        "--sandbox": None,
        "--add-dir": str(rig.out_dir / "job-1.agent"),
        "--agent": name,
    }
    # Every user of the machine can read an argument in the process list.
    assert not [arg for arg in call["argv"] if BRIEF.strip() in arg]
    [line] = call["stdin"].splitlines()
    assert json.loads(line) == {"event": "user", "message": {"content": BRIEF}}
    agent = (rig.out_dir / f"job-1.agent/.agents/agents/{name}.md").read_text(encoding="utf-8")
    assert f"\nname: {name}\n" in agent
    assert "\ntools: [read_file, finish]\n" in agent


READ = {"step_type": "tool", "state": "DONE", "tool_name": "read_file"}


@pytest.mark.parametrize(
    ("step", "named"),
    [
        ({"step_type": "tool", "tool_name": "search_web"}, "search_web"),
        ({"step_type": "tool", "tool_name": "list_resources"}, "list_resources"),
        ({"step_type": "subagent", "tool_name": "invoke_subagent"}, "invoke_subagent"),
        ({"step_type": "unknown"}, "unknown"),
    ],
)
def test_an_isolated_agy_job_that_did_more_than_read_fails_and_names_the_step(
    rig: WorkerRig, step: dict[str, Any], named: str
) -> None:
    status = rig.run(rig.job("antigravity", isolated=True), agy_stream(READ, step))
    assert status["state"] == "failed"
    assert status["reason"].startswith(f"an isolated job used {named}; ")
    assert rig.run(rig.job("antigravity"), agy_stream(READ, step))["state"] == "done"


def test_an_isolated_agy_job_takes_a_brief_that_no_argument_could_hold(rig: WorkerRig) -> None:
    rig.brief.write_text("x" * 200_000, encoding="utf-8")
    assert rig.run(rig.job("antigravity", isolated=True), agy_result())["state"] == "done"
    [call] = rig.calls()
    assert json.loads(call["stdin"])["message"]["content"] == "x" * 200_000


def test_an_isolated_agy_job_that_only_read_and_answered_is_done(rig: WorkerRig) -> None:
    quiet: list[dict[str, Any]] = [
        {"step_type": k} for k in ("user_input", "system_message", "agent_response", "finish")
    ]
    quiet.append({"step_type": "finish", "tool_name": "finish"})  # As agy 1.5.31 wrote it.
    assert (
        rig.run(rig.job("antigravity", isolated=True), agy_stream(READ, *quiet))["state"] == "done"
    )


def test_a_timeout_still_names_what_an_isolated_job_did(rig: WorkerRig) -> None:
    stream = agy_stream({"step_type": "tool", "tool_name": "search_web"})
    rig.plan(stream, sleep=20)
    path = rig.write_job(rig.job("antigravity", isolated=True, timeout_s=1))
    assert rig.cli(path, constants={"GRACE_S": 0}).code == 0
    status = rig.status()
    assert status["state"] == "timeout"
    assert status["reason"].startswith("an isolated job used search_web; ")


def test_an_isolated_omp_job_starts_in_an_empty_folder_with_everything_beside_cwd_closed(
    rig: WorkerRig,
) -> None:
    # omp follows a closed link, so one that leads to the project or into it must stay open.
    (rig.root / "link").symlink_to(rig.workspace)
    (rig.workspace / "notes.txt").write_text("x", encoding="utf-8")
    (rig.root / "inside").symlink_to(rig.workspace / "notes.txt")
    (rig.root / "loop").symlink_to(rig.root / "loop")
    # An out_dir inside the project must not make omp start in the project.
    rig.out_dir = rig.workspace
    rig.run(rig.job("omp", isolated=True), omp_stream(*omp_answer()))
    [call] = rig.calls()
    flags = options(call["argv"])
    settings = json.loads(Path(flags.pop("--config") or "").read_text(encoding="utf-8"))
    assert call["cwd"] == str(rig.workspace / "job-1.start")
    assert not list(Path(call["cwd"]).iterdir())
    assert flags["--cwd"] == str(rig.workspace)
    assert "--untrusted-project" in flags
    assert (flags["--model"], flags["--tools"]) == (OMP_MODEL, "read,grep,glob")
    assert flags["--approval-mode"] == "always-ask"
    assert settings["fetch"] == {"enabled": False}
    assert settings["retry"] == {"modelFallback": False}
    closed = {Path(path) for path in settings["tools"]["restrictedFolders"]}
    for outside in (rig.root / "homes", rig.root / "loop", rig.brief, Path("/etc"), Path("/usr")):
        assert outside in closed
    targets = {path.resolve() for path in closed}
    assert not {rig.workspace, rig.workspace / "notes.txt", *rig.workspace.parents} & targets


@pytest.mark.parametrize("harness", ANSWERS)
@pytest.mark.parametrize("place", ORCA)
def test_an_isolated_job_starts_its_cli_in_orca_too(
    rig: WorkerRig, place: str, harness: str
) -> None:
    rig.env |= ORCA[place]
    assert rig.run(rig.job(harness), ANSWERS[harness])["state"] == "blocked"
    assert rig.calls() == []
    assert rig.run(rig.job(harness, isolated=True), ANSWERS[harness])["state"] == "done"
    [call] = rig.calls()
    assert not ORCA[place].keys() & set(call["env_names"])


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
