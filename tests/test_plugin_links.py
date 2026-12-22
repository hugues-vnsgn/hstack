import os
import re
from collections.abc import Iterator
from pathlib import Path
from urllib.parse import unquote, urlsplit

import pytest

PLUGIN = Path(__file__).resolve().parent.parent / "plugin"
_GENERATED = {"node_modules", "__pycache__"}

_FENCE = re.compile(r"^[ \t]*(`{3,}|~{3,}).*?(?:^[ \t]*\1[`~]*[ \t]*$|\Z)", re.M | re.S)
_SPAN = re.compile(r"(?<!`)(`+)(?!`)(?:(?!\n[ \t]*\n).)+?(?<!`)\1(?!`)", re.S)
_INLINE = re.compile(r"\]\(\s*(<[^>\n]+>|[^\s)]+)(?:\s+[\"'(][^)]*)?\)")
_DEFINITION = re.compile(r"^ {0,3}\[[^\]\n]+\]:\s*(\S+)", re.M)
_HEADING = re.compile(r"^ {0,3}#{1,6}[ \t]+(.+?)[ \t#]*$", re.M)
# A path under the plugin as prose and scripts write it: `<plugin>/skills/x`, `adapters/x`,
# `${CLAUDE_PLUGIN_ROOT}/adapters/x` or `../../adapters/x`.
_PATH = re.compile(r"(<plugin>/|(?=adapters/))([\w./*<>{}-]+)")
_BEFORE = re.compile(r"[^\s\"'`()|,=]*$")


def _blank(match: re.Match[str]) -> str:
    return re.sub(r"[^\n]", " ", match[0])


def _anchors(text: str) -> set[str]:
    anchors: set[str] = set()
    counts: dict[str, int] = {}
    for title in _HEADING.findall(_FENCE.sub(_blank, text)):
        title = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", title)
        slug = re.sub(r"[^\w\- ]", "", title.lower()).replace(" ", "-")
        count = counts.get(slug, 0)
        counts[slug] = count + 1
        anchors.add(f"{slug}-{count}" if count else slug)
    return anchors


def _files(root: Path) -> dict[str, str]:
    """The text of each file by its path under root. A binary file has empty text."""
    files: dict[str, str] = {}
    for path in sorted(root.rglob("*")):
        relative = path.relative_to(root)
        if path.is_file() and not _GENERATED & set(relative.parts):
            files[relative.as_posix()] = path.read_text(encoding="utf-8", errors="ignore")
    return files


def _links(text: str) -> Iterator[tuple[int, str]]:
    text = _SPAN.sub(_blank, _FENCE.sub(_blank, text))
    for pattern in (_INLINE, _DEFINITION):
        for match in pattern.finditer(text):
            yield match.start(), match[1].strip("<>")


def _before(text: str, end: int) -> str:
    found = _BEFORE.search(text[max(0, end - 200) : end])
    return found[0] if found else ""


def _paths(text: str) -> Iterator[tuple[int, str, bool]]:
    """Each written path, and whether it is relative to the file that holds it."""
    for match in _PATH.finditer(text):
        before = "" if match[1] else _before(text, match.start())
        if before and not before.endswith("/"):
            continue
        path = match[2].rstrip(".")
        if template := re.search(r"[*<>{}]", path):
            path = path[: path.rfind("/", 0, template.start()) + 1]
        relative = before.startswith("..")
        yield match.start(), (before if relative else "") + path, relative


def broken(root: Path) -> list[str]:
    """Each relative link, anchor and plugin path in root that names nothing in root.

    Targets are compared with the listed names, so a wrong letter case fails on every system.
    """
    files = _files(root)
    names = set(files) | {
        parent.as_posix() for name in files for parent in Path(name).parents if parent.name
    }
    found: list[str] = []

    def report(name: str, offset: int, target: str) -> None:
        found.append(f"{name}:{files[name].count(chr(10), 0, offset) + 1}: {target}")

    for name, text in files.items():
        folder = os.path.dirname(name)
        for offset, link in _links(text) if name.endswith(".md") else ():
            url = urlsplit(link)
            if url.scheme or url.netloc:
                continue
            target = os.path.normpath(os.path.join(folder, unquote(url.path))) if url.path else name
            missing_anchor = url.fragment and unquote(url.fragment) not in _anchors(
                files.get(target, "")
            )
            if target not in names or missing_anchor:
                report(name, offset, link)
        for offset, path, relative in _paths(text):
            if _GENERATED & set(path.split("/")):
                continue
            if os.path.normpath(os.path.join(folder if relative else "", path)) not in names:
                report(name, offset, path)
    return list(dict.fromkeys(found))


def test_every_link_anchor_and_plugin_path_in_the_plugin_resolves() -> None:
    assert (PLUGIN / "adapters/host.md").is_file()
    assert broken(PLUGIN) == []


PAGE = """\
# The page

[ok](../adapters/host.md) [ok](../adapters/host.md#two-words-1) [ok](#the-page) [ok][ref]
[web](https://example.com/adapters.md#x) `[code](nowhere.md)`
Run `python3 "<plugin>/adapters/run.py" --all`, read `../adapters/host.md` or `adapters/*.md`.

```md
[example](nowhere.md)
```

[ref]: <../adapters/host.md#two-words>
"""


@pytest.mark.parametrize(
    ("line", "target"),
    [
        ("[a](gone.md)", "gone.md"),
        ("[a](../adapters/Host.md)", "../adapters/Host.md"),
        ("[a](../adapters/host.md#gone)", "../adapters/host.md#gone"),
        ("[a](#gone)", "#gone"),
        ("stray ` tick\n\n[a](gone.md) `", "gone.md"),
        ("[a](gone.md) `code` and `[b](example.md)`", "gone.md"),
        ("[a](../../outside.md)", "../../outside.md"),
        ("[gone]: gone.md", "gone.md"),
        ('Run `python3 "<plugin>/skills/gone.py"`.', "skills/gone.py"),
        ("```sh\npython3 <root>/adapters/gone.py\n```", "adapters/gone.py"),
        ("Read `../../adapters/host.md`.", "../../adapters/host.md"),
        ("Read `adapters/gone/*.md`.", "adapters/gone/"),
    ],
)
def test_a_broken_reference_is_reported_and_a_good_page_is_not(
    line: str, target: str, tmp_path: Path
) -> None:
    root = tmp_path / "plugin"
    (tmp_path / "outside.md").touch()
    for name, text in {
        "adapters/host.md": "# Two `words`\n\n# Two words\n",
        "adapters/run.py": 'HOST = ROOT / "adapters/host.md"\n',
        "skills/page.md": PAGE,
    }.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text)
    assert broken(root) == []
    (root / "skills/page.md").write_text(PAGE + "\n" + line + "\n")
    line_number = PAGE.count("\n") + 2 + line.count("\n", 0, line.index(target))
    assert broken(root) == [f"skills/page.md:{line_number}: {target}"]


def test_a_path_in_a_script_is_checked(tmp_path: Path) -> None:
    (tmp_path / "hook.sh").write_text('page="${PLUGIN_ROOT}/adapters/hosts/gone.md"\n')
    assert broken(tmp_path) == ["hook.sh:1: adapters/hosts/gone.md"]


def test_a_skill_names_only_agents_that_the_plugin_ships() -> None:
    """A host starts an agent by its registered name, so a skill must not use a nickname."""
    shipped = {path.stem for path in (PLUGIN / "agents").glob("*.md")}
    named = {
        (path.relative_to(PLUGIN).as_posix(), name)
        for path in (PLUGIN / "skills").rglob("*.md")
        for name in re.findall(r'subagent_type: "([^"]+)"', path.read_text(encoding="utf-8"))
    }
    assert named
    assert {(page, name) for page, name in named if name not in shipped} == set()
