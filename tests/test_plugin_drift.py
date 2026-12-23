import argparse
import re
import tomllib
from collections.abc import Iterator, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Literal

from factory import cli, config
from factory.types import RunState

ROOT = Path(__file__).resolve().parent.parent
PLUGIN = ROOT / "plugin"

type Kind = Literal["command", "state", "config key", "spec key"]
type Schema = Mapping[str, Schema | None]


@dataclass(frozen=True, order=True)
class Finding:
    path: str
    line: int
    kind: Kind
    name: str

    def __str__(self) -> str:
        return f"{self.path}:{self.line}: unknown {self.kind} {self.name!r}"


@dataclass(frozen=True)
class _Code:
    line: int
    text: str
    lang: str | None
    in_factory_run: bool


def _subcommands(parser: argparse.ArgumentParser) -> dict[str, argparse.ArgumentParser]:
    for action in parser._actions:
        if isinstance(action, argparse._SubParsersAction):
            return dict(action.choices)
    return {}


def _schema(keys: frozenset[str], tables: Mapping[str, Schema]) -> Schema:
    return {key: tables.get(key) for key in keys}


_PARSER = cli._parser()
_TABLES: Mapping[str, tuple[frozenset[str], ...]] = {
    "drivers": (config._DRIVERS_KEYS, config._DRIVERS_OPTIONAL_KEYS),
    "budgets": (config._BUDGETS_KEYS,),
    "setup": (config._SETUP_KEYS, config._SETUP_OPTIONAL_KEYS),
    "verification": (config._VERIFICATION_KEYS, config._VERIFICATION_OPTIONAL_KEYS),
    "intake": (config._INTAKE_KEYS,),
}
_NOT_TABLES = frozenset(
    {
        "_TOP_KEYS",
        "_OPTIONAL_TOP_KEYS",
        "_HOLDOUT_KEYS",
        "_SPEC_KEYS",
        "_SPEC_LIST_KEYS",
        "TIER1_ENV_KEYS",
    }
)
_REPO_CONFIG = _schema(
    config._TOP_KEYS | config._OPTIONAL_TOP_KEYS,
    {table: dict.fromkeys(frozenset().union(*sets)) for table, sets in _TABLES.items()},
)
_HOLDOUT_MANIFEST = _schema(config._HOLDOUT_KEYS, {})
_STATES = frozenset(state.value for state in RunState)

_FENCE = re.compile(r"[ \t]*(`{3,}|~{3,})(.*)")
_HEADING = re.compile(r" {0,3}(#{1,6})[ \t]+(.*?)[ \t#]*")
_SPAN = re.compile(r"(?<!`)(`+)(?!`)(.+?)(?<!`)\1(?!`)", re.DOTALL)
_HSTACK = re.compile(r"(?<![\w@./-])hstack(?=[ \t])")
_SHELL_STOP = re.compile(r"[;|&)#\n\"',]")
_WORD = re.compile(r"[a-z][a-z0-9-]*")
_COMMENT = re.compile(r"(?:^|\s)#")
_STATE_SHAPE = re.compile(
    r"(?<![A-Za-z0-9_])"
    r"(?:(?:BLOCKED|FAILED)_[A-Z0-9_]*[A-Z0-9]|[A-Z][A-Z0-9_]*_(?:CHECKING|REVIEWING))"
    r"(?![A-Za-z0-9_])"
)
_SPEC_LANGS = frozenset({"yaml", "yml", "md", "markdown", "text", "txt", ""})
_TOP_LEVEL_KEY = re.compile(r"([^\s:#-][^\s:]*):(?:[ \t].*)?")


def _spans(lines: list[str], first: int) -> list[_Code]:
    text = "\n".join(lines)
    return [
        _Code(first + text.count("\n", 0, span.start(2)), span[2], None, False)
        for span in _SPAN.finditer(text)
    ]


def _regions(text: str) -> list[_Code]:
    regions: list[_Code] = []
    headings: list[tuple[int, str]] = []
    paragraph: list[str] = []
    paragraph_line = 0
    fence: str | None = None
    lang = ""
    body: list[str] = []
    body_line = 0
    under = False
    for number, line in enumerate(text.splitlines(), 1):
        if fence is not None:
            close = _FENCE.fullmatch(line)
            if (
                close
                and close[1][0] == fence[0]
                and len(close[1]) >= len(fence)
                and not close[2].strip()
            ):
                regions.append(_Code(body_line, "\n".join(body), lang, under))
                fence = None
                continue
            body.append(line)
            continue
        opened = _FENCE.fullmatch(line)
        if opened and not (opened[1][0] == "`" and "`" in opened[2]):
            regions += _spans(paragraph, paragraph_line)
            paragraph = []
            fence, lang = opened[1], (opened[2].split() or [""])[0].lower()
            body, body_line = [], number + 1
            under = any("factory run" in title.casefold() for _, title in headings)
            continue
        heading = _HEADING.fullmatch(line)
        if heading or not line.strip():
            regions += _spans(paragraph, paragraph_line)
            paragraph = []
        if heading:
            level = len(heading[1])
            headings = [(depth, title) for depth, title in headings if depth < level]
            headings.append((level, heading[2]))
            regions += _spans([line], number)
        elif line.strip():
            if not paragraph:
                paragraph_line = number
            paragraph.append(line)
    if fence is not None:
        regions.append(_Code(body_line, "\n".join(body), lang, under))
    return regions + _spans(paragraph, paragraph_line)


def _commands(code: str) -> Iterator[tuple[int, str]]:
    for match in _HSTACK.finditer(code):
        line = code.count("\n", 0, match.start())
        if _COMMENT.search(code[code.rfind("\n", 0, match.start()) + 1 : match.start()]):
            continue
        words = iter(_SHELL_STOP.split(code[match.end() :], maxsplit=1)[0].split())
        path = ["hstack"]
        parser = _PARSER
        for word in words:
            if word.startswith("--"):
                flag, equals, _ = word.partition("=")
                action = parser._option_string_actions.get(flag)
                if action is None:
                    if len(path) > 1:
                        yield line, " ".join([*path, flag])
                    break
                if action.nargs != 0 and not equals:
                    next(words, None)
                continue
            choices = _subcommands(parser)
            if not choices:
                continue
            if not _WORD.fullmatch(word):
                break
            path.append(word)
            if word not in choices:
                yield line, " ".join(path)
                break
            parser = choices[word]


def _unknown(data: Mapping[str, object], schema: Schema, prefix: str = "") -> list[str]:
    found: list[str] = []
    for key, value in data.items():
        if key not in schema:
            found.append(prefix + key)
        elif (table := schema[key]) is not None and isinstance(value, dict):
            found += _unknown(value, table, f"{prefix}{key}.")
    return found


def _config_keys(block: str) -> list[str]:
    try:
        data = tomllib.loads(block)
    except tomllib.TOMLDecodeError as exc:
        return [f"invalid TOML: {exc}"]
    return min((_unknown(data, schema) for schema in (_REPO_CONFIG, _HOLDOUT_MANIFEST)), key=len)


def _spec_keys(block: str, lang: str) -> Iterator[tuple[int, str]]:
    lines = block.split("\n")
    if lines[0].strip() == "---":
        end = next((i for i, line in enumerate(lines[1:], 1) if line.strip() == "---"), None)
        frontmatter = range(1, len(lines) if end is None else end)
    elif lang in {"yaml", "yml"}:
        frontmatter = range(len(lines))
    else:
        return
    for index in frontmatter:
        key = _TOP_LEVEL_KEY.fullmatch(lines[index])
        if key and key[1] not in config._SPEC_KEYS:
            yield index, key[1]


def scan(text: str, path: str) -> list[Finding]:
    findings: list[Finding] = []
    for region in _regions(text):
        for offset, command in _commands(region.text):
            findings.append(Finding(path, region.line + offset, "command", command))
        if region.lang == "toml" and region.in_factory_run:
            for key in _config_keys(region.text):
                findings.append(Finding(path, region.line - 1, "config key", key))
        if region.lang in _SPEC_LANGS and region.in_factory_run:
            for offset, key in _spec_keys(region.text, region.lang):
                findings.append(Finding(path, region.line + offset, "spec key", key))
    for state in _STATE_SHAPE.finditer(text):
        if state[0] not in _STATES:
            line = text.count("\n", 0, state.start()) + 1
            findings.append(Finding(path, line, "state", state[0]))
    return sorted(findings)


def test_restored_plugin_names_only_real_commands_states_and_keys() -> None:
    pages = sorted(PLUGIN.rglob("*.md"))
    assert any(page.name == "SKILL.md" for page in pages)
    findings = [
        finding
        for page in pages
        for finding in scan(page.read_text(encoding="utf-8"), page.relative_to(ROOT).as_posix())
    ]
    assert not findings, "\n".join(map(str, findings))


FIXTURE = """\
# Notes

Start with `hstack run spec.md`, then `hstack frobnicate --all`.
Issues enter through `hstack ingest gh demo 7`, never `hstack ingest jira 7`.
In prose, hstack frobnicate is not a command.
Install `claude plugin install hstack@hstack`, keep `.hstack/models.md`, add
`hugues-vnsgn/hstack`, run `setup-hstack default`. hStack frobnicate is prose.
Install with `uv tool install hstack --from .`, then `hstack statsu, hstack resume`.
A run can stop at BLOCKED_DIFF_GATE, FAILED_WORKER or BLOCKED_NOPE.
Any BLOCKED_* state needs triage, and TIER1_CHECKING is not one of them.

```bash
hstack status && hstack resume r-1; ls
hstack merge r-1 --sha abc | tee out.txt
hstack publish r-1 --shaa abc
hstack --home /tmp/h frobnicate
hstack --home=/tmp/h overide-verifier r-1
out=$(hstack frobnicat)
echo "next: hstack doctr"
bash -c 'hstack resum'
# hstack prints the run id
```

```toml
[package]
name = "demo"
```

```markdown
---
id: wi-0
outside_heading: true
---
```

## Then `hstack frobnicate-all`

## Factory run

```toml
nope_key = 1
repo_id = "demo"

[budgets]
max_fix_rounds = 2

[setup.env]
GRADLE_USER_HOME = "{home}/.gradle"
```

```toml
files = ["tests/hidden/test_empty.py"]
commands = [["python3", "-m", "pytest"]]
```

```toml
[package]
name = "demo"
```

```markdown
---
id: wi-1
repo: demo
title: Reject empty input
holdouts: [hidden]
nope_spec: yes
---

The body is not frontmatter: nope_body: still fine.
```

```text
---
id: wi-2
nope_text: yes
---
```

```
---
id: wi-3
nope_bare: yes
---
```

```txt
nope_plain: not frontmatter without a leading rule
```
"""


def _line_of(text: str, needle: str, nth: int = 0) -> int:
    return [number for number, line in enumerate(text.splitlines(), 1) if needle in line][nth]


def test_fake_command_flag_state_and_key_are_each_reported() -> None:
    findings = [(f.line, f.kind, f.name) for f in scan(FIXTURE, "fixture.md")]
    assert findings == sorted(
        [
            (_line_of(FIXTURE, "frobnicate --all"), "command", "hstack frobnicate"),
            (_line_of(FIXTURE, "ingest jira"), "command", "hstack ingest jira"),
            (_line_of(FIXTURE, "statsu,"), "command", "hstack statsu"),
            (_line_of(FIXTURE, "BLOCKED_NOPE"), "state", "BLOCKED_NOPE"),
            (_line_of(FIXTURE, "--shaa"), "command", "hstack publish --shaa"),
            (_line_of(FIXTURE, "--home /tmp/h"), "command", "hstack frobnicate"),
            (_line_of(FIXTURE, "--home=/tmp/h"), "command", "hstack overide-verifier"),
            (_line_of(FIXTURE, "out=$("), "command", "hstack frobnicat"),
            (_line_of(FIXTURE, "doctr"), "command", "hstack doctr"),
            (_line_of(FIXTURE, "resum'"), "command", "hstack resum"),
            (_line_of(FIXTURE, "## Then"), "command", "hstack frobnicate-all"),
            (_line_of(FIXTURE, "nope_key") - 1, "config key", "nope_key"),
            (_line_of(FIXTURE, "[package]", 1) - 1, "config key", "package"),
            (_line_of(FIXTURE, "nope_spec"), "spec key", "nope_spec"),
            (_line_of(FIXTURE, "nope_text"), "spec key", "nope_text"),
            (_line_of(FIXTURE, "nope_bare"), "spec key", "nope_bare"),
        ]
    )


def test_a_misspelt_table_key_and_broken_toml_are_reported() -> None:
    text = "## Factory run\n\n```toml\n[budgets]\nmax_turns = 3\n```\n\n"
    text += "```toml\nrepo_id = <id>\n```\n"
    findings = scan(text, "t.md")
    assert [(finding.line, finding.kind) for finding in findings] == [
        (3, "config key"),
        (8, "config key"),
    ]
    assert findings[0].name == "budgets.max_turns"
    assert findings[1].name.startswith("invalid TOML")


def test_every_config_key_set_is_wired_as_a_table_or_named_as_not_one() -> None:
    wired = [keys for sets in _TABLES.values() for keys in sets]
    unwired = {
        name
        for name, keys in vars(config).items()
        if name.endswith("_KEYS") and not any(keys is table for table in wired)
    }
    assert unwired == _NOT_TABLES
