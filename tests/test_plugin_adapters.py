"""Keep plugin/adapters/ small, undated and answered for every host."""

import json
import re
from pathlib import Path

import pytest

ADAPTERS = Path(__file__).resolve().parent.parent / "plugin/adapters"
HOST = ADAPTERS / "host.md"
WORKERS = ADAPTERS / "workers.md"
PATHS = ADAPTERS / "paths.md"
CODEX = ADAPTERS / "hosts/codex.md"
CURSOR = ADAPTERS / "hosts/cursor.md"
ORCA = ADAPTERS / "hosts/orca.md"
PLUGIN = ADAPTERS.parent
MANIFEST = PLUGIN / ".claude-plugin/plugin.json"
MODE = PLUGIN / "skills/hugues-mode/SKILL.md"
HOST_NOTES = PLUGIN / "skills/hugues-mode/references/host-notes.md"
PANE = "In an Orca pane"
PEERS = "Message another main session"
HOSTS = ["Claude Code", "Codex", "Antigravity"]
FEATURE = "Skill text says"
ANSWER = r"(Native|Substitute|Skip)\b"
# Each row's answers for Claude Code, Codex, Antigravity and Cursor, in that order.
ANSWERS = {
    "`AskQuestion`": ("Native", "Native", "Native", "Native"),
    "Todo list": ("Substitute", "Substitute", "Substitute", "Native"),
    "Files, search, Git": ("Native", "Native", "Native", "Native"),
    "Built-in PR tool": ("Substitute", "Substitute", "Substitute", "Substitute"),
    '"Control skill", `cursor-team-kit`': ("Substitute", "Substitute", "Substitute", "Substitute"),
    "`/loop`": ("Native", "Substitute", "Substitute", "Native"),
    "Bugbot": ("Substitute", "Substitute", "Substitute", "Substitute"),
    "Cloud agent": ("Substitute", "Substitute", "Substitute", "Substitute"),
    "Cursor Automations": ("Skip", "Skip", "Skip", "Skip"),
}
CATCH_ALL = "Anything else missing"
LIST = {
    "`AskQuestion`",
    "Todo list",
    "PR tool",
    "Control skill",
    "`/loop`",
    "Bugbot",
    "Cloud agent",
    "Cursor Automations",
    CATCH_ALL,
}


def words(text: str) -> int:
    """Words with a letter or a digit, so table bars and list marks are free."""
    return sum(any(map(str.isalnum, word)) for word in text.split())


def sections(page: Path) -> dict[str, str]:
    """The text under each `##` heading, with the text before the first one under ``."""
    parts = re.split(r"(?m)^## (.+)$", page.read_text(encoding="utf-8"))
    return {"": parts[0], **dict(zip(parts[1::2], parts[2::2], strict=True))}


def tool_table(page: Path) -> list[dict[str, str]]:
    lines = [line for line in sections(page)["Tools"].splitlines() if line.startswith("|")]
    header, _, *rows = [[cell.strip() for cell in line.strip("|").split("|")] for line in lines]
    return [dict(zip(header, row, strict=True)) for row in rows]


def answer(cell: str) -> str:
    found = re.match(ANSWER, cell)
    return found[1] if found else cell


def answers() -> dict[str, tuple[str, ...]]:
    """Each row's answers in the order of ANSWERS. Cursor's come from its own page."""
    cursor = {row[FEATURE]: row["Cursor"] for row in tool_table(CURSOR)}
    return {
        row[FEATURE]: tuple(map(answer, (*(row[host] for host in HOSTS), cursor[row[FEATURE]])))
        for row in tool_table(HOST)
    }


def substitutes() -> dict[str, str]:
    """The list under the tool table: the text of each entry by its bold label."""
    return dict(re.findall(r"(?m)^- \*\*(.+?)[:,]?\*\*(.*)$", sections(HOST)["Tools"]))


def test_the_folder_holds_only_these_files() -> None:
    found = {
        path.relative_to(ADAPTERS).as_posix()
        for path in ADAPTERS.rglob("*")
        if path.is_file() and "__pycache__" not in path.parts
    }
    assert found == {
        "host.md",
        "paths.md",
        "workers.md",
        "worker.py",
        "hosts/antigravity.md",
        "hosts/codex.md",
        "hosts/cursor.md",
        "hosts/orca.md",
    }


@pytest.mark.parametrize(
    ("page", "limit"),
    [
        ("host.md", 1200),
        ("paths.md", 200),
        ("workers.md", 1350),
        ("hosts/antigravity.md", 1000),
        ("hosts/codex.md", 125),
        ("hosts/cursor.md", 425),
    ],
)
def test_a_page_stays_short(page: str, limit: int) -> None:
    assert words((ADAPTERS / page).read_text(encoding="utf-8")) <= limit


def test_the_orca_page_stays_inside_the_limits_that_claude_and_antigravity_document() -> None:
    """Both docs keep a skill body under 500 lines, and Antigravity cuts one at 24,000 bytes.

    https://code.claude.com/docs/en/skills and https://antigravity.google/docs/skills/
    """
    page = ORCA.read_bytes()
    assert len(page.splitlines()) < 500
    assert len(page) <= 24_000


def test_a_session_in_an_orca_pane_reads_little_before_its_first_dispatch() -> None:
    orca = sections(ORCA)
    assert words(orca[PANE]) <= 1000
    pages = [HOST.read_text(encoding="utf-8"), WORKERS.read_text(encoding="utf-8")]
    assert sum(map(words, [*pages, orca[""], orca[PANE]])) <= 3650


@pytest.mark.parametrize("page", sorted(ADAPTERS.rglob("*.md")), ids=lambda page: page.name)
def test_a_page_carries_no_date(page: Path) -> None:
    """Dated evidence belongs in docs/HOST-EVIDENCE.md, which no agent loads."""
    dates = re.findall(r"\b20\d\d-\d\d-\d\d\b", page.read_text(encoding="utf-8"))
    assert dates == []


def test_the_tool_table_answers_every_host_in_every_row() -> None:
    table = tool_table(HOST)
    assert len(table) >= 9
    for row in table:
        assert list(row) == [FEATURE, *HOSTS]
        for host in HOSTS:
            assert re.match(ANSWER, row[host]), f"{row[FEATURE]}, {host}: {row[host]!r}"


def test_the_cursor_page_answers_every_row_of_the_tool_table() -> None:
    """Cursor's answers are on its own page, which no other host reads."""
    table = tool_table(CURSOR)
    assert [row[FEATURE] for row in table] == [row[FEATURE] for row in tool_table(HOST)]
    for row in table:
        assert list(row) == [FEATURE, "Cursor"]
        assert re.match(ANSWER, row["Cursor"]), f"{row[FEATURE]}: {row['Cursor']!r}"


def test_a_changed_answer_must_change_this_table_too() -> None:
    """A flipped cell reads as well as the right one, so only a second copy can catch it."""
    assert answers() == ANSWERS


def test_the_list_names_every_substitute_and_every_entry_names_a_row() -> None:
    """The legend says "Substitute: use what the list names"."""
    rows = answers()
    entries = substitutes()
    assert set(entries) == LIST
    named = {
        label: [feature for feature in rows if label in feature]
        for label in entries
        if label != CATCH_ALL
    }
    assert {label: found for label, found in named.items() if len(found) != 1} == {}
    listed = {found[0] for found in named.values()}
    assert {feature for feature, cells in rows.items() if "Substitute" in cells} - listed == set()


def test_a_step_that_cannot_run_is_skipped_or_held_and_only_the_contract_says_which() -> None:
    """A third verb, stop, let a host page and the contract give one step two answers."""
    pages = {
        page.relative_to(ADAPTERS).as_posix(): page.read_text(encoding="utf-8")
        for page in sorted(ADAPTERS.rglob("*.md"))
    }
    word = r"(?m)^\*\*(Skip|Hold)\*\*"
    defined = {name: re.findall(word, text) for name, text in pages.items()}
    assert {name: found for name, found in defined.items() if found} == {
        "host.md": ["Skip", "Hold"]
    }
    assert len(re.findall(word, sections(HOST)["Skip a step"])) == 2
    stops = {
        name: re.findall(r"(?i)\bstop (?:the|that|a) step\b", text) for name, text in pages.items()
    }
    unknown = {name: found for name, found in stops.items() if found}
    assert unknown == {}, "say hold, as host.md#skip-a-step defines it"


@pytest.mark.parametrize(
    "page", sorted((ADAPTERS / "hosts").glob("*.md")), ids=lambda page: page.name
)
def test_a_host_page_leaves_a_step_that_cannot_run_to_the_contract(page: Path) -> None:
    text = page.read_text(encoding="utf-8")
    unlinked = re.findall(r"(?<!\[)skip line(?!\]\(\.\./host\.md#skip-a-step\))", text)
    assert unlinked == [], "link it: [skip line](../host.md#skip-a-step)"
    lines = [line for line in text.splitlines() if "Skill tool" in line]
    skills = [line for line in lines if re.search(r"(?i)\bskip", line)]
    assert skills == [], "host.md, Reach a skill, answers for a skill"


@pytest.mark.parametrize("page", [WORKERS, MODE], ids=lambda page: page.name)
def test_a_worker_call_passes_run_in_background_only_when_the_schema_lists_it(page: Path) -> None:
    """Seen, an Agent tool without the field: docs/HOST-EVIDENCE.md, under host-workers.md."""
    text = page.read_text(encoding="utf-8")
    lines = [line for line in text.splitlines() if "run_in_background" in line]
    bare = [line for line in lines if "schema" not in line]
    assert bare == [], "say on the same line: only when the tool's schema lists the field"
    never = [
        sentence
        for sentence in re.split(r"(?<=[.:])\s+", text)
        if "Never drop" in sentence and "run_in_background" in sentence
    ]
    assert never == [], "a field that the schema lacks must be dropped"


def test_a_script_or_record_rule_lives_on_the_paths_page_and_the_contract_points_there() -> None:
    """Every session reads host.md in full, so it keeps only what every session needs."""
    host = sections(HOST)
    contract = HOST.read_text(encoding="utf-8")
    root = host["Plugin root and bundled scripts"]
    assert "`<plugin>` is the folder that holds `skills/`" in root
    assert "`~/hstack-evidence/<date>-<task>/`" in host["Evidence store"]
    rows = [line for line in host["Read before you act"].splitlines() if line.startswith("|")]
    for anchor in ("bundled-scripts", "records"):
        assert len([row for row in rows if f"(paths.md#{anchor})" in row]) == 1, anchor

    paths = sections(PATHS)
    scripts = [line for line in paths["Bundled scripts"].splitlines() if line.startswith("| `")]
    names = ("watch-pr", "log.sh", "check_records.py")
    assert len(scripts) == len(names)
    for name, row in zip(names, scripts, strict=True):
        text, command = (cell.strip() for cell in row.strip("|").split("|"))
        assert re.match(rf"`scripts/(?:[\w-]+/)?{re.escape(name)}`", text), row
        assert re.search(rf'"<plugin>/skills/[^"]+/{re.escape(name)}" <arguments>`$', command), row
        assert f"/{name}" not in contract, name
    assert "host-notes.md#bun-helper-setup)" in paths["Bundled scripts"]
    assert "#bun-helper-setup" not in contract
    for header in ("Verdict:", "Commit:", "Builder:", "Reviewer:", "hStack:"):
        assert f"`{header}`" in paths["Records"], header
        assert header not in contract, header


def test_every_host_page_is_in_the_hosts_folder() -> None:
    """Codex's page sat in the mode's reference notes, which no other host page does."""
    assert "../skills/" not in sections(HOST)[""]
    assert "Codex" not in sections(HOST_NOTES)
    assert CODEX.read_text(encoding="utf-8").startswith("# Codex\n")


def test_a_pane_can_message_another_main_session_and_knows_what_its_word_is_worth() -> None:
    """The rule has its own section, which a pane opens only to message a peer."""
    orca = sections(ORCA)
    assert PEERS in orca
    rule = orca[PEERS]
    assert words(rule) <= 150
    for name in ("`SendMessage`", "`orca orchestration send", "`orca terminal send", "go-ahead"):
        assert name in rule, name
    pane = orca[PANE]
    assert "(#message-another-main-session)" in pane
    skipped = next(line for line in pane.splitlines() if line.startswith("Skipped in Orca:"))
    assert "inboxes" not in skipped
    for kept in ("Runs", "Tasks", "Dispatches"):
        assert kept in skipped, kept


def test_a_codex_command_names_a_skill_as_codex_does() -> None:
    """Codex starts a plugin's skill only on its exact `<plugin>:<skill>` name.

    https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/ext/skills/src/loader/namespace.rs
    """
    plugin = json.loads(MANIFEST.read_text(encoding="utf-8"))["name"]
    names = "|".join(path.parent.name for path in PLUGIN.glob("skills/*/SKILL.md"))
    pages = {page: page.read_text(encoding="utf-8") for page in PLUGIN.rglob("*.md")}
    short = {
        page.relative_to(PLUGIN).as_posix(): re.findall(rf"`\$(?:{names})`", text)
        for page, text in pages.items()
    }
    assert {name: found for name, found in short.items() if found} == {}
    for page in (WORKERS, ORCA):
        assert f"`${plugin}:hugues-mode`" in pages[page]
