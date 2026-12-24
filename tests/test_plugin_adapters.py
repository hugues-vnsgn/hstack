"""Keep plugin/adapters/ small, undated and answered for every host."""

import json
import re
from pathlib import Path

import pytest

ADAPTERS = Path(__file__).resolve().parent.parent / "plugin/adapters"
HOST = ADAPTERS / "host.md"
WORKERS = ADAPTERS / "workers.md"
CURSOR = ADAPTERS / "hosts/cursor.md"
ORCA = ADAPTERS / "hosts/orca.md"
PLUGIN = ADAPTERS.parent
MANIFEST = PLUGIN / ".claude-plugin/plugin.json"
PANE = "In an Orca pane"
HOSTS = ["Claude Code", "Codex", "Antigravity"]
FEATURE = "Skill text says"
ANSWER = r"(Native|Substitute|Skip)\b"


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


def test_the_folder_holds_exactly_six_files() -> None:
    found = {
        path.relative_to(ADAPTERS).as_posix()
        for path in ADAPTERS.rglob("*")
        if path.is_file() and "__pycache__" not in path.parts
    }
    assert found == {
        "host.md",
        "workers.md",
        "worker.py",
        "hosts/antigravity.md",
        "hosts/cursor.md",
        "hosts/orca.md",
    }


@pytest.mark.parametrize(
    ("page", "limit"),
    [
        ("host.md", 1300),
        ("workers.md", 1350),
        ("hosts/antigravity.md", 1000),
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
    assert sum(map(words, [*pages, orca[""], orca[PANE]])) <= 3750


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
