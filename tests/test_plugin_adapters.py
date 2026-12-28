"""Keep plugin/adapters/ small, undated and answered for every host."""

import importlib.util
import json
import re
from pathlib import Path

import pytest

ADAPTERS = Path(__file__).resolve().parent.parent / "plugin/adapters"
HOST = ADAPTERS / "host.md"
WORKERS = ADAPTERS / "workers.md"
CODEX = ADAPTERS / "hosts/codex.md"
CURSOR = ADAPTERS / "hosts/cursor.md"
OMP = ADAPTERS / "hosts/omp.md"
TOOLS = ADAPTERS / "tools.md"
PANE = ADAPTERS / "hosts/orca-pane.md"
INTERACTIVE = ADAPTERS / "hosts/orca-pane-interactive.md"
OMP_PANE = ADAPTERS / "hosts/orca-pane-omp.md"
PLUGIN = ADAPTERS.parent
MANIFEST = PLUGIN / ".claude-plugin/plugin.json"
MODE = PLUGIN / "skills/hugues-mode/SKILL.md"
HOST_NOTES = PLUGIN / "skills/hugues-mode/references/host-notes.md"
PEERS = "Message another main session"
HOSTS = ["Claude Code", "Codex", "Antigravity"]
FEATURE = "Skill text says"
ANSWER = r"(Native|Substitute|Skip)\b"
LABELLED = r"(?m)^- \*\*(.+?)[:,]?\*\*(.*)$"
# A host that answers on its own page, which no other host reads.
OWN_TABLE = {"Cursor": CURSOR, "omp": OMP}
# Each row's answers for Claude Code, Codex, Antigravity, Cursor and omp, in that order.
ANSWERS = {
    "`AskQuestion`": ("Native", "Native", "Native", "Native", "Native"),
    "Todo list": ("Substitute", "Substitute", "Substitute", "Native", "Native"),
    "Files, search, Git": ("Native", "Native", "Native", "Native", "Native"),
    "Built-in PR tool": ("Substitute", "Substitute", "Substitute", "Substitute", "Substitute"),
    '"Control skill", `cursor-team-kit`': ("Substitute",) * 5,
    "`/loop`": ("Native", "Substitute", "Substitute", "Native", "Substitute"),
    "Bugbot": ("Substitute", "Substitute", "Substitute", "Substitute", "Substitute"),
    "Cloud agent": ("Substitute", "Substitute", "Substitute", "Substitute", "Substitute"),
    "Cursor Automations": ("Skip", "Skip", "Skip", "Skip", "Skip"),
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
    """The table on tools.md, or under `## Tools` on a host page that has its own answers."""
    text = sections(page)["" if page == TOOLS else "Tools"]
    lines = [line for line in text.splitlines() if line.startswith("|")]
    header, _, *rows = [[cell.strip() for cell in line.strip("|").split("|")] for line in lines]
    return [dict(zip(header, row, strict=True)) for row in rows]


def answer(cell: str) -> str:
    found = re.match(ANSWER, cell)
    return found[1] if found else cell


def answers() -> dict[str, tuple[str, ...]]:
    """Each row's answers in the order of ANSWERS."""
    own = [
        {row[FEATURE]: row[host] for row in tool_table(page)} for host, page in OWN_TABLE.items()
    ]
    return {
        row[FEATURE]: tuple(
            map(answer, (*(row[host] for host in HOSTS), *(table[row[FEATURE]] for table in own)))
        )
        for row in tool_table(TOOLS)
    }


def substitutes() -> dict[str, str]:
    """The text of each entry by its bold label: what every session needs, then tools.md."""
    texts = (sections(HOST)["Tools"], sections(TOOLS)[""])
    found = [entry for text in texts for entry in re.findall(LABELLED, text)]
    entries = dict(found)
    assert len(entries) == len(found), "one label, one entry"
    return entries


def test_the_folder_holds_only_these_files() -> None:
    found = {
        path.relative_to(ADAPTERS).as_posix()
        for path in ADAPTERS.rglob("*")
        if path.is_file() and "__pycache__" not in path.parts
    }
    assert found == {
        "host.md",
        "records.md",
        "tools.md",
        "workers.md",
        "worker.py",
        "hosts/antigravity.md",
        "hosts/codex.md",
        "hosts/cursor.md",
        "hosts/omp.md",
        "hosts/orca-bot-group.md",
        "hosts/orca-bot-results.md",
        "hosts/orca-bot-start.md",
        "hosts/orca-bot.md",
        "hosts/orca-pane-commands.md",
        "hosts/orca-pane-interactive.md",
        "hosts/orca-pane-omp.md",
        "hosts/orca-pane-one-shot.md",
        "hosts/orca-pane.md",
    }


@pytest.mark.parametrize(
    ("page", "limit"),
    [
        ("host.md", 1025),
        ("records.md", 150),
        ("tools.md", 250),
        ("workers.md", 1350),
        ("hosts/antigravity.md", 1000),
        ("hosts/codex.md", 125),
        ("hosts/cursor.md", 425),
        ("hosts/omp.md", 600),
        ("hosts/orca-bot-group.md", 150),
        ("hosts/orca-bot-results.md", 400),
        ("hosts/orca-bot-start.md", 325),
        ("hosts/orca-bot.md", 950),
        ("hosts/orca-pane-commands.md", 225),
        ("hosts/orca-pane-interactive.md", 275),
        ("hosts/orca-pane-omp.md", 450),
        ("hosts/orca-pane-one-shot.md", 225),
        ("hosts/orca-pane.md", 650),
    ],
)
def test_a_page_stays_short(page: str, limit: int) -> None:
    assert words((ADAPTERS / page).read_text(encoding="utf-8")) <= limit


@pytest.mark.parametrize("page", sorted(ADAPTERS.rglob("*.md")), ids=lambda page: page.name)
def test_a_page_stays_inside_the_limits_that_claude_and_antigravity_document(page: Path) -> None:
    """Both docs advise a skill body under 500 lines. Antigravity cuts a preloaded body at 24,000
    bytes, and a body that it reads when needed at 800 lines or 46,080 bytes per read.

    https://code.claude.com/docs/en/skills and https://antigravity.google/docs/skills/
    """
    content = page.read_bytes()
    assert len(content.splitlines()) < 500
    assert len(content) <= 24_000


@pytest.mark.parametrize("page", sorted(ADAPTERS.rglob("*.md")), ids=lambda page: page.name)
def test_a_page_carries_no_date(page: Path) -> None:
    """Dated evidence belongs in docs/HOST-EVIDENCE.md, which no agent loads."""
    dates = re.findall(r"\b20\d\d-\d\d-\d\d\b", page.read_text(encoding="utf-8"))
    assert dates == []


def test_the_tool_table_answers_every_host_in_every_row() -> None:
    table = tool_table(TOOLS)
    assert len(table) >= 9
    for row in table:
        assert list(row) == [FEATURE, *HOSTS]
        for host in HOSTS:
            assert re.match(ANSWER, row[host]), f"{row[FEATURE]}, {host}: {row[host]!r}"


@pytest.mark.parametrize("host", OWN_TABLE)
def test_a_host_with_its_own_table_answers_every_row_of_the_tool_table(host: str) -> None:
    table = tool_table(OWN_TABLE[host])
    assert [row[FEATURE] for row in table] == [row[FEATURE] for row in tool_table(TOOLS)]
    for row in table:
        assert list(row) == [FEATURE, host]
        assert re.match(ANSWER, row[host]), f"{row[FEATURE]}: {row[host]!r}"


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


def route_table() -> dict[str, list[str]]:
    lines = [line for line in sections(WORKERS)["Pick the route"].splitlines() if "|" in line]
    rows = [[cell.strip() for cell in line.strip("|").split("|")] for line in lines]
    return {host: cells for host, *cells in rows}


def test_in_omp_a_role_runs_through_its_own_cli_and_never_through_omps_provider() -> None:
    """omp's provider and gateway bill per token, and its `task` tool runs on them."""
    claude, gemini, _ = route_table()["omp"]
    assert "`harness: claude`" in claude
    assert "`agy -p`" in gemini
    assert "`task`" not in claude + gemini
    [rule] = [line for line in OMP.read_text(encoding="utf-8").splitlines() if "gateway" in line]
    assert "**Never buy a Claude or Gemini model through omp's own provider or gateway.**" in rule
    assert "never start such a role with `task`" in rule


def test_a_model_that_runs_through_omp_has_a_route_on_every_host_and_is_never_a_default() -> None:
    """The user's provider bills it per token, so only the user may name one."""
    header, _, *rows = route_table().items()
    assert "`<provider>/<id>`" in header[1][2]
    assert "(hosts/omp.md#call-a-model-through-omp)" in header[1][2]
    cells = {host: cells[2] for host, cells in rows}
    bot = cells.pop("Orca bot chat, any host")
    assert (set(cells.values()), bot) == ({"`worker.py`"}, "None")
    rule = sections(OMP)["Call a model through omp"]
    assert "`harness: omp`" in rule
    assert "**Use one only where the models file or the user names it.**" in rule
    assert "**It never approves code that it built.**" in rule
    defaults = sections(WORKERS)["Model defaults and role labels"].split("| Role labels |")[1]
    setup = (PLUGIN / "skills/setup-hstack/SKILL.md").read_text(encoding="utf-8")
    shape, tiers = setup.split("```")[1], setup.split("## Model tiers")[1].split("\n## ")[0]
    levels = r"`?([\w./-]+)`? (?:low|medium|high|xhigh)\b"
    named = [re.findall(levels, text) for text in (defaults.split("\n\n")[0], shape)]
    assert all(named)
    assert [model for models in named for model in models if "/" in model] == []
    assert "deepseek" not in tiers.lower()


def test_in_an_orca_pane_a_model_that_runs_through_omp_gets_a_terminal_of_its_own() -> None:
    """The owner watches omp itself and types to it, which a runner's log in a pane hides."""
    [pane] = [
        line
        for line in sections(WORKERS)["Pick the route"].splitlines()
        if line.startswith("- In an Orca pane")
    ]
    assert "`<provider>/<id>` gets [an omp terminal](hosts/orca-pane-omp.md)" in pane
    assert "[an omp terminal](orca-pane-omp.md)" in sections(OMP)["Call a model through omp"]
    page = OMP_PANE.read_text(encoding="utf-8")
    assert "Never run it through `worker.py` here." in page
    [launch] = re.findall(r"`(orca terminal create [^`]*)`", page)
    # exec turns the end of omp into terminal_exited, and only omp's own flag caps the cost.
    parts = ("&& exec omp ", "--model <provider>/<id> ", "--thinking ", "--max-cost ")
    for part in (*parts, "--config '<rules>' ", "--approval-mode write "):
        assert part in launch, part
    assert " -p " not in launch, "omp -p ends after one answer and shows no screen"


def test_the_rules_of_an_omp_terminal_are_those_that_worker_py_gives_its_own_omp_jobs(
    tmp_path: Path,
) -> None:
    """Without them omp runs every command unasked, and may go on with another model."""
    [shown] = re.findall(r"```json\n(.*?)```", OMP_PANE.read_text(encoding="utf-8"), re.S)
    spec = importlib.util.spec_from_file_location("hstack_worker_rules", ADAPTERS / "worker.py")
    assert spec and spec.loader
    worker = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(worker)
    rules = worker.omp_settings({"access": "edit", "allow": ["git commit *"]})
    rules.pop("skills")  # The terminal is the owner's own omp, so it keeps the owner's skills.
    # A person can type in a terminal, so what stands on the input line must be theirs.
    assert json.loads(shown) == {**rules, "composer": {"predictions": False}}
    job = {"id": "job", "out_dir": str(tmp_path), "schema_path": "schema", "timeout_s": 60}
    job |= {"access": "edit", "allow": ["git commit *"], "effort": "<effort>", "max_cost_usd": 1}
    command, _ = worker.omp_command({**job, "model": "<provider>/<id>"}, "brief", "")
    given = " ".join(command[1:]).replace(str(tmp_path / "job.omp.yml"), "'<rules>'")
    page = OMP_PANE.read_text(encoding="utf-8")
    [launch] = re.findall(r"exec omp (.*?) 'Read <brief>", page)
    # What only a run without a screen needs: one answer as JSON, no session and a deadline.
    headless = {"-p", "--mode json", "--output-schema schema", "--no-session", "--max-time 60"}
    flags = r"--?[a-z][^ ]*(?: (?!-)[^ ]+)?"
    assert set(re.findall(flags, launch)) == set(re.findall(flags, given)) - headless


def test_every_lane_to_omp_keeps_claude_and_gemini_off_its_provider() -> None:
    """worker.py refuses such an id. A terminal does not, so each page of its lane says so."""
    assert "**Never a Claude or Gemini model.**" in sections(OMP)["Call a model through omp"]
    assert "never a Claude or Gemini one" in OMP_PANE.read_text(encoding="utf-8")


def test_the_one_shot_lane_leaves_omp_models_to_their_own_terminal() -> None:
    page = (ADAPTERS / "hosts/orca-pane-one-shot.md").read_text(encoding="utf-8")
    assert "except `<provider>/<id>`" in page


def test_a_worker_that_runs_in_omp_does_not_take_itself_for_the_lead() -> None:
    """worker.py's omp inherits what makes the contract send a session to this page."""
    before = sections(OMP)[""]
    assert "If your brief starts by naming `worker.md`, you are a worker, not the lead." in before


def test_in_omp_the_sessions_model_never_approves_its_own_code() -> None:
    """The general rule falls back to the session's model, so it must send omp to its own rule."""
    page = OMP.read_text(encoding="utf-8")
    rule = page.split("\n### Hold the final review\n")[1].split("\n### ")[0]
    assert "[hold](../host.md#skip-a-step)" in rule
    assert "Your session's model never approves its own code" in rule
    assert "open no PR" in rule
    steps = sections(WORKERS)["Model defaults and role labels"].splitlines()
    [fallback] = [step for step in steps if "If none is accepted, use `inherit-parent`" in step]
    assert "(hosts/omp.md#hold-the-final-review)" in fallback


def test_the_contract_tells_omp_from_claude_code_and_from_the_workers_that_omp_starts() -> None:
    """omp's shell holds `CLAUDECODE` too, and a `claude` or `agy` that omp starts inherits
    `OMPCODE`. Their shell tools are `Bash` and `run_command`."""
    [row] = [line for line in HOST.read_text(encoding="utf-8").splitlines() if "omp.md" in line]
    for sign in ("`OMPCODE` is set, even beside `CLAUDECODE`", "`bash`", "before any other"):
        assert sign in row, sign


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


def test_every_host_page_is_in_the_hosts_folder() -> None:
    """Codex's page sat in the mode's reference notes, which no other host page does."""
    assert "../skills/" not in sections(HOST)[""]
    assert "Codex" not in sections(HOST_NOTES)
    assert CODEX.read_text(encoding="utf-8").startswith("# Codex\n")


def test_a_pane_can_message_another_main_session_and_knows_what_its_word_is_worth() -> None:
    """The rule has its own section on the page that every pane reads."""
    orca = sections(PANE)
    assert PEERS in orca
    rule = orca[PEERS]
    assert words(rule) <= 150
    for name in ("`SendMessage`", "`orca orchestration send", "`orca terminal send", "go-ahead"):
        assert name in rule, name
    pane = orca["What you may run"]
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
    for page in (WORKERS, INTERACTIVE):
        assert f"`${plugin}:hugues-mode`" in pages[page]
