"""scripts/release.py makes a draft public only if it is the one that was built and tested."""

import hashlib
import io
import json
import os
import struct
import subprocess
import sys
import tarfile
import zipfile
from pathlib import Path
from typing import Any

import pytest

from scripts.release import Stop, checksums, run, take_linux_files

ROOT = Path(__file__).resolve().parents[1]
COMMIT = "a" * 40
OTHER = "b" * 40
X64, ARM64 = "x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"
MAC = "aarch64-apple-darwin"
PROCESSORS = {X64: 62, ARM64: 183}

GH = r"""#!/bin/sh
echo "gh $*" >> "$FAKE/calls"
case "$2" in
  */runs\?*per_page=100*) cat "$FAKE/runs.json" ;;
  */artifacts\?*) cat "$FAKE/artifacts.json" ;;
  */artifacts/*/zip) name=${2%/zip}; cat "$FAKE/${name##*/}.zip" ;;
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
        for target in (MAC, X64, ARM64):
            (self.assets / f"hstack-9.9.9-{target}.tar.gz").write_bytes(target.encode())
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


@pytest.mark.parametrize("target", [MAC, X64, ARM64])
def test_a_draft_whose_file_changed_stays_a_draft(github: GitHub, target: str) -> None:
    (github.assets / f"hstack-9.9.9-{target}.tar.gz").write_bytes(b"another program")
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


def program(
    target: str,
    *,
    says: str = "9.9.9",
    loader: bool = False,
    more: bytes = b"",
    kind: int = 2,
    table: tuple[int, int] = (64, 56),
) -> bytes:
    """The head of a Linux program with one segment, and the text that names its version.

    `table` is where the list of segments begins, and the size of one entry.
    """
    head = b"\x7fELF\x02\x01\x01".ljust(16, b"\0")
    fields = (kind, PROCESSORS[target], 1, 0x400000, table[0], 0, 0, 64, table[1], 1, 0, 0, 0)
    segment = struct.pack("<II6Q", 3 if loader else 1, 5, 0, 0, 0, 0, 0, 0)
    text = f"These rules come from hStack {says}. The project's".encode()
    return head + struct.pack("<HHIQQQIHHHHHH", *fields) + segment + text + more


def archive(
    content: bytes, *, names: tuple[str, ...] = ("LICENSE", "hstack"), link: str = ""
) -> bytes:
    """A packed release file."""
    packed = io.BytesIO()
    with tarfile.open(fileobj=packed, mode="w:gz") as tar:
        for name in (*names, "THIRD-PARTY-LICENSES.txt"):
            entry = tarfile.TarInfo(name)
            entry.mode = 0o755
            if name == link:
                entry.type, entry.linkname = tarfile.SYMTYPE, "/bin/sh"
                tar.addfile(entry)
            else:
                data = content if name == "hstack" else b"a license"
                entry.size = len(data)
                tar.addfile(entry, io.BytesIO(data))
    return packed.getvalue()


class Linux:
    """GitHub with one run of the Linux workflow and the artifacts of that run."""

    def __init__(self, github: GitHub, dist: Path) -> None:
        self.folder, self.dist = github.folder, dist
        self.run: dict[str, Any] = {
            "id": 7,
            "status": "completed",
            "conclusion": "success",
            "event": "push",
            "head_branch": "main",
            "head_sha": COMMIT,
            "head_repository": {"full_name": "hugues-vnsgn/hstack"},
            "repository": {"full_name": "hugues-vnsgn/hstack"},
            "path": ".github/workflows/linux.yml",
            "html_url": "https://github.com/run/7",
        }
        self.runs(self.run)
        self.artifacts: dict[str, dict[str, Any]] = {}
        for number, target in enumerate(PROCESSORS, start=1):
            self.artifacts[target] = {
                "id": number,
                "name": f"hstack-{target}-{COMMIT}",
                "expired": False,
            }
            self.upload(target, archive(program(target)))

    def runs(self, *runs: dict[str, Any]) -> None:
        text = json.dumps({"workflow_runs": runs})
        (self.folder / "runs.json").write_text(text, encoding="utf-8")

    def upload(self, target: str, packed: bytes, *, extra: str = "", sums_of: bytes = b"") -> None:
        name = f"hstack-9.9.9-{target}.tar.gz"
        sums = f"{hashlib.sha256(sums_of or packed).hexdigest()}  {name}\n"
        content = io.BytesIO()
        with zipfile.ZipFile(content, "w") as artifact:
            artifact.writestr(name, packed)
            artifact.writestr("SHA256SUMS", sums)
            if extra:
                artifact.writestr(extra, "planted")
        self.keep(target, content.getvalue())

    def keep(self, target: str, content: bytes) -> None:
        entry = self.artifacts[target]
        (self.folder / f"{entry['id']}.zip").write_bytes(content)
        entry["digest"] = f"sha256:{hashlib.sha256(content).hexdigest()}"
        self.list_artifacts()

    def list_artifacts(self) -> None:
        text = json.dumps({"artifacts": list(self.artifacts.values())})
        (self.folder / "artifacts.json").write_text(text, encoding="utf-8")

    def refused(self) -> str:
        """Why the files are refused. Then no file of GitHub is in the release."""
        with pytest.raises(Stop) as stop:
            take_linux_files(COMMIT, "9.9.9", self.dist)
        assert not list(self.dist.iterdir())
        return str(stop.value)


@pytest.fixture
def linux(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Linux:
    for name in ("github", "release", "release/dist"):
        (tmp_path / name).mkdir()
    fake = GitHub(tmp_path / "github")
    monkeypatch.setenv("PATH", f"{fake.folder / 'bin'}{os.pathsep}{os.environ['PATH']}")
    monkeypatch.setenv("FAKE", str(fake.folder))
    return Linux(fake, tmp_path / "release/dist")


def test_the_linux_files_come_from_the_run_of_the_commit(linux: Linux) -> None:
    linux.runs({**linux.run, "id": 9, "head_sha": OTHER}, linux.run)
    built = {target: archive(program(target)) for target in PROCESSORS}
    for target, packed in built.items():
        linux.upload(target, packed)
    take_linux_files(COMMIT, "9.9.9", linux.dist)
    found = {file.name: file.read_bytes() for file in linux.dist.iterdir()}
    assert found == {f"hstack-9.9.9-{target}.tar.gz": built[target] for target in PROCESSORS}


@pytest.mark.parametrize(
    ("change", "reason"),
    [
        ({"status": "in_progress", "conclusion": None}, "still going"),
        ({"conclusion": "failure"}, "ended with failure"),
        ({"conclusion": "cancelled"}, "ended with cancelled"),
        ({"event": "pull_request"}, "no run"),
        ({"event": "workflow_dispatch"}, "no run"),
        ({"head_branch": "feat/a"}, "no run"),
        ({"head_sha": OTHER}, "no run"),
        ({"head_repository": {"full_name": "somebody/hstack"}}, "no run"),
        ({"head_repository": None}, "no run"),
        ({"repository": {"full_name": "somebody/hstack"}}, "no run"),
        ({"repository": None}, "no run"),
        ({"path": ".github/workflows/macos.yml"}, "no run"),
    ],
)
def test_no_other_run_gives_linux_files(linux: Linux, change: dict[str, Any], reason: str) -> None:
    linux.runs({**linux.run, **change})
    assert reason in linux.refused()
    assert "zip" not in (linux.folder / "calls").read_text(encoding="utf-8")


def test_a_program_that_can_be_loaded_anywhere_is_a_program_too(linux: Linux) -> None:
    linux.upload(X64, archive(program(X64, kind=3)))
    take_linux_files(COMMIT, "9.9.9", linux.dist)
    assert len(list(linux.dist.iterdir())) == len(PROCESSORS)


def test_the_newest_of_two_runs_counts(linux: Linux) -> None:
    linux.runs(linux.run, {**linux.run, "id": 8, "conclusion": "failure"})
    assert "ended with failure" in linux.refused()


def test_a_linux_file_that_github_does_not_have_stops_the_release(linux: Linux) -> None:
    linux.artifacts[ARM64]["expired"] = True
    linux.list_artifacts()
    assert "has no file" in linux.refused()


def test_a_download_that_broke_is_refused(linux: Linux) -> None:
    linux.artifacts[ARM64]["digest"] = "sha256:" + "0" * 64
    linux.list_artifacts()
    assert "is not what the run uploaded" in linux.refused()


def test_a_linux_file_that_nobody_tested_is_refused(linux: Linux) -> None:
    linux.upload(ARM64, archive(program(ARM64)), sums_of=b"the tested one")
    assert "does not match" in linux.refused()


@pytest.mark.parametrize("extra", ["../../planted", "/planted", "planted"])
def test_an_artifact_with_another_file_is_refused(linux: Linux, extra: str) -> None:
    linux.upload(ARM64, archive(program(ARM64)), extra=extra)
    assert "holds other files" in linux.refused()
    assert not list(linux.dist.parent.parent.rglob("planted"))


@pytest.mark.parametrize(
    ("packed", "reason"),
    [
        (archive(program(ARM64), names=("LICENSE", "hstack", "../../planted")), "other files"),
        (archive(program(ARM64), names=("LICENSE",)), "other files"),
        (archive(program(ARM64), link="hstack"), "other files"),
        (archive(program(X64)), "no static program"),
        (archive(program(ARM64, loader=True)), "no static program"),
        (archive(b"#!/bin/sh\n"), "no static program"),
        # A file that is still to be linked, and lists of segments that the file cannot hold.
        (archive(program(ARM64, kind=1)), "no static program"),
        (archive(program(ARM64, table=(len(program(ARM64)) - 2, 0))), "no static program"),
        (archive(program(ARM64, table=(64, 55))), "no static program"),
        (archive(program(ARM64, table=(2**63, 56))), "no static program"),
        (archive(program(ARM64, says="9.9.8")), "is not version 9.9.9"),
        (archive(program(ARM64, more=b"at /home/runner/work/a.rs")), "holds the path /home/runner"),
    ],
)
def test_a_linux_program_that_no_user_should_get_is_refused(
    linux: Linux, packed: bytes, reason: str
) -> None:
    linux.upload(ARM64, packed)
    assert reason in linux.refused()
    assert not list(linux.dist.parent.parent.rglob("planted"))


def test_a_command_that_fails_shows_what_it_said(capsys: pytest.CaptureFixture[str]) -> None:
    said = "print('scenario x: failed'); raise SystemExit(3)"
    with pytest.raises(Stop, match="ended with 3"):
        run(sys.executable, "-c", said)
    assert "scenario x: failed" in capsys.readouterr().err
