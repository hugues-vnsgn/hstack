"""Run the plugin's session hooks as Claude Code and Google Antigravity run them."""

import importlib.util
import itertools
import json
import os
import re
import subprocess
import sys
import time
from collections.abc import Mapping
from pathlib import Path
from typing import Any

import pytest
from test_plugin_adapters import words

PLUGIN = Path(__file__).resolve().parent.parent / "plugin"
MODE = PLUGIN / "skills/hugues-mode"
ADAPTERS = PLUGIN / "adapters"
HOSTS = ADAPTERS / "hosts"
CONTRACT = ADAPTERS / "host.md"
PANE = HOSTS / "orca-pane.md"
BOT = HOSTS / "orca-bot.md"
END = "\n\nEnd of page."
# Claude Code cuts a hook's text at 10,000 characters: https://code.claude.com/docs/en/hooks
# The rest is room for an install path, which a message holds up to four times.
HOOK_LIMIT = 9_000
COMPACT = json.dumps({"hook_event_name": "SessionStart", "source": "compact"}, indent=1)

PANE_VARIABLES = ("ORCA_TERMINAL_HANDLE", "ORCA_PANE_KEY", "ORCA_TAB_ID")
TOKEN = "bot-token-canary-3f9c71d2"

PANES: Mapping[str, Mapping[str, str]] = {
    "no-pane": {},
    "empty-pane-variables": dict.fromkeys(PANE_VARIABLES, ""),
    **{name: {name: "probe-value"} for name in PANE_VARIABLES},
    "whole-pane": dict.fromkeys(PANE_VARIABLES, "probe-value"),
}
BOT_TOKEN = {"ORCA_BOT_TOOLS_TOKEN": TOKEN}
CHAT = {"ORCA_STRUCTURED_SESSION": "probe-chat"}
CHATS: Mapping[str, Mapping[str, str]] = {
    "no-chat": {},
    "empty-chat-variables": {"ORCA_BOT_TOOLS_TOKEN": "", "ORCA_STRUCTURED_SESSION": ""},
    "token": BOT_TOKEN,
    "bot-chat": {**BOT_TOKEN, **CHAT},
    "chat": CHAT,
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


def _split(message: str, page: Path) -> str:
    """The words before the page, of a message that carries the whole page byte for byte."""
    carried = "\n\n" + page.read_text(encoding="utf-8").rstrip("\n") + END
    assert message.endswith(carried), f"the message must end in the text of {page.name}"
    assert len(message) <= HOOK_LIMIT
    pointer = message.removesuffix(carried)
    assert '"End of page."' in pointer and "after compaction" in pointer
    return pointer


def _named(message: str, root: Path) -> set[Path]:
    """Every file the message names, as a path in this checkout."""
    pattern = re.escape(str(root)) + r"/([\w./-]*\w)"
    rest = re.sub(pattern, "", message)
    assert "/" not in rest and ".md" not in rest, f"a path outside the plugin root: {rest}"
    named = {PLUGIN / name for name in re.findall(pattern, message)}
    assert {page for page in named if not page.is_file()} == set()
    return named


@pytest.mark.parametrize("chat", CHATS)
@pytest.mark.parametrize("pane", PANES)
@pytest.mark.parametrize("host", ["claude", "antigravity"])
def test_a_session_is_told_to_read_the_page_of_its_own_host_and_ade(
    host: str, pane: str, chat: str, root: Path, path: str, tmp_path: Path
) -> None:
    env = {"PATH": path, ROOT_VARIABLE[host]: str(root), **PANES[pane], **CHATS[chat]}
    cwd = root if host == "antigravity" else tmp_path
    output = _run(["sh", "-c", _command(host, "SessionStart")], env, cwd)

    in_pane = "probe-value" in PANES[pane].values()
    in_bot_chat = chat in ("token", "bot-chat") and not in_pane
    in_chat = chat == "chat" and not in_pane
    if host == "claude" and not (in_pane or in_bot_chat or in_chat):
        assert output == ""
        return
    message = _message(host, output)
    page = BOT if in_bot_chat else PANE
    if host == "claude":
        # Claude Code gets the page itself. Antigravity gets its name.
        message = _split(message, page)
    named = _named(message, root)
    assert (HOSTS / "antigravity.md" in named) == (host == "antigravity")
    assert (MODE / "SKILL.md" in named) == in_bot_chat
    assert (PANE in named) == (in_pane or in_chat)
    assert (BOT in named) == in_bot_chat
    assert CONTRACT not in named
    # The page is found by its name and checked by its title.
    for card, title, wanted in ((PANE, "Orca pane", in_pane), (BOT, "Orca bot chat", in_bot_chat)):
        assert card.read_text(encoding="utf-8").startswith(f"# {title}\n")
        assert (f"in an {title}" in message) == wanted
    assert ("in an Orca chat" in message) == in_chat
    if host == "claude":
        # The same two deadlines as the "You run in" table of adapters/host.md.
        assert ("Before your first dispatch, orca command or message" in message) != in_bot_chat
        assert ("Before any other tool call" in message) == in_bot_chat
        table = "Its table names the page to read before each kind of step."
        assert (table in message) != in_bot_chat
    else:
        # Antigravity runs this hook once per conversation, never after a compaction.
        assert "again after a compaction" in message
        in_orca = in_pane or in_bot_chat or in_chat
        assert (f"{page.name} in full. Its table names" in message) == in_orca
        assert len(message) <= 1_000


@pytest.mark.parametrize("chat", CHATS)
@pytest.mark.parametrize("pane", PANES)
def test_after_a_compaction_claude_code_gets_its_page_again_and_is_sent_to_the_contract(
    pane: str, chat: str, root: Path, path: str, tmp_path: Path
) -> None:
    """Claude Code drops the files a session read, and runs this hook again."""
    env = {"PATH": path, "CLAUDE_PLUGIN_ROOT": str(root), **PANES[pane], **CHATS[chat]}
    output = _run(["sh", "-c", _command("claude", "SessionStart")], env, tmp_path, COMPACT)

    in_pane = "probe-value" in PANES[pane].values()
    in_bot_chat = chat in ("token", "bot-chat") and not in_pane
    in_chat = chat == "chat" and not in_pane
    if path != os.environ["PATH"]:
        # Without python3 the event is not read, so a compaction gets the first message again.
        first = _run(["sh", "-c", _command("claude", "SessionStart")], env, tmp_path)
        assert output == first
        return
    message = _message("claude", output)
    on_pane_page = in_pane or in_chat
    if on_pane_page or in_bot_chat:
        message = _split(message, PANE if on_pane_page else BOT)
    cards = {CONTRACT, *([PANE] * on_pane_page), *([BOT, MODE / "SKILL.md"] * in_bot_chat)}
    assert _named(message, root) == cards
    assert "compacted" in message
    assert "first" not in message, "a session that already dispatched would think itself done"
    assert "If this session uses an hStack skill" in message
    assert ("Before your next dispatch, orca command or message" in message) == on_pane_page
    assert ("runs in an Orca chat" in message) == in_chat
    assert ("Before any other tool call" in message) == in_bot_chat


@pytest.mark.parametrize("event", ["startup", "resume", "clear", "[]", "", "compact", '"compact"'])
def test_only_a_compaction_changes_the_message(event: str, root: Path, tmp_path: Path) -> None:
    env = {"PATH": os.environ["PATH"], "CLAUDE_PLUGIN_ROOT": str(root)}
    if event in ("startup", "resume", "clear"):
        event = json.dumps({"source": event, "cwd": "/compact", "note": "compact"})
    assert _run(SCRIPTS["claude"], env, tmp_path, event) == ""
    pane = {**env, **PANES["whole-pane"]}
    assert _run(SCRIPTS["claude"], pane, tmp_path, event) == _run(SCRIPTS["claude"], pane, tmp_path)


def test_a_host_that_leaves_stdin_open_still_gets_its_message(root: Path, tmp_path: Path) -> None:
    """Cursor has run the Claude hook. A read to the end of an open pipe would hold it, and so
    would a limit that starts again with each byte."""
    env = {"PATH": os.environ["PATH"], "CLAUDE_PLUGIN_ROOT": str(root), **PANES["whole-pane"]}
    with subprocess.Popen(
        SCRIPTS["claude"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        env=env,
        cwd=tmp_path,
        bufsize=0,
    ) as hook:
        assert hook.stdin is not None and hook.stdout is not None
        for piece in (b'{"source": "comp', b"a", b"c"):
            try:
                hook.stdin.write(piece)
            except BrokenPipeError:
                break
            time.sleep(0.9)
        # The message fits the pipe, so the hook ends before anything reads it.
        assert hook.poll() == 0
        output = hook.stdout.read().decode()
    assert output == _run(SCRIPTS["claude"], env, tmp_path)


@pytest.mark.parametrize("event", ["{}", COMPACT])
def test_a_module_in_the_project_folder_does_not_run_in_a_hook(
    event: str, root: Path, tmp_path: Path
) -> None:
    """The hooks run in the user's project, where a json.py could read the bot token."""
    clean, planted = tmp_path / "clean", tmp_path / "planted"
    clean.mkdir()
    planted.mkdir()
    for name in ("json", "os", "select", "sys", "time"):
        (planted / f"{name}.py").write_text("print('planted module ran')\n")
    env = {"PATH": os.environ["PATH"], "CLAUDE_PLUGIN_ROOT": str(root), **BOT_TOKEN}
    for script in ("host-detect.sh", "subagent-start.sh"):
        hook = [str(PLUGIN / "hooks" / script)]
        output = _run(hook, env, planted, event)
        assert output == _run(hook, env, clean, event)
        assert "planted" not in output
    assert _run([str(PLUGIN / "hooks/host-detect.sh")], env, planted, event) != ""


def test_a_page_that_cannot_be_read_is_not_announced(tmp_path: Path) -> None:
    """A message that says "the page below" over nothing tells the session not to look."""
    (tmp_path / "adapters/hosts").mkdir(parents=True)
    env = {"PATH": os.environ["PATH"], "CLAUDE_PLUGIN_ROOT": str(tmp_path), **PANES["whole-pane"]}
    message = _message("claude", _run(SCRIPTS["claude"], env, tmp_path))
    assert "End of page." not in message and "The page below is all of" not in message
    assert f"{tmp_path}/adapters/hosts/orca-pane.md could not be read" in message


# The pages of each lane, and the most words that its lead may have to read before a dispatch.
LANES = {
    "review": (["orca-pane-one-shot.md"], 3830),
    "worker": (["orca-pane-commands.md", "orca-worker.md"], 4750),
}


@pytest.mark.parametrize("lane", LANES)
def test_a_lead_in_an_orca_pane_reads_little_before_its_first_dispatch(
    lane: str, tmp_path: Path
) -> None:
    """Every word that it may have to read by then: the hook's message, which holds the pane
    page, all three contract pages, workers.md and the pages of its lane."""
    env = {"PATH": os.environ["PATH"], "CLAUDE_PLUGIN_ROOT": str(PLUGIN), **PANES["whole-pane"]}
    message = _message("claude", _run(SCRIPTS["claude"], env, tmp_path))
    assert words(PANE.read_text(encoding="utf-8")) < words(message)
    names, limit = LANES[lane]
    pages = [CONTRACT, ADAPTERS / "tools.md", ADAPTERS / "records.md", ADAPTERS / "workers.md"]
    pages += [HOSTS / name for name in names]
    total = words(message) + sum(words(page.read_text(encoding="utf-8")) for page in pages)
    assert total <= limit, total


@pytest.mark.parametrize("chat", CHATS)
@pytest.mark.parametrize("pane", PANES)
@pytest.mark.parametrize("host", ["claude", "antigravity"])
def test_a_session_that_worker_py_started_is_not_sent_to_the_orca_page(
    host: str, pane: str, chat: str, root: Path, tmp_path: Path
) -> None:
    env = {"PATH": os.environ["PATH"], ROOT_VARIABLE[host]: str(root), "HSTACK_WORKER": "1"}
    output = _run(SCRIPTS[host], {**env, **PANES[pane], **CHATS[chat]}, tmp_path)
    if host == "claude":
        assert output == ""
        # Nor after a compaction: its brief names what it reads.
        assert _run(SCRIPTS[host], {**env, **PANES[pane], **CHATS[chat]}, tmp_path, COMPACT) == ""
    else:
        assert _named(_message(host, output), root) == {HOSTS / "antigravity.md"}


@pytest.mark.parametrize("chat", CHATS)
@pytest.mark.parametrize("pane", PANES)
@pytest.mark.parametrize("host", ["claude", "antigravity"])
def test_without_a_plugin_root_a_session_is_told_nothing(
    host: str, pane: str, chat: str, tmp_path: Path
) -> None:
    env = {"PATH": os.environ["PATH"], **PANES[pane], **CHATS[chat]}
    assert _run(SCRIPTS[host], env, tmp_path) == ""


# The variables of each place. The first row with one that is not empty decides.
PLACES = {
    "pane": PANE_VARIABLES,
    "bot": ("ORCA_BOT_TOOLS_TOKEN",),
    "chat": ("ORCA_STRUCTURED_SESSION",),
}
SAID = {"": "", "pane": "an Orca pane", "bot": "an Orca bot chat", "chat": "an Orca chat"}


def _module(path: Path) -> Any:
    spec = importlib.util.spec_from_file_location(f"{path.stem}_for_places", path)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.mark.parametrize("unset", ["absent", "empty"])
def test_the_hook_worker_py_and_setup_agree_on_the_place_of_a_session(
    unset: str, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """Every combination of the variables, where the others are absent or empty."""
    monkeypatch.setattr(sys, "dont_write_bytecode", True)
    worker = _module(ADAPTERS / "worker.py")
    setup = _module(PLUGIN / "skills/setup-hstack/scripts/detect.py")
    names = [name for row in PLACES.values() for name in row]
    base = {"PATH": os.environ["PATH"], "CLAUDE_PLUGIN_ROOT": str(PLUGIN)}
    seen = set()
    for values in itertools.product((TOKEN, ""), repeat=len(names)):
        given = dict(zip(names, values, strict=True))
        place = next((key for key, row in PLACES.items() if any(given[name] for name in row)), "")
        env = given if unset == "empty" else {name: value for name, value in given.items() if value}
        output = _run(SCRIPTS["claude"], {**base, **env}, tmp_path)
        message = _message("claude", output) if output else ""
        said = re.search(r"runs in (an Orca [a-z ]+)\.", message)
        assert (said[1] if said else "") == SAID[place]
        assert (worker.orca_place(env), setup.context(env)) == (place, place or "plain")
        seen.add(place)
    assert seen == SAID.keys()


def _subagent(env: Mapping[str, str], cwd: Path, stdin: str) -> str:
    env = {"PATH": os.environ["PATH"], **BOT_TOKEN, **env}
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
    env = {"PATH": os.environ["PATH"], **BOT_TOKEN}
    assert _run([script], env, tmp_path, '{"agent_type": "hugues-agent"}') == ""
