"""scripts/release.py makes a draft public only if it is the one that was built and tested."""

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

from scripts.release import checksums

ROOT = Path(__file__).resolve().parents[1]
COMMIT = "a" * 40
OTHER = "b" * 40

GH = """#!/bin/sh
echo "gh $*" >> "$FAKE/calls"
case "$2" in
  view) cat "$FAKE/release.json" ;;
  list) cat "$FAKE/releases.json" ;;
  download) cp "$FAKE/assets/"* "$7" ;;
  edit) cp "$FAKE/tag-after" "$FAKE/tag" ;;
esac
"""
GIT = """#!/bin/sh
[ "$1" = ls-remote ] || exit 9
[ ! -f "$FAKE/tag" ] || cat "$FAKE/tag"
"""


class GitHub:
    """GitHub with one draft, as gh and git show it."""

    def __init__(self, folder: Path) -> None:
        self.folder = folder
        self.assets = folder / "assets"
        self.assets.mkdir()
        (self.assets / "hstack-9.9.9.tar.gz").write_bytes(b"the program")
        (self.assets / "SHA256SUMS").write_text(checksums(self.assets), encoding="utf-8")
        self.release(is_draft=True)
        self.tag("tag-after", COMMIT)
        tools = folder / "bin"
        tools.mkdir()
        for name, text in (("gh", GH), ("git", GIT)):
            (tools / name).write_text(text, encoding="utf-8")
            (tools / name).chmod(0o755)

    def release(self, *, is_draft: bool) -> None:
        text = json.dumps({"isDraft": is_draft, "targetCommitish": COMMIT})
        (self.folder / "release.json").write_text(text, encoding="utf-8")
        text = json.dumps([{"tagName": "v9.9.9", "isDraft": is_draft}])
        (self.folder / "releases.json").write_text(text, encoding="utf-8")

    def tag(self, file: str, commit: str) -> None:
        (self.folder / file).write_text(f"{commit}\trefs/tags/v9.9.9\n", encoding="utf-8")

    def publish(self) -> tuple[int, str, bool]:
        """The exit code, what it says, and whether the release is public now."""
        return self.step("publish")

    def step(self, name: str) -> tuple[int, str, bool]:
        path = f"{self.folder / 'bin'}{os.pathsep}{os.environ['PATH']}"
        done = subprocess.run(
            [sys.executable, ROOT / "scripts/release.py", name, "9.9.9"],
            env={**os.environ, "PATH": path, "FAKE": str(self.folder)},
            capture_output=True,
            text=True,
        )
        calls = self.folder / "calls"
        edited = calls.exists() and "release edit" in calls.read_text(encoding="utf-8")
        return done.returncode, done.stdout + done.stderr, edited


@pytest.fixture
def github(tmp_path: Path) -> GitHub:
    return GitHub(tmp_path)


@pytest.mark.parametrize(
    ("is_draft", "reason"), [(True, "Delete it on GitHub first"), (False, "is public already")]
)
def test_a_second_draft_for_one_version_is_refused(
    github: GitHub, is_draft: bool, reason: str
) -> None:
    github.release(is_draft=is_draft)
    code, said, _ = github.step("draft")
    assert code == 1
    assert reason in said
    assert "release create" not in (github.folder / "calls").read_text(encoding="utf-8")


def test_a_checked_draft_becomes_public_on_its_commit(github: GitHub) -> None:
    code, said, is_public = github.publish()
    assert (code, is_public) == (0, True)
    assert f"Released v9.9.9 at {COMMIT}" in said


def test_a_draft_whose_file_changed_stays_a_draft(github: GitHub) -> None:
    (github.assets / "hstack-9.9.9.tar.gz").write_bytes(b"another program")
    code, said, is_public = github.publish()
    assert (code, is_public) == (1, False)
    assert "does not match" in said


def test_a_draft_with_a_file_that_nobody_tested_stays_a_draft(github: GitHub) -> None:
    (github.assets / "extra.tar.gz").write_bytes(b"extra")
    assert github.publish()[::2] == (1, False)


def test_a_version_whose_tag_is_there_is_refused(github: GitHub) -> None:
    github.tag("tag", OTHER)
    code, said, is_public = github.publish()
    assert (code, is_public) == (1, False)
    assert "is public already" in said


def test_a_release_that_is_no_draft_is_refused(github: GitHub) -> None:
    github.release(is_draft=False)
    code, said, is_public = github.publish()
    assert (code, is_public) == (1, False)
    assert "is no draft" in said


def test_a_tag_on_another_commit_is_told(github: GitHub) -> None:
    github.tag("tag-after", OTHER)
    code, said, _ = github.publish()
    assert code == 1
    assert "not on" in said
