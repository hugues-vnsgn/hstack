"""Run the plugin's session hooks as Claude Code and Google Antigravity run them."""

import json
import os
import re
import subprocess
from collections.abc import Mapping
from pathlib import Path

import pytest

PLUGIN = Path(__file__).resolve().parent.parent / "plugin"
MODE = PLUGIN / "skills/hugues-mode"
HOSTS = PLUGIN / "adapters/hosts"
PANE = HOSTS / "orca-pane.md"
BOT = HOSTS / "orca-bot.md"

PANE_VARIABLES = ("ORCA_TERMINAL_HANDLE", "ORCA_PANE_KEY", "ORCA_TAB_ID")
TOKEN = "bot-token-canary-3f9c71d2"

PANES: Mapping[str, Mapping[str, str]] = {
    "no-pane": {},
    "empty-pane-variables": dict.fromkeys(PANE_VARIABLES, ""),
    **{name: {name: "probe-value"} for name in PANE_VARIABLES},
    "whole-pane": dict.fromkeys(PANE_VARIABLES, "probe-value"),
}
TOKENS: Mapping[str, Mapping[str, str]] = {
    "no-token": {},
    "empty-token": {"ORCA_BOT_TOOLS_TOKEN": ""},
    "token": {"ORCA_BOT_TOOLS_TOKEN": TOKEN},
}
ROOT_VARIABLE = {"claude": "CLAUDE_PLUGIN_ROOT", "antigravity": "PLUGIN_ROOT"}
SCRIPTS = {
    "claude": [str(PLUGIN / "hooks/host-detect.sh")],
    "antigravity": ["sh", str(PLUGIN / "hooks/host-detect.sh"), "antigravity"],
}


@pytest.fixture
def root(tmp_path: Path) -> Path:
    """An installed plugin whose path holds a space and the two characters JSON reserves."""
    link = tmp_path / 'we"ird\\plug in'
    link.symlink_to(PLUGIN)
    return link


@pytest.fixture(params=["python3", "no-python3"])
def path(request: pytest.FixtureRequest, tmp_path: Path) -> str:
    """PATH with a working python3, or with the Windows stub that exists and exits 49."""
    if request.param == "python3":
        return os.environ["PATH"]
    stub = tmp_path / "stub/python3"
    stub.parent.mkdir()
    stub.write_text("#!/bin/sh\necho 'Python was not found' >&2\nexit 49\n")
    stub.chmod(0o755)
    return f"{stub.parent}{os.pathsep}{os.environ['PATH']}"


def _command(host: str, event: str) -> str:
    if host == "antigravity":
        (hook,) = json.loads((PLUGIN / "hooks.json").read_text())["hstack"][event]
    else:
        (entry,) = json.loads((PLUGIN / "hooks/hooks.json").read_text())["hooks"][event]
        (hook,) = entry["hooks"]
    assert hook["type"] == "command"
    return str(hook["command"])


def _run(argv: list[str], env: Mapping[str, str], cwd: Path, stdin: str = "{}") -> str:
    result = subprocess.run(
        argv, input=stdin, env=dict(env), cwd=cwd, capture_output=True, text=True, timeout=10
    )
    assert TOKEN not in result.stdout + result.stderr
    assert (result.returncode, result.stderr) == (0, "")
    return result.stdout


def _message(host: str, output: str) -> str:
    """The one message in the exact shape that host accepts."""
    value = json.loads(output)
    if host == "antigravity":
        message = value["injectSteps"][0]["systemMessage"]["systemMessage"]
        assert value == {"injectSteps": [{"systemMessage": {"systemMessage": message}}]}
    else:
        message = value["hookSpecificOutput"]["additionalContext"]
        shape = {"hookEventName": "SessionStart", "additionalContext": message}
        assert value == {"hookSpecificOutput": shape}
    assert isinstance(message, str)
    return message


def _named(message: str, root: Path) -> set[Path]:
    """Every file the message names, as a path in this checkout."""
    pattern = re.escape(str(root)) + r"/([\w./-]*\w)"
    rest = re.sub(pattern, "", message)
    assert "/" not in rest and ".md" not in rest, f"a path outside the plugin root: {rest}"
    named = {PLUGIN / name for name in re.findall(pattern, message)}
    assert {page for page in named if not page.is_file()} == set()
    return named


@pytest.mark.parametrize("token", TOKENS)
@pytest.mark.parametrize("pane", PANES)
@pytest.mark.parametrize("host", ["claude", "antigravity"])
def test_a_session_is_told_to_read_the_page_of_its_own_host_and_ade(
    host: str, pane: str, token: str, root: Path, path: str, tmp_path: Path
) -> None:
    env = {"PATH": path, ROOT_VARIABLE[host]: str(root), **PANES[pane], **TOKENS[token]}
    cwd = root if host == "antigravity" else tmp_path
    output = _run(["sh", "-c", _command(host, "SessionStart")], env, cwd)

    in_pane = "probe-value" in PANES[pane].values()
    in_bot_chat = token == "token" and not in_pane
    if host == "claude" and not in_pane and not in_bot_chat:
        assert output == ""
        return
    message = _message(host, output)
    named = _named(message, root)
    assert (HOSTS / "antigravity.md" in named) == (host == "antigravity")
    assert (MODE / "SKILL.md" in named) == in_bot_chat
    assert (PANE in named) == in_pane
    assert (BOT in named) == in_bot_chat
    # The page is found by its name and checked by its title.
    for page, title, wanted in ((PANE, "Orca pane", in_pane), (BOT, "Orca bot chat", in_bot_chat)):
        assert page.read_text(encoding="utf-8").startswith(f"# {title}\n")
        assert (f"an {title}" in message) == wanted
        assert (f"{page.name} in full. Its table names" in message) == wanted
    if host == "claude":
        # The same two deadlines as the "You run in" table of adapters/host.md.
        assert ("Before your first dispatch, orca command or message" in message) == in_pane
        assert ("Before any other tool call" in message) == in_bot_chat


@pytest.mark.parametrize("token", TOKENS)
@pytest.mark.parametrize("pane", PANES)
@pytest.mark.parametrize("host", ["claude", "antigravity"])
def test_a_session_that_worker_py_started_is_not_sent_to_the_orca_page(
    host: str, pane: str, token: str, root: Path, tmp_path: Path
) -> None:
    env = {"PATH": os.environ["PATH"], ROOT_VARIABLE[host]: str(root), "HSTACK_WORKER": "1"}
    output = _run(SCRIPTS[host], {**env, **PANES[pane], **TOKENS[token]}, tmp_path)
    if host == "claude":
        assert output == ""
    else:
        assert _named(_message(host, output), root) == {HOSTS / "antigravity.md"}


@pytest.mark.parametrize("token", TOKENS)
@pytest.mark.parametrize("pane", PANES)
@pytest.mark.parametrize("host", ["claude", "antigravity"])
def test_without_a_plugin_root_a_session_is_told_nothing(
    host: str, pane: str, token: str, tmp_path: Path
) -> None:
    env = {"PATH": os.environ["PATH"], **PANES[pane], **TOKENS[token]}
    assert _run(SCRIPTS[host], env, tmp_path) == ""


def _subagent(env: Mapping[str, str], cwd: Path, stdin: str) -> str:
    env = {"PATH": os.environ["PATH"], **TOKENS["token"], **env}
    return _run(["sh", "-c", _command("claude", "SubagentStart")], env, cwd, stdin)


@pytest.mark.parametrize("agent", ["hstack:hugues-agent", "hugues-agent"])
def test_a_hugues_agent_is_told_to_read_worker_md_then_the_mode(
    agent: str, root: Path, tmp_path: Path
) -> None:
    event = json.dumps({"hook_event_name": "SubagentStart", "agent_type": agent})
    value = json.loads(_subagent({"CLAUDE_PLUGIN_ROOT": str(root)}, tmp_path, event))
    message = value["hookSpecificOutput"]["additionalContext"]
    shape = {"hookEventName": "SubagentStart", "additionalContext": message}
    assert value == {"hookSpecificOutput": shape}
    assert _named(message, root) == {MODE / "worker.md", MODE / "SKILL.md"}
    assert message.index("/worker.md") < message.index("/SKILL.md")


@pytest.mark.parametrize(
    "stdin",
    [
        '{"agent_type": "general-purpose"}',
        '{"agent_type": "hstack:hugues-comment-sicko"}',
        '{"agent_type": "hugues-agent-impostor"}',
        "{}",
        "[]",
        "",
        "hugues-agent",
    ],
)
def test_any_other_subagent_event_is_told_nothing(stdin: str, root: Path, tmp_path: Path) -> None:
    assert _subagent({"CLAUDE_PLUGIN_ROOT": str(root)}, tmp_path, stdin) == ""


def test_without_a_plugin_root_a_subagent_is_told_nothing(tmp_path: Path) -> None:
    script = str(PLUGIN / "hooks/subagent-start.sh")
    env = {"PATH": os.environ["PATH"], **TOKENS["token"]}
    assert _run([script], env, tmp_path, '{"agent_type": "hugues-agent"}') == ""
