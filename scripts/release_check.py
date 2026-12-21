"""Check that one hStack release line is ready to tag, then print what the workflow publishes.

On success it prints tag, title, notes and latest as key=value lines for $GITHUB_OUTPUT.
On failure it prints each problem to stderr and exits 1.
"""

import argparse
import json
import re
import subprocess
import sys
import tomllib
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Literal

ROOT = Path(__file__).resolve().parents[1]

TagExists = Callable[[str], bool]
LineName = Literal["skills", "factory"]
FailureKind = Literal["format", "version", "notes", "tag"]


@dataclass(frozen=True)
class Field:
    path: str
    keys: tuple[str | int, ...]

    @property
    def label(self) -> str:
        return f"{self.path} {'.'.join(str(key) for key in self.keys)}"


@dataclass(frozen=True)
class Line:
    fields: tuple[Field, ...]
    version_pattern: str
    notes: str
    tag_prefix: str
    title: str
    latest: Literal["auto", "false"]
    pep440_prereleases: bool


@dataclass(frozen=True)
class Failure:
    kind: FailureKind
    subject: str
    detail: str


_MARKETPLACE_FIELDS = tuple(
    Field(path, keys)
    for path in (".claude-plugin/marketplace.json", ".cursor-plugin/marketplace.json")
    for keys in (("metadata", "version"), ("plugins", 0, "version"))
)

LINES: dict[LineName, Line] = {
    "skills": Line(
        fields=(
            *_MARKETPLACE_FIELDS,
            Field("plugin/.claude-plugin/plugin.json", ("version",)),
            Field("plugin/.cursor-plugin/plugin.json", ("version",)),
            Field("plugin/.antigravity-plugin/plugin.json", ("version",)),
        ),
        version_pattern=r"[0-9]+\.[0-9]+\.[0-9]+",
        notes="docs/RELEASE-{version}.md",
        tag_prefix="v",
        title="hStack Skills v{version}",
        latest="false",
        pep440_prereleases=False,
    ),
    "factory": Line(
        fields=(Field("pyproject.toml", ("project", "version")),),
        version_pattern=r"[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?",
        notes="docs/RELEASE-factory-{version}.md",
        tag_prefix="factory-v",
        title="hStack AI Software Factory v{version}",
        latest="auto",
        pep440_prereleases=True,
    ),
}

_PRERELEASE = re.compile(r"([0-9]+\.[0-9]+\.[0-9]+)-(alpha|beta|rc)\.([0-9]+)")
_PEP440_SUFFIX = {"alpha": "a", "beta": "b", "rc": "rc"}


def _accepted(line: Line, version: str) -> set[str]:
    accepted = {version}
    match = _PRERELEASE.fullmatch(version)
    if line.pep440_prereleases and match is not None:
        base, pre, number = match.groups()
        accepted.add(f"{base}{_PEP440_SUFFIX[pre]}{number}")
    return accepted


def _read(root: Path, field: Field) -> object:
    path = root / field.path
    try:
        text = path.read_text(encoding="utf-8")
        node: Any = tomllib.loads(text) if path.suffix == ".toml" else json.loads(text)
        for key in field.keys:
            node = node[key]
    except (OSError, ValueError, LookupError, TypeError):
        return None
    return node


def check(line_name: LineName, version: str, root: Path, tag_exists: TagExists) -> list[Failure]:
    line = LINES[line_name]
    if re.fullmatch(line.version_pattern, version) is None:
        return [Failure("format", version, f"not a {line_name} version")]
    failures: list[Failure] = []
    accepted = _accepted(line, version)
    for field in line.fields:
        actual = _read(root, field)
        if not isinstance(actual, str) or actual not in accepted:
            failures.append(Failure("version", field.label, f"is {actual!r}, expected {version!r}"))
    notes = root / line.notes.format(version=version)
    if not notes.is_file() or notes.stat().st_size == 0:
        failures.append(Failure("notes", line.notes.format(version=version), "missing or empty"))
    tag = line.tag_prefix + version
    if tag_exists(tag):
        failures.append(Failure("tag", tag, "already exists"))
    return failures


def release(line_name: LineName, version: str) -> dict[str, str]:
    line = LINES[line_name]
    return {
        "tag": line.tag_prefix + version,
        "title": line.title.format(version=version),
        "notes": line.notes.format(version=version),
        "latest": line.latest,
    }


def tags_on_origin(root: Path) -> TagExists:
    def exists(tag: str) -> bool:
        result = subprocess.run(
            ["git", "ls-remote", "--exit-code", "--tags", "origin", f"refs/tags/{tag}"],
            cwd=root,
            capture_output=True,
            text=True,
        )
        if result.returncode in (0, 2):
            return result.returncode == 0
        raise RuntimeError(f"git ls-remote failed: {result.stderr.strip()}")

    return exists


def main(argv: list[str] | None = None, root: Path = ROOT) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("line", choices=list(LINES))
    parser.add_argument("version")
    parser.add_argument(
        "--tags-from-git",
        action="store_true",
        required=True,
        help="look up existing tags on origin with git ls-remote",
    )
    args = parser.parse_args(argv)
    try:
        failures = check(args.line, args.version, root, tags_on_origin(root))
    except RuntimeError as exc:
        print(exc, file=sys.stderr)
        return 1
    for failure in failures:
        print(f"{failure.kind}: {failure.subject} {failure.detail}", file=sys.stderr)
    if failures:
        return 1
    for key, value in release(args.line, args.version).items():
        print(f"{key}={value}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
