import json
import re
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest

ROOT = Path(__file__).resolve().parent.parent
DETECT = ROOT / "plugin/skills/setup-hstack/scripts/detect.py"
FIXTURES = ROOT / "tests/fixtures"
AGY_MODELS = (FIXTURES / "agy/agy-1.5.25-models.txt").read_text(encoding="utf-8")
AGY_HYDROGEN_ONLY = (FIXTURES / "agy/agy-1.5.29-models.txt").read_text(encoding="utf-8")
AGY_USAGE = (FIXTURES / "agy/agy-1.5.28-usage.json").read_text(encoding="utf-8")
ORCA_INSTALLED = (FIXTURES / "orca/orca-1.4.306-agent-installed.json").read_text(encoding="utf-8")
ORCA_CLAUDE = (FIXTURES / "orca/orca-1.4.316-models-claude.json").read_text(encoding="utf-8")
ORCA_AGY = (FIXTURES / "orca/orca-1.4.306-models-antigravity.json").read_text(encoding="utf-8")

EFFORTS = ["low", "medium", "high", "xhigh", "max"]
GEMINI = {
    "gemini-4-neon": ["low", "medium", "high", "xhigh"],
    "gemini-4-carbon": ["low", "medium", "high"],
    "gemini-4-hydrogen": ["low", "medium", "high", "xhigh"],
}
BUILDERS = ["feature, refactoring", "bug-fix", "perf-issue", "hillclimb"]
REVIEWS = ["interrogate reviewers", "arena cross-judge pool"]
EVERY_PAIR = [(builder, line) for builder in BUILDERS for line in REVIEWS]
BUILDER_LINES = "".join(f"{role}: claude-opus-5-6 xhigh\n" for role in BUILDERS)
TOKEN = "SENTINEL-bot-token-5e1d"
WHERE = {
    "plain": {},
    "pane": {"ORCA_PANE_KEY": "p"},
    "bot": {"ORCA_BOT_TOOLS_TOKEN": TOKEN},
    "chat": {"ORCA_STRUCTURED_SESSION": "s"},
}
QUOTA = (
    "Gemini Models quota: gemini-weekly 24% left, resets 2026-12-17T03:53:50Z, "
    "gemini-5h 32% left, resets 2026-12-11T04:53:50Z"
)
UNLISTED = "Orca lists it, `agy models` does not"
UNVERIFIED_CLI = "unverified: the claude CLI lists no models"
READ_USAGE = ["agy", "usage", "--output-format", "json"]


class DetectRig:
    def __init__(self, root: Path) -> None:
        self.root = root.resolve()
        self.bin = self.root / "bin"
        self.cwd = self.root / "project"
        self.replies = self.root / "replies"
        for folder in (self.bin, self.cwd, self.replies):
            folder.mkdir()

    def stub(self, name: str, **replies: str) -> None:
        path = self.bin / name
        if not path.exists():
            path.symlink_to(ROOT / "tests/replay_cli.sh")
        for args, text in replies.items():
            (self.replies / f"{name} {args}").write_text(text, encoding="utf-8")

    def agy(self, models: str = AGY_MODELS, usage: str | None = None) -> None:
        self.stub("agy", models=models)
        if usage is not None:
            self.stub("agy", **{"usage --output-format json": usage})

    def orca(
        self,
        agents: tuple[str, ...] = ("claude", "codex", "gemini", "antigravity"),
        antigravity: str = ORCA_AGY,
    ) -> None:
        installed = json.loads(ORCA_INSTALLED)
        listed = installed["result"]["agents"]
        installed["result"]["agents"] = [agent for agent in listed if agent["id"] in agents]
        self.stub(
            "orca",
            **{
                "agent installed --json": json.dumps(installed),
                "agent models --agent claude --json": ORCA_CLAUDE,
                "agent models --agent antigravity --json": antigravity,
            },
        )

    def calls(self) -> list[list[str]]:
        log = self.root / "calls.txt"
        return [line.split() for line in log.read_text().splitlines()] if log.exists() else []

    def text(
        self,
        roles: str | None = None,
        where: str = "plain",
        parent: str | None = "claude-opus-5-6",
        agent_tool: str = "opus,sonnet,haiku,fable",
        host: str | None = None,
        extra: tuple[str, ...] = (),
        **env: str,
    ) -> str:
        """The report. Without roles, the script shows the project's file or the defaults."""
        args = ["--agent-tool", agent_tool, "--efforts", ",".join(EFFORTS), *extra]
        args += ["--parent", parent] if parent else []
        args += ["--host", host] if host else []
        if roles is not None:
            args += ["--roles", "-"]
        done = subprocess.run(
            [sys.executable, str(DETECT), *args],
            input=roles or "",
            capture_output=True,
            encoding="utf-8",
            cwd=self.cwd,
            env={"PATH": str(self.bin), "RIG_ROOT": str(self.root), **WHERE[where], **env},
            timeout=30,
        )
        assert (done.returncode, done.stderr) == (0, "")
        assert TOKEN not in done.stdout
        return done.stdout

    def full(self, roles: str | None = None, where: str = "plain", **kwargs: Any) -> dict[str, Any]:
        report: dict[str, Any] = json.loads(self.text(roles, where, extra=("--json",), **kwargs))
        return report


@pytest.fixture
def rig(tmp_path: Path) -> DetectRig:
    return DetectRig(tmp_path)


def source(full: dict[str, Any], route: str) -> dict[str, Any]:
    [found] = [source for source in full["sources"] if source["route"] == route]
    return dict(found)


def seat(full: dict[str, Any], role: str, number: int = 1) -> dict[str, Any]:
    return dict(full["roles"][role][number - 1])


def runs(full: dict[str, Any], role: str, number: int = 1) -> tuple[str, str, str]:
    line = seat(full, role, number)["runs"]
    return f"{line['model']} {line['effort']}", line["route"], line["reason"]


def flags(full: dict[str, Any]) -> list[tuple[str, str]]:
    return [(flag["builder"], flag["line"]) for flag in full["flags"]]


def test_each_source_lists_its_models_and_no_command_sends_a_prompt(rig: DetectRig) -> None:
    rig.agy()
    rig.orca()
    rig.stub("codex", models="codex-model")
    full = rig.full("", "pane")
    assert source(full, "the agent tool")["models"] == {
        f"claude-{name}": EFFORTS for name in ("opus-5-6", "sonnet-5-6", "haiku-5-5", "fable-5-2")
    }
    assert source(full, "agy")["models"] == GEMINI
    assert source(full, "orca --agent antigravity")["models"] == GEMINI
    assert sorted(source(full, "orca --agent claude")["models"]) == [
        "claude-fable-5-2",
        "claude-haiku-5-5",
        "claude-opus-5-6",
        "claude-sonnet-5-6",
    ]
    installed = [agent["id"] for agent in full["orca"]["agents"]]
    assert installed == ["claude", "codex", "gemini", "antigravity"]
    assert full["other_clis"] == [{"name": "codex", "path": str(rig.bin / "codex")}]
    assert rig.calls() == [
        ["agy", "models"],
        ["orca", "agent", "installed", "--json"],
        ["orca", "agent", "models", "--agent", "claude", "--json"],
        ["orca", "agent", "models", "--agent", "antigravity", "--json"],
    ]


@pytest.mark.parametrize(
    ("where", "env", "context"),
    [
        ("plain", {}, "plain"),
        ("pane", {}, "pane"),
        ("bot", {}, "bot"),
        ("bot", {"ORCA_TERMINAL_HANDLE": "t"}, "pane"),
        ("bot", {"ORCA_TAB_ID": "t"}, "pane"),
        ("bot", {"ORCA_STRUCTURED_SESSION": "s"}, "bot"),
        ("chat", {}, "chat"),
        ("chat", {"ORCA_TERMINAL_HANDLE": "structworker_1"}, "pane"),
    ],
)
def test_orca_is_asked_only_where_it_runs_the_session(
    rig: DetectRig, where: str, env: dict[str, str], context: str
) -> None:
    rig.orca()
    full = rig.full("", where, **env)
    assert full["context"] == context
    assert bool(full["orca"]) is bool(rig.calls()) is (context != "plain")


def test_the_report_never_prints_the_bot_token_even_when_the_clis_do(rig: DetectRig) -> None:
    rig.agy(models=f"gemini-4-hydrogen-high\t{TOKEN}\n", usage=TOKEN)
    leaky = json.loads(ORCA_AGY)
    leaky["result"]["models"][0]["label"] = TOKEN
    rig.orca(antigravity=json.dumps(leaky))
    roles = "interrogate reviewers: gemini-4-hydrogen high\n"
    assert "- context: an Orca bot\n" in rig.text(roles, "bot")
    assert rig.full(roles, "bot")["context"] == "bot"
    failed = {"ok": False, "error": {"code": "model_list_failed", "message": TOKEN}}
    rig.orca(antigravity=json.dumps(failed))
    assert "model_list_failed" in rig.text(roles, "bot")


def test_a_missing_or_failing_cli_finds_nothing_and_says_why(rig: DetectRig) -> None:
    rig.stub("orca")
    full = rig.full("", "pane")
    assert source(full, "agy")["error"] == "agy is not on PATH"
    assert full["orca"]["error"] == "orca agent installed --json exited 1"
    assert [found["route"] for found in full["sources"]] == ["the agent tool", "agy"]
    rig.orca(antigravity='{"ok": false, "error": {"code": "capability_unsupported"}}')
    listed = source(rig.full("", "bot"), "orca --agent antigravity")
    assert listed["models"] == {}
    assert "capability_unsupported" in listed["error"]


@pytest.mark.parametrize(
    ("env", "opus", "sonnet"),
    [
        ({}, True, True),
        ({"ANTHROPIC_DEFAULT_OPUS_MODEL": "claude-opus-5-6"}, True, True),
        ({"ANTHROPIC_DEFAULT_OPUS_MODEL": "claude-opus-4-1"}, False, True),
        ({"CLAUDE_CODE_USE_BEDROCK": "1"}, False, False),
        ({"CLAUDE_CODE_USE_VERTEX": "1"}, False, False),
        ({"CLAUDE_CODE_USE_FOUNDRY": "1"}, False, False),
    ],
)
def test_an_alias_counts_for_its_model_unless_the_environment_names_another(
    rig: DetectRig, env: dict[str, str], opus: bool, sonnet: bool
) -> None:
    tool = source(rig.full("", **env), "the agent tool")
    assert ("claude-opus-5-6" in tool["models"], "claude-sonnet-5-6" in tool["models"]) == (
        opus,
        sonnet,
    )
    assert bool(tool["notes"]) is not (opus and sonnet)
    assert all(any(name in note for name in env) for note in tool["notes"])


def test_the_plugin_names_no_claude_model_that_setup_does_not_detect(rig: DetectRig) -> None:
    current = set(source(rig.full(""), "the agent tool")["models"])
    named = re.compile(r"\b(?:claude-)?(opus|sonnet|haiku|fable)[- ](\d+(?:[-.]\d+)*)", re.I)
    stale = [
        f"{page.relative_to(ROOT)}: {match[0]}"
        for page in sorted((ROOT / "plugin").rglob("*"))
        if page.is_file() and not {"__pycache__", "node_modules", ".DS_Store"} & set(page.parts)
        for line in page.read_text(encoding="utf-8").split("## What was observed")[0].splitlines()
        if "# defaults: " not in line
        for match in named.finditer(line)
        if f"claude-{match[1]}-{match[2]}".lower().replace(".", "-") not in current
    ]
    assert stale == [], "move these to the models in ALIASES in detect.py"


def test_without_a_models_file_it_shows_the_defaults_setup_writes(rig: DetectRig) -> None:
    rig.agy()
    full = rig.full()
    assert {role: len(seats) for role, seats in full["roles"].items()} == {
        **dict.fromkeys([*BUILDERS, "judgment and prose", "swarm workers"], 1),
        "arena runners": 3,
        "arena cross-judge pool": 2,
        "interrogate reviewers": 3,
    }
    assert runs(full, "bug-fix") == ("claude-opus-5-6 xhigh", "the agent tool", "")
    assert runs(full, "interrogate reviewers", 3) == ("gemini-4-neon high", "agy", "")


def test_it_shows_the_projects_models_file_or_the_one_it_is_given(rig: DetectRig) -> None:
    (rig.cwd / ".hstack").mkdir()
    (rig.cwd / ".hstack/models.md").write_text("# a comment\nhillclimb: claude-opus-5-6 low\n")
    (rig.cwd / "other.md").write_text("bug-fix: claude-opus-5-6 low\n")
    assert list(rig.full()["roles"]) == ["hillclimb"]
    given = rig.text(extra=("--json", "--roles", "other.md"))
    assert list(json.loads(given)["roles"]) == ["bug-fix"]


def test_a_role_runs_its_first_alternative_that_starts_here(rig: DetectRig) -> None:
    rig.agy(models=AGY_HYDROGEN_ONLY)
    roles = (
        "bug-fix: claude-opus-5-6 xhigh or gemini-4-neon xhigh\n"
        "swarm workers: gemini-4-hydrogen high or claude-opus-5-6 high\n"
        "perf-issue: gemini-4-carbon xhigh or gemini-4-neon xhigh\n"
    )
    full = rig.full(roles)
    assert runs(full, "bug-fix") == ("claude-opus-5-6 xhigh", "the agent tool", "")
    assert seat(full, "bug-fix")["fallbacks"][0]["reason"] == "not detected"
    assert runs(full, "swarm workers") == ("gemini-4-hydrogen high", "agy", "")
    assert runs(full, "perf-issue") == ("inherit-parent xhigh", "the parent model", "")
    assert (
        "swarm workers: gemini-4-hydrogen high through agy. "
        "Fallback: claude-opus-5-6 high on the agent tool.\n"
    ) in rig.text(roles)


def test_an_alternative_that_cannot_start_says_which_source_falls_short(rig: DetectRig) -> None:
    rig.agy()
    rig.orca()
    full = rig.full("arena runners: gemini-4-carbon xhigh or claude-opus-5-6 high\n", "pane")
    reason = seat(full, "arena runners")["fallbacks"][0]["reason"]
    assert "not offered at xhigh: agy offers low, medium, high" in reason
    rig.agy(models="")
    roles = "interrogate reviewers: gemini-4-neon high or claude-opus-5-6 high\n"
    full = rig.full(roles, "pane")
    assert runs(full, "interrogate reviewers")[1] == "the agent tool"
    reason = seat(full, "interrogate reviewers")["fallbacks"][0]["reason"]
    assert "only orca --agent antigravity lists it" in reason


def test_a_bot_starts_workers_only_through_orca(rig: DetectRig) -> None:
    roles = "interrogate reviewers: gemini-4-neon high or claude-opus-5-6 high\n"
    rig.agy()
    rig.orca(agents=("claude",))
    full = rig.full(roles, "bot")
    assert runs(full, "interrogate reviewers")[1] == "orca --agent claude"
    assert "only agy lists it" in seat(full, "interrogate reviewers")["fallbacks"][0]["reason"]
    rig.orca()
    full = rig.full(roles, "bot")
    assert runs(full, "interrogate reviewers")[1] == "orca --agent antigravity"


def test_in_a_bot_a_model_agy_does_not_list_has_no_route(rig: DetectRig) -> None:
    rig.agy(models=AGY_HYDROGEN_ONLY)
    rig.orca()
    full = rig.full(where="bot")
    lines = [line for seats in full["roles"].values() for each in seats for line in each["lines"]]
    unlisted = [line for line in lines if line["model"] in ("gemini-4-neon", "gemini-4-carbon")]
    assert unlisted
    assert {(line["route"], line["reason"]) for line in unlisted} == {(None, UNLISTED)}
    assert flags(full) == EVERY_PAIR
    offers = {flag["offer"]["value"] for flag in full["flags"]}
    assert offers == {"gemini-4-hydrogen high or claude-opus-5-6 high"}
    text = rig.text(where="bot")
    assert f"  - gemini-4-neon at low, medium, high, xhigh: {UNLISTED}\n" in text
    assert (
        "interrogate reviewers, seat 3: claude-opus-5-6 high through orca --agent claude. "
        f"Fallback: gemini-4-neon high, no route here ({UNLISTED}).\n"
    ) in text


def test_in_a_bot_orcas_list_stands_unverified_when_agy_cannot_be_read(rig: DetectRig) -> None:
    rig.orca()
    text = rig.text("interrogate reviewers: gemini-4-neon high or claude-opus-5-6 high\n", "bot")
    assert (
        "interrogate reviewers, seat 1: gemini-4-neon high through orca --agent antigravity "
        "(unverified: agy models unreadable)."
    ) in text
    assert "  - unverified: agy models unreadable, so Orca's list stands\n" in text


def test_the_defaults_pass_when_both_vendors_run_here(rig: DetectRig) -> None:
    rig.agy()
    full = rig.full()
    assert (full["vendors_here"], full["flags"]) == (["Anthropic", "Google"], [])


@pytest.mark.parametrize(
    ("models", "agent_tool", "parent", "vendor"),
    [
        ("", "opus,fable", "claude-opus-5-6", "Anthropic"),
        (AGY_MODELS, "", "gemini-4-neon", "Google"),
    ],
)
def test_the_defaults_flag_every_pair_when_one_vendor_runs_here(
    rig: DetectRig, models: str, agent_tool: str, parent: str, vendor: str
) -> None:
    rig.agy(models=models)
    full = rig.full(agent_tool=agent_tool, parent=parent)
    assert full["vendors_here"] == [vendor]
    assert flags(full) == EVERY_PAIR
    for flag in full["flags"]:
        assert (flag["vendor"], flag["offer"]) == (vendor, None)
        assert flag["note"] == "The check cannot run on another vendor here."


def test_each_review_line_needs_its_own_seat_on_another_vendor(rig: DetectRig) -> None:
    rig.agy(usage=AGY_USAGE)
    mixed = "claude-opus-5-6 high, gemini-4-neon high"
    alike = "claude-opus-5-6 high, claude-fable-5-2 high"
    roles = BUILDER_LINES + f"interrogate reviewers: {mixed}\narena cross-judge pool: {alike}\n"
    full = rig.full(roles)
    assert flags(full) == [(builder, "arena cross-judge pool") for builder in BUILDERS]
    assert all(flag["offer"] is None for flag in full["flags"])

    offered = "claude-opus-5-6 high or gemini-4-hydrogen high, claude-fable-5-2 high"
    roles = BUILDER_LINES + f"interrogate reviewers: {offered}\narena cross-judge pool: {mixed}\n"
    full = rig.full(roles)
    assert flags(full) == [(builder, "interrogate reviewers") for builder in BUILDERS]
    assert full["flags"][0]["same"] == [1, 2]
    assert (
        "Offer: seat 1 becomes `gemini-4-hydrogen high or claude-opus-5-6 high`. " + QUOTA
    ) in rig.text(roles)


def test_a_seat_that_inherits_the_parent_counts_for_no_vendor(rig: DetectRig) -> None:
    rig.agy()
    flagged = [("feature, refactoring", "interrogate reviewers")]
    roles = (
        "feature, refactoring: gemini-4-neon xhigh\n"
        "interrogate reviewers: inherit-parent high, gemini-4-neon high\n"
    )
    assert flags(rig.full(roles)) == flagged


def test_a_builder_that_inherits_the_parent_takes_the_parents_vendor(rig: DetectRig) -> None:
    rig.agy()
    roles = (
        "feature, refactoring: inherit-parent xhigh\ninterrogate reviewers: claude-opus-5-6 high\n"
    )
    assert flags(rig.full(roles)) == [("feature, refactoring", "interrogate reviewers")]
    assert flags(rig.full(roles, parent="gemini-4-neon")) == []
    assert flags(rig.full(roles, parent=None)) == []
    assert "no --parent given, so an inherit-parent builder has no vendor" in rig.text(
        roles, parent=None
    )


def test_a_flag_shows_its_line_and_offer_and_a_missing_line_is_not_checked(rig: DetectRig) -> None:
    rig.agy()
    text = rig.text(
        "bug-fix: claude-opus-5-6 xhigh\n"
        "interrogate reviewers: claude-opus-5-6 high or gemini-4-neon high\n"
    )
    assert (
        "- `interrogate reviewers`: no seat runs on another vendor than bug-fix (Anthropic). "
        "Seats on that vendor: 1. Offer: seat 1 becomes `gemini-4-neon high or "
        "claude-opus-5-6 high`."
    ) in text
    assert "arena cross-judge pool" not in text


def test_second_vendor_seats_show_the_quota_that_agy_reports_once(rig: DetectRig) -> None:
    rig.agy(usage=AGY_USAGE)
    roles = (
        "swarm workers: gemini-4-hydrogen high or claude-opus-5-6 high\n"
        "interrogate reviewers: claude-opus-5-6 high, gemini-4-neon high, inherit-parent high\n"
    )
    full = rig.full(roles)
    assert rig.calls().count(READ_USAGE) == 1
    shown = {(each["role"], each["seat"]): each for each in full["seats"]}
    assert {key: each["second_vendor"] for key, each in shown.items()} == {
        ("swarm workers", None): True,
        ("interrogate reviewers", 1): False,
        ("interrogate reviewers", 2): True,
        ("interrogate reviewers", 3): False,
    }
    assert shown["interrogate reviewers", 1]["quota"] is None
    text = rig.text(roles)
    assert (
        "- interrogate reviewers, seat 2: gemini-4-neon high, Google, through agy, "
        f"second vendor. {QUOTA}.\n"
    ) in text
    assert "- interrogate reviewers, seat 3: inherit-parent, no vendor.\n" in text


def test_a_quota_that_cannot_be_read_is_named_and_never_fails_the_report(rig: DetectRig) -> None:
    roles = "interrogate reviewers: gemini-4-neon high\n"
    rig.agy()
    rig.orca()
    text = rig.text(roles, "bot")
    assert "second vendor. Quota: agy usage unreadable" in text
    assert "Orca's antigravity agent spends this quota is unobserved" in text
    usage = json.loads(AGY_USAGE)
    data = usage["command"]["data"]
    data["groups"] = [group for group in data["groups"] if group["name"] != "Gemini Models"]
    rig.agy(usage=json.dumps(usage))
    assert "Quota: agy usage lists no Gemini Models group.\n" in rig.text(roles)


def test_the_text_report_has_four_sections_and_leaves_no_bytecode_in_the_plugin(
    rig: DetectRig,
) -> None:
    before = set((ROOT / "plugin").rglob("__pycache__"))
    rig.agy(usage=AGY_USAGE)
    text = rig.text("interrogate reviewers: gemini-4-neon high, claude-opus-5-6 high\n")
    assert QUOTA in text
    assert [line for line in text.splitlines() if line.startswith("## ")] == [
        "## CLIs found",
        "## Roles",
        "## Same-vendor check",
        "## Review and second-vendor seats",
    ]
    assert set((ROOT / "plugin").rglob("__pycache__")) == before


def antigravity(rig: DetectRig, roles: str | None = None, **kwargs: Any) -> dict[str, Any]:
    kwargs = {"host": "antigravity", "parent": "gemini-4-neon", "agent_tool": "", **kwargs}
    return rig.full(roles, **kwargs)


def test_in_antigravity_builders_run_gemini_first_and_claude_goes_to_the_claude_cli(
    rig: DetectRig,
) -> None:
    rig.agy()
    rig.stub("claude")
    full = antigravity(rig)
    for role in (*BUILDERS, "judgment and prose"):
        assert runs(full, role) == ("gemini-4-neon xhigh", "agy", "")
        assert [line["route"] for line in seat(full, role)["fallbacks"]] == ["claude CLI"]
    assert runs(full, "swarm workers") == ("gemini-4-hydrogen high", "agy", "")
    claude_seat = ("claude-fable-5-2 high", "claude CLI", UNVERIFIED_CLI)
    assert runs(full, "interrogate reviewers") == claude_seat
    assert runs(full, "arena runners", 3) == ("gemini-4-neon high", "agy", "")
    assert (full["vendors_here"], full["flags"]) == (["Anthropic", "Google"], [])
    assert "claude" not in [call[0] for call in rig.calls()]
    text = rig.text(host="antigravity", parent="gemini-4-neon", agent_tool="")
    assert "- host: Antigravity\n" in text
    assert f"- claude CLI (runs here): claude at {rig.bin / 'claude'}." in text
    assert (
        "bug-fix: gemini-4-neon xhigh through agy. Fallback: claude-opus-5-6 xhigh through "
        f"claude CLI ({UNVERIFIED_CLI}).\n"
    ) in text


def test_in_antigravity_without_the_claude_cli_no_claude_model_runs(rig: DetectRig) -> None:
    rig.agy()
    full = antigravity(rig)
    assert runs(full, "interrogate reviewers") == ("gemini-4-carbon high", "agy", "")
    fallback = seat(full, "interrogate reviewers")["fallbacks"][0]
    assert (fallback["model"], fallback["route"]) == ("claude-fable-5-2", None)
    assert "claude is not on PATH" in fallback["reason"]
    assert (full["vendors_here"], flags(full)) == (["Google"], EVERY_PAIR)


def test_in_antigravity_the_agent_tool_starts_only_gemini_models(rig: DetectRig) -> None:
    rig.agy()
    roles = (
        "bug-fix: claude-opus-5-6 xhigh or gemini-4-neon xhigh\nhillclimb: claude-opus-5-6 high\n"
    )
    full = antigravity(rig, roles, agent_tool="opus,gemini-4-neon")
    assert runs(full, "bug-fix") == ("gemini-4-neon xhigh", "the agent tool", "")
    assert runs(full, "hillclimb") == ("inherit-parent high", "the parent model", "")
    tool = source(full, "the agent tool")
    assert list(tool["models"]) == ["gemini-4-neon"]
    assert any("claude-opus-5-6 is not counted" in note for note in tool["notes"])
    rig.stub("claude")
    assert runs(antigravity(rig, roles, agent_tool="opus"), "hillclimb")[1] == "claude CLI"


def test_in_antigravity_the_agent_tool_lists_a_gemini_model_by_its_display_name(
    rig: DetectRig,
) -> None:
    rig.agy()
    roles = "bug-fix: gemini-4-neon high\nhillclimb: gemini-4-neon medium\n"
    listed = "inherit,flash,Gemini 4 Neon (High),Gemini 4 Neon (Low),Gemini 4 Carbon (High)"
    full = antigravity(rig, roles, agent_tool=listed)
    assert source(full, "the agent tool")["models"] == {
        "gemini-4-neon": ["low", "high"],
        "gemini-4-carbon": ["high"],
    }
    assert runs(full, "bug-fix")[1] == "the agent tool"
    assert runs(full, "hillclimb")[1] == "agy"
    assert runs(rig.full(roles, agent_tool=listed), "bug-fix")[1] == "agy"


def test_in_antigravity_orcas_claude_list_verifies_a_claude_cli_model(rig: DetectRig) -> None:
    rig.agy()
    rig.orca()
    rig.stub("claude")
    roles = "swarm workers: claude-opus-5-6 high\nhillclimb: claude-opus-4-1 high\n"
    full = antigravity(rig, roles, where="pane")
    assert runs(full, "swarm workers") == ("claude-opus-5-6 high", "claude CLI", "")
    assert runs(full, "hillclimb") == ("claude-opus-4-1 high", "claude CLI", UNVERIFIED_CLI)
    full = antigravity(rig, roles, where="bot")
    assert runs(full, "swarm workers")[1] == "orca --agent claude"
    assert source(full, "claude CLI")["runs_here"] is False


@pytest.mark.parametrize("host", ["antigravity", "omp", None])
def test_a_chat_has_the_routes_of_a_pane(rig: DetectRig, host: str | None) -> None:
    rig.agy()
    rig.orca()
    rig.stub("claude")
    omp_lists(rig)
    roles = (
        f"bug-fix: {OMP_ID} high\nhillclimb: claude-opus-5-6 high\n"
        "perf-issue: gemini-4-neon high\n"
    )
    pane, chat = [rig.full(roles, where, host=host) for where in ("pane", "chat")]
    assert runs(chat, "bug-fix")[1] == "omp"
    assert {**chat, "context": "pane"} == pane
    assert "- context: an Orca chat\n" in rig.text(roles, "chat", host=host)


@pytest.mark.parametrize(
    ("where", "start"),
    [
        ("plain", "through worker.py with harness claude,"),
        ("pane", "in its own Orca terminal, or for a code review through worker.py,"),
        ("chat", "in its own Orca terminal, or for a code review through worker.py,"),
    ],
)
def test_the_claude_cli_route_says_how_a_worker_starts_there(
    rig: DetectRig, where: str, start: str
) -> None:
    rig.stub("claude")
    text = rig.text("", where, host="antigravity", agent_tool="")
    assert f"Any claude-* id starts {start}" in text


def test_outside_antigravity_the_claude_cli_is_no_route(rig: DetectRig) -> None:
    rig.agy()
    rig.stub("claude")
    full = rig.full()
    assert "host" not in full
    assert [found["route"] for found in full["sources"]] == ["the agent tool", "agy"]


DEEPSEEK = "some-gateway/deepseek/deepseek-v9:high"


def omp(rig: DetectRig, roles: str | None = None, **kwargs: Any) -> dict[str, Any]:
    kwargs = {"host": "omp", "parent": DEEPSEEK, "agent_tool": "", **kwargs}
    return rig.full(roles, **kwargs)


def test_in_omp_each_role_keeps_its_order_and_runs_through_the_claude_cli_or_agy(
    rig: DetectRig,
) -> None:
    rig.agy()
    rig.stub("claude")
    rig.stub("omp")
    full = omp(rig)
    for role in (*BUILDERS, "judgment and prose"):
        assert runs(full, role) == ("claude-opus-5-6 xhigh", "claude CLI", UNVERIFIED_CLI)
        assert [line["route"] for line in seat(full, role)["fallbacks"]] == ["agy"]
    assert runs(full, "arena runners", 3) == ("gemini-4-neon high", "agy", "")
    assert (full["vendors_here"], full["flags"]) == (["Anthropic", "Google"], [])
    text = rig.text(host="omp", parent=DEEPSEEK, agent_tool="")
    assert "- host: omp\n" in text
    assert "- omp at " not in text


def test_in_omp_a_model_that_its_own_tool_lists_never_runs_there(rig: DetectRig) -> None:
    """omp's task tool starts a model on the user's provider, which bills per token."""
    rig.agy()
    roles = "bug-fix: claude-opus-5-6 high or gemini-4-neon high\nhillclimb: claude-opus-5-6 high\n"
    full = omp(rig, roles, agent_tool="claude-opus-5-6,gemini-4-neon")
    assert source(full, "the agent tool")["runs_here"] is False
    assert runs(full, "bug-fix") == ("gemini-4-neon high", "agy", "")
    assert runs(full, "hillclimb") == ("inherit-parent high", "the parent model", "")


def test_in_omp_without_a_cli_every_role_runs_on_the_session_and_no_review_does_better(
    rig: DetectRig,
) -> None:
    full = omp(rig)
    assert {seat(full, role)["runs"]["route"] for role in full["roles"]} == {"the parent model"}
    assert (full["vendors_here"], flags(full)) == ([], EVERY_PAIR)


def test_a_parent_of_an_unknown_vendor_is_another_vendor_than_every_seat(rig: DetectRig) -> None:
    rig.agy(usage=AGY_USAGE)
    rig.stub("claude")
    full = omp(rig, "bug-fix: inherit-parent high\ninterrogate reviewers: claude-opus-5-6 high\n")
    [listed] = full["seats"]
    assert (listed["vendor"], listed["second_vendor"]) == ("Anthropic", True)
    assert full["flags"] == []
    text = rig.text("swarm workers: inherit-parent high\n", host="omp", parent=DEEPSEEK)
    assert "every seat that runs here is on deepseek or inherit-parent" in text


def test_a_gateways_name_is_not_the_parents_vendor(rig: DetectRig) -> None:
    rig.stub("claude")
    parent = "claude-gateway/deepseek/deepseek-v9:high"
    full = omp(rig, "interrogate reviewers: claude-opus-5-6 high\n", parent=parent)
    assert [listed["second_vendor"] for listed in full["seats"]] == [True]


@pytest.mark.parametrize(
    ("parent", "seat_model"),
    [
        ("some-gateway/anthropic/claude-opus-5-6:high", "claude-opus-5-6"),
        ("amazon-bedrock/us.anthropic.claude-opus-5-6-v1:0", "claude-opus-5-6"),
        ("opus", "claude-opus-5-6"),
        ("Gemini Neon (High)", "gemini-4-neon"),
    ],
)
def test_a_parent_keeps_its_vendor_however_its_host_writes_it(
    rig: DetectRig, parent: str, seat_model: str
) -> None:
    rig.stub("claude")
    rig.agy(usage=AGY_USAGE)
    full = omp(rig, f"interrogate reviewers: {seat_model} high\n", parent=parent)
    assert [listed["second_vendor"] for listed in full["seats"]] == [False]


OMP_ID = "some-gateway/deepseek/deepseek-v9"
OMP_LISTED = {
    OMP_ID: ["minimal", "low", "medium", "high"],
    "some-gateway/deepseek/deepseek-v9-plain": None,
    "some-gateway/anthropic/claude-opus-5.6": ["low", "medium", "high", "xhigh"],
    "some-gateway/google/gemini-4-neon": ["low", "medium", "high", "xhigh"],
}
OMP_MODELS = json.dumps(
    {"models": [{"selector": name, "thinking": levels} for name, levels in OMP_LISTED.items()]}
)
LIST_OMP = ["omp", "models", "--json"]


def omp_lists(rig: DetectRig, reply: str = OMP_MODELS) -> None:
    rig.stub("omp", **{"models --json": reply})


@pytest.mark.parametrize("host", [None, "antigravity", "omp"])
@pytest.mark.parametrize("where", ["plain", "pane"])
def test_a_model_with_a_slash_runs_through_omp_on_every_host(
    rig: DetectRig, host: str | None, where: str
) -> None:
    omp_lists(rig)
    roles = f"bug-fix: {OMP_ID} high or claude-opus-5-6 high\n"
    full = rig.full(roles, where, host=host)
    assert runs(full, "bug-fix") == (f"{OMP_ID} high", "omp", "billed per token by its provider")
    assert source(full, "omp")["models"] == {OMP_ID: ["low", "medium", "high"]}
    assert rig.calls().count(LIST_OMP) == 1


def test_antigravity_keeps_a_model_for_omp_in_the_place_the_user_gave_it(rig: DetectRig) -> None:
    """Antigravity runs Gemini before Claude, but the user put the omp model where it stands."""
    omp_lists(rig)
    rig.agy()
    rig.stub("claude")
    roles = (
        f"bug-fix: {OMP_ID} high or claude-opus-5-6 high or gemini-4-neon high\n"
        f"hillclimb: claude-opus-5-6 high or gemini-4-neon high or {OMP_ID} high\n"
    )
    full = rig.full(roles, host="antigravity", agent_tool="")
    assert runs(full, "bug-fix")[0] == f"{OMP_ID} high"
    assert seat(full, "bug-fix")["fallbacks"][0]["model"] == "gemini-4-neon"
    assert runs(full, "hillclimb")[0] == "gemini-4-neon high"


def test_an_orca_bot_takes_the_alternative_after_a_model_for_omp(rig: DetectRig) -> None:
    omp_lists(rig)
    rig.orca()
    full = rig.full(f"bug-fix: {OMP_ID} high or claude-opus-5-6 high\n", "bot")
    assert runs(full, "bug-fix")[:2] == ("claude-opus-5-6 high", "orca --agent claude")
    assert "Orca bot" in seat(full, "bug-fix")["fallbacks"][0]["reason"]
    assert LIST_OMP not in rig.calls()


def test_omps_models_are_read_only_when_a_role_names_one_or_the_user_asks(rig: DetectRig) -> None:
    omp_lists(rig)
    text = rig.text()
    assert rig.calls() == []
    assert "- omp (runs here): omp at " in text
    assert "only a <provider>/<model-id> that the user names" in text
    assert "deepseek" not in text
    asked = rig.text(extra=("--omp-search", "DeepSeek"))
    assert rig.calls() == [LIST_OMP]
    for name in ("deepseek-v9 at low, medium, high;", "deepseek-v9-plain at low"):
        assert name in asked


def test_a_search_never_offers_a_claude_or_gemini_model_of_omps_provider(rig: DetectRig) -> None:
    omp_lists(rig)
    full = json.loads(rig.text(extra=("--json", "--omp-search", "some-gateway")))
    assert list(source(full, "omp")["models"]) == [OMP_ID, f"{OMP_ID}-plain"]


def test_one_vendor_in_two_spellings_is_one_vendor(rig: DetectRig) -> None:
    other = "other-gateway/deepseek-ai/DeepSeek-V9"
    omp_lists(rig, json.dumps({"models": [{"selector": name} for name in (OMP_ID, other)]}))
    full = rig.full(f"bug-fix: {OMP_ID} high\ninterrogate reviewers: {other} high\n")
    assert runs(full, "bug-fix")[1] == "omp"
    assert ("bug-fix", "interrogate reviewers") in flags(full)


@pytest.mark.parametrize(
    ("value", "reason"),
    [
        ("some-gateway/anthropic/claude-opus-5.6 high", "omp runs no Claude or Gemini model"),
        ("some-gateway/google/gemini-4-neon high", "omp runs no Claude or Gemini model"),
        ("some-gateway/deepseek/gone high", "omp models does not list it"),
        (f"{OMP_ID} xhigh", "not offered at xhigh: omp offers low, medium, high"),
        (f"{OMP_ID}-plain max", "not offered at max: omp offers low, medium, high, xhigh"),
    ],
)
def test_a_value_that_omp_cannot_or_may_not_run_has_no_route(
    rig: DetectRig, value: str, reason: str
) -> None:
    omp_lists(rig)
    full = rig.full(f"bug-fix: {value} or claude-opus-5-6 high\n")
    assert runs(full, "bug-fix")[1] == "the agent tool"
    [fallback] = seat(full, "bug-fix")["fallbacks"]
    assert fallback["route"] is None
    assert reason in fallback["reason"]


def test_a_named_model_says_why_it_has_no_route_when_omp_cannot_list(rig: DetectRig) -> None:
    roles = f"bug-fix: {OMP_ID} high or claude-opus-5-6 high\n"
    assert "omp is not on PATH" in seat(rig.full(roles), "bug-fix")["fallbacks"][0]["reason"]
    omp_lists(rig, "not JSON")
    assert "another shape" in seat(rig.full(roles), "bug-fix")["fallbacks"][0]["reason"]


def test_a_builder_that_runs_through_omp_is_its_own_vendor(rig: DetectRig) -> None:
    """Its reviewer must run on another vendor, whatever the parent chat runs on."""
    omp_lists(rig)
    builder = f"bug-fix: {OMP_ID} high\n"
    other = rig.full(builder + "interrogate reviewers: claude-opus-5-6 high\n")
    assert flags(other) == []
    same = rig.full(builder + f"interrogate reviewers: {OMP_ID}-plain high\n")
    assert flags(same) == [("bug-fix", "interrogate reviewers")]
    assert same["flags"][0]["vendor"] == "deepseek"
