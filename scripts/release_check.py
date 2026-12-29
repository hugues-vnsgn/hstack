"""Check that one hStack release is ready to tag, then print what scripts/release.py publishes.

On success it prints tag, title and notes as key=value lines, which scripts/release.py reads.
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
FailureKind = Literal["format", "version", "notes", "tag"]
_MISSING: object = object()
_VERSION = re.compile(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)")
_NOTES = "docs/RELEASE-{version}.md"
_LOCK_PACKAGES = ("hstack-factory", "factory-scenarios")


@dataclass(frozen=True)
class Field:
    path: str
    keys: tuple[str | int, ...]

    @property
    def label(self) -> str:
        return f"{self.path} {'.'.join(str(key) for key in self.keys)}"


@dataclass(frozen=True)
class Failure:
    kind: FailureKind
    subject: str
    detail: str


_FIELDS = (
    Field(".claude-plugin/marketplace.json", ("metadata", "version")),
    Field(".claude-plugin/marketplace.json", ("plugins", 0, "version")),
    Field(".cursor-plugin/marketplace.json", ("metadata", "version")),
    Field("plugin/.claude-plugin/plugin.json", ("version",)),
    Field("plugin/.cursor-plugin/plugin.json", ("version",)),
    Field("plugin/.antigravity-plugin/plugin.json", ("version",)),
    Field("Cargo.toml", ("workspace", "package", "version")),
)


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


def _read_lock(root: Path, package: str) -> object:
    try:
        data = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))
        packages = data["package"]
    except (OSError, ValueError, LookupError, TypeError):
        return _MISSING
    if isinstance(packages, list):
        for item in packages:
            if isinstance(item, dict) and item.get("name") == package:
                return item.get("version", _MISSING)
    return _MISSING


def check(version: str, root: Path, tag_exists: TagExists) -> list[Failure]:
    if _VERSION.fullmatch(version) is None:
        return [Failure("format", version, "not X.Y.Z")]
    failures: list[Failure] = []
    for field in _FIELDS:
        actual = _read(root, field)
        if not isinstance(actual, str) or actual != version:
            failures.append(Failure("version", field.label, f"is {actual!r}, expected {version!r}"))
    for package in _LOCK_PACKAGES:
        label = f"Cargo.lock {package} version"
        actual = _read_lock(root, package)
        if actual is _MISSING:
            failures.append(Failure("version", label, f"is missing, expected {version!r}"))
        elif not isinstance(actual, str) or actual != version:
            failures.append(Failure("version", label, f"is {actual!r}, expected {version!r}"))
    notes_name = _NOTES.format(version=version)
    notes = root / notes_name
    if not notes.is_file() or notes.stat().st_size == 0:
        failures.append(Failure("notes", notes_name, "missing or empty"))
    elif b"TODO(lead)" in notes.read_bytes():
        failures.append(Failure("notes", notes_name, "contains TODO(lead)"))
    tag = f"v{version}"
    if tag_exists(tag):
        failures.append(Failure("tag", tag, "already exists"))
    return failures


def release(version: str) -> dict[str, str]:
    return {
        "tag": f"v{version}",
        "title": f"hStack {version}",
        "notes": _NOTES.format(version=version),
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
    parser.add_argument("version")
    parser.add_argument(
        "--tags-from-git",
        action="store_true",
        required=True,
        help="look up existing tags on origin with git ls-remote",
    )
    args = parser.parse_args(argv)
    try:
        failures = check(args.version, root, tags_on_origin(root))
    except RuntimeError as exc:
        print(exc, file=sys.stderr)
        return 1
    for failure in failures:
        print(f"{failure.kind}: {failure.subject} {failure.detail}", file=sys.stderr)
    if failures:
        return 1
    for key, value in release(args.version).items():
        print(f"{key}={value}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
