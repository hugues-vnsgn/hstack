"""Keep plugin/adapters/ small, undated and answered for every host."""

import importlib.util
import itertools
import json
import re
import subprocess
from pathlib import Path
from types import ModuleType
from typing import Any

import pytest

ADAPTERS = Path(__file__).resolve().parent.parent / "plugin/adapters"
HOST = ADAPTERS / "host.md"
WORKERS = ADAPTERS / "workers.md"
CODEX = ADAPTERS / "hosts/codex.md"
CURSOR = ADAPTERS / "hosts/cursor.md"
OMP = ADAPTERS / "hosts/omp.md"
TOOLS = ADAPTERS / "tools.md"
PANE = ADAPTERS / "hosts/orca-pane.md"
REVIEW = ADAPTERS / "hosts/orca-pane-one-shot.md"
WORKER = ADAPTERS / "hosts/orca-worker.md"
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
        "hosts/orca-pane-one-shot.md",
        "hosts/orca-pane.md",
        "hosts/orca-worker.md",
    }


@pytest.mark.parametrize(
    ("page", "limit"),
    [
        ("host.md", 1040),
        ("records.md", 150),
        ("tools.md", 250),
        ("workers.md", 1420),
        ("hosts/antigravity.md", 1050),
        ("hosts/codex.md", 125),
        ("hosts/cursor.md", 425),
        ("hosts/omp.md", 625),
        ("hosts/orca-bot-group.md", 150),
        ("hosts/orca-bot-results.md", 400),
        ("hosts/orca-bot-start.md", 325),
        ("hosts/orca-bot.md", 950),
        ("hosts/orca-pane-commands.md", 225),
        ("hosts/orca-pane-one-shot.md", 295),
        ("hosts/orca-pane.md", 630),
        ("hosts/orca-worker.md", 980),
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


def test_in_orca_a_worker_gets_its_own_terminal_and_only_a_review_gets_the_script() -> None:
    """The owner watches the agent itself and types to it, which a runner's log hides."""
    routes = sections(WORKERS)["Pick the route"]
    rule = routes.split("- **In an Orca pane or chat,**")[1].split("\n- ")[0]
    review, other = re.findall(r"(?m)^  - (.+)$", rule)
    assert "whose verdict counts" in review and "(hosts/orca-pane-one-shot.md)" in review
    for reviewer in ("interrogate", "cross-judge", "One review", "verifier", "Factory run"):
        assert reviewer in review, reviewer
    assert other.startswith("Every other job") and "(hosts/orca-worker.md)" in other
    for job in ("build", "arena runner", "research", "audit"):
        assert job in other, job
    assert "The Agent tool and `invoke_subagent` stay." in rule
    assert "(orca-worker.md)" in sections(OMP)["Call a model through omp"]
    assert '`"review": true`' in REVIEW.read_text(encoding="utf-8")
    page = WORKER.read_text(encoding="utf-8")
    [never] = [line for line in page.splitlines() if line.startswith("**If Orca cannot open")]
    for route in ("`worker.py`", "`agy -p`", "`claude -p`", "`omp -p`", "a script that starts"):
        assert route in never, route


def launch_lines() -> dict[str, str]:
    """Each runtime's command on the worker page, up to its prompt."""
    page = WORKER.read_text(encoding="utf-8")
    lines = re.findall(r"(?m)^   ((omp|agy|claude) --.*)$", page)
    assert [name for _, name in lines] == ["omp", "agy", "claude"]
    prompt = "'Read <brief> and do what it says.'"
    assert [line for line, _ in lines if not line.endswith(prompt)] == []
    return {name: line.removesuffix(prompt).strip() for line, name in lines}


def flags(command: str) -> set[str]:
    """Each flag with its value, if it has one."""
    return set(re.findall(r"(?<!\S)--?[a-z][^ ]*(?: (?!-)[^ ]+)?", command))


def rules_shown() -> list[Any]:
    """The rules on the worker page: omp's, what omp adds to only read, agy's and Claude Code's."""
    shown = re.findall(r"```json\n(.*?)```", WORKER.read_text(encoding="utf-8"), re.S)
    assert len(shown) == 4
    return [json.loads(text) for text in shown]


@pytest.fixture
def worker() -> ModuleType:
    spec = importlib.util.spec_from_file_location("hstack_worker_rules", ADAPTERS / "worker.py")
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def job(folder: Path, model: str, access: str, allow: list[str]) -> dict[str, object]:
    return {
        "id": "job",
        "out_dir": str(folder),
        "schema_path": "schema",
        "timeout_s": 60,
        "max_turns": 20,
        "max_cost_usd": 1,
        "plugin_dir": "'<plugin>'",
        "effort": "<effort>",
        "model": model,
        "access": access,
        "allow": allow,
    }


def test_the_launch_command_ends_with_the_agent_and_marks_it_as_a_worker(
    worker: ModuleType,
) -> None:
    [launch] = re.findall(r"`(orca terminal create [^`]*)`\.", WORKER.read_text(encoding="utf-8"))
    # exec turns the end of the agent into terminal_exited.
    [given] = re.findall(r"&& exec env (.*) <launch line>\"$", launch)
    marked = dict(pair.split("=") for pair in given.split())
    assert marked == {name: value for name, value in worker.child_env().items() if name in marked}
    assert "HSTACK_WORKER" in marked


def test_an_omp_terminal_gets_the_rules_and_flags_of_a_worker_py_job(
    worker: ModuleType, tmp_path: Path
) -> None:
    """Without them omp runs every command unasked, and may go on with another model."""
    given = job(tmp_path, "<provider>/<id>", "edit", ["git commit *"])
    rules = worker.omp_settings(given)
    rules.pop("skills")  # The terminal is the owner's own omp, so it keeps the owner's skills.
    # A person can type in a terminal, so what stands on the input line must be theirs.
    assert rules_shown()[0] == {**rules, "composer": {"predictions": False}}
    command, _ = worker.omp_command(given, "brief", "")
    started = " ".join(command[1:]).replace(str(tmp_path / "job.omp.yml"), "'<rules>'")
    # What only a run without a screen needs: one answer as JSON, no session and a deadline.
    headless = {"-p", "--mode json", "--output-schema schema", "--no-session", "--max-time 60"}
    assert flags(launch_lines()["omp"]) == flags(started) - headless


def test_an_agy_terminal_gets_the_rules_and_flags_of_a_worker_py_job(
    worker: ModuleType, tmp_path: Path
) -> None:
    allow = ["write_file(<reports>)", "command(git commit)"]
    given = job(tmp_path, "<model>", "read", allow)
    command, _ = worker.agy_command(given, "brief", "")
    [rules] = [value for value in command if value.startswith("{")]
    assert rules_shown()[2] == json.loads(rules)
    started = (
        " ".join(command[1:]).replace(rules, "'<rules>'").replace("-mode plan", "-mode <mode>")
    )
    # What only a run without a screen needs: the prompt, one answer as JSON and a deadline.
    headless = {"-p brief", "--output-format stream-json", "--json-schema schema"}
    headless.add("--print-timeout 60s")
    assert flags(launch_lines()["agy"]) == (flags(started) - headless) | {"--prompt-interactive"}


def test_a_claude_terminal_gets_the_rules_and_flags_of_a_worker_py_job(
    worker: ModuleType, tmp_path: Path
) -> None:
    given = job(tmp_path, "<id>", "read", ["Edit(/<reports>/**)", "Bash(git commit *)"])
    command, _ = worker.claude_command(given, "brief", "schema")
    allowed = command.pop(command.index("--allowedTools") + 1)
    command.remove("--allowedTools")  # A terminal gets these from its rules file.
    assert rules_shown()[3] == {"permissions": {"allow": allowed.split(",")}}
    started = " ".join(command[1:]).replace("-mode dontAsk", "-mode <mode>")
    # What only a run without a screen needs: one answer as JSON, no session, no question, a limit.
    headless = {"-p", "--output-format json", "--json-schema schema", "--no-session-persistence"}
    headless |= {"--permission-prompts none", "--max-turns 20"}
    # --strict-mcp-config alone already leaves out the owner's servers.
    headless.add(f"--mcp-config {worker.EMPTY_MCP}")
    # A screen could stop at Chrome's question, and a wait then calls it idle.
    screen = {"--settings '<rules>'", "--no-chrome"}
    assert flags(launch_lines()["claude"]) == (flags(started) - headless) | screen


def test_a_terminal_gets_the_access_flags_of_a_worker_py_job(worker: ModuleType) -> None:
    page = WORKER.read_text(encoding="utf-8")
    rows = re.findall(r"(?m)^   \| `([a-z-]+)` \| `([^`]+)`.*? \| `([^`]+)` \| (.+) \|$", page)
    agy = {access: " ".join(found) for access, found in worker.AGY_ACCESS.items()}
    claude = {access: " ".join(found[0]) for access, found in worker.CLAUDE_ACCESS.items()}
    # In plan mode, agy answers a follow-up with a plan and waits. A rule stops edits instead.
    agy["read"] = agy["edit"]
    assert '`"deny": ["write_file(<checkout>)"]`' in page
    assert {access: cell for access, cell, _, _ in rows} == agy
    assert {access: cell for access, _, cell, _ in rows} == claude
    omp = {access: cell for access, _, _, cell in rows}
    assert omp["owner-approved"].startswith(f"`{' '.join(worker.OMP_ACCESS['owner-approved'][0])}`")
    # It needs `write` for its report, so a rule must close the checkout to that tool.
    reads = ",".join(worker.OMP_ACCESS["read"][1])
    assert omp["read"].startswith(f"`--tools {reads},write`, with `toolInterceptor`")


@pytest.mark.parametrize(
    ("call", "refused"),
    [
        ({"path": "/r/reports/one.md", "content": "x"}, False),
        ({"path": "/repo/one.md", "content": "x"}, True),
        ({"path": "one.md", "content": "x"}, True),
        ({"path": "/r/reports/../../repo/one.md", "content": "x"}, True),
        ({"path": "/repo/one.md", "content": '{"path":"/r/reports/one.md"'}, True),
        ({"content": "x", "path": "/r/reports/one.md"}, True),
    ],
)
def test_an_omp_worker_that_only_reads_writes_only_its_reports(
    call: dict[str, str], refused: bool
) -> None:
    """omp refuses a call when the pattern is found in its arguments as JSON, `path` first."""
    [rule] = rules_shown()[1]["toolInterceptor"]["rules"]
    pattern = rule["pattern"].replace("<reports>", "/r/reports")
    assert rule["tools"] == ["write"]
    assert bool(re.search(pattern, json.dumps(call, separators=(",", ":")))) == refused


def test_every_lane_to_omp_keeps_claude_and_gemini_off_its_provider() -> None:
    """worker.py refuses such an id. A terminal does not, so each page of its lane says so."""
    assert "**Never a Claude or Gemini model.**" in sections(OMP)["Call a model through omp"]
    assert "never a Claude or Gemini one" in WORKER.read_text(encoding="utf-8")


def test_the_orca_check_names_the_place() -> None:
    """A session that no hook of hStack reaches runs this text to learn where it is."""
    [check] = re.findall(r"```sh\n(.*?)```", sections(WORKERS)["Check for Orca first"], re.S)
    pane = ("ORCA_TERMINAL_HANDLE", "ORCA_PANE_KEY", "ORCA_TAB_ID")
    names = (*pane, "ORCA_BOT_TOOLS_TOKEN", "ORCA_STRUCTURED_SESSION")
    for values in itertools.product(("", "canary"), repeat=len(names)):
        every = dict(zip(names, values, strict=True))
        for env in (every, {name: value for name, value in every.items() if value}):
            *in_pane, bot, chat = map(bool, values)
            place = "pane" if any(in_pane) else "bot" if bot else "chat" if chat else "none"
            found = subprocess.run(["sh", "-uc", check], env=env, capture_output=True, text=True)
            assert (found.stdout, found.stderr) == (f"{place}\n", ""), env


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
    assert f"`${plugin}:hugues-mode`" in pages[WORKERS]
