"""What a killed or finished run leaves on disk, seen from outside: `hstack` runs as a process."""

import contextlib
import json
import os
import signal
import subprocess
import sys
import time
from collections.abc import Iterator
from dataclasses import dataclass, field
from pathlib import Path

import pytest
from rig import GITHUB_URL, Rig, git, make_rig, write, write_stub

from factory.clone import ensure_cp_mirror
from factory.config import resolve_repo_config
from factory.store import SqliteRunStore
from factory.types import RunRecord, RunState

S = RunState
LIMIT_S = 600
HIDDEN_SET = "greets"

LAUNCH = """
import os, sys
from pathlib import Path
from factory import sandbox
from factory.cli import main
forge, sandbox_exec, *argv = sys.argv[1:]
Path(forge, "cp.pid").write_text(str(os.getpid()))
sandbox.SANDBOX_EXEC = sandbox_exec
sys.exit(main(argv))
"""

# Every step under test calls this with its name. The first call after `hold-<step>` appears waits
# in its folder until `holding` goes away, so a process that is started later never waits.
GATE = """[ "$1" = tier1 ] && [ -e '{box}/red' ] && exit 1
mv "{box}/hold-$1" '{box}/holding' 2>/dev/null || exit 0
pwd -P > '{box}/held.part'
mv '{box}/held.part' '{box}/held'
i=0
while [ -e '{box}/holding' ] && [ "$i" -lt 18000 ]; do sleep 0.05; i=$((i + 1)); done
exit 0
"""

ANSWER = {
    "type": "result",
    "subtype": "success",
    "is_error": False,
    "result": "done",
    "total_cost_usd": 0.1,
    "num_turns": 1,
    "session_id": "s",
    "permission_denials": [],
    "api_error_status": None,
}
PASS = {"verdict": "PASS", "findings": [], "unchecked": []}

# The reviewer needs its folder after the wait, so it fails if someone removed that folder.
CLAUDE = """cat > /dev/null
case " $* " in
  *" --restricted "*)
    [ -f '{box}/marker' ] && [ -e "$(cat '{box}/marker')" ] && : > '{box}/marker-seen'
    sh '{box}/gate.sh' review
    grep -q 'hello world' src/app.txt || exit 1
    printf '%s\\n' '{review}' ;;
  *)
    echo 'hello world' > src/app.txt
    printf '%s\\n' '{build}' ;;
esac
"""


def temporary(temp: Path, *homes: Path) -> set[Path]:
    """List all of the temp folder, and each folder of a home that is not there to stay.

    To stay: the shared caches, the clone of a run, and the evidence of its attempts.
    """
    found = {Path(where, name) for where, dirs, files in os.walk(temp) for name in (*dirs, *files)}
    for home in homes:
        for where, dirs, _ in os.walk(home):
            for path in (Path(where, name) for name in dirs):
                top, *rest = path.relative_to(home).parts
                stays = (
                    top in ("mirrors", "deps-cache", "holdouts")
                    or (top == "work" and rest)
                    or (top == "runs" and (len(rest) == 1 or rest[1:2] == ["attempts"]))
                )
                if not stays:
                    found.add(path)
    return found


@dataclass
class Project:
    rig: Rig
    repo_id: str
    home: Path
    temp: Path
    started: list[subprocess.Popen[str]] = field(default_factory=list)

    @property
    def box(self) -> Path:
        return self.rig.tmp / "box"

    def start(self, *argv: str) -> subprocess.Popen[str]:
        stub = self.rig.tmp / "sandbox-exec"
        launch = [sys.executable, "-I", "-c", LAUNCH, str(self.rig.forge.root), str(stub)]
        proc = subprocess.Popen(
            [*launch, "--home", str(self.home), *argv],
            env={**os.environ, "TMPDIR": str(self.temp), "HOME": str(self.temp.parent)},
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
        self.started.append(proc)
        return proc

    def hstack(self, *argv: str, code: int = 0) -> str:
        proc = self.start(*argv)
        out, _ = proc.communicate(timeout=LIMIT_S)
        assert proc.returncode == code, out
        return out

    def runs(self) -> dict[str, RunRecord]:
        runs = SqliteRunStore(self.home).list_runs()
        return {run.run_id: run for run in runs if run.repo_id == self.repo_id}

    def run_to(self, state: RunState) -> RunRecord:
        known = self.runs()
        out = self.hstack("run", str(self.spec()), code=0 if state is S.VERIFIED else 1)
        (record,) = (run for run_id, run in self.runs().items() if run_id not in known)
        assert record.state is state, out
        return record

    def spec(self) -> Path:
        path = self.rig.spec()
        text = path.read_text(encoding="utf-8").replace("repo: widgets", f"repo: {self.repo_id}")
        if (self.home / "holdouts" / self.repo_id / HIDDEN_SET).exists():
            text = text.replace("---\n", f"---\nholdouts: [{HIDDEN_SET}]\n", 1)
        path.write_text(text, encoding="utf-8")
        return path

    def run_until(self, step: str) -> tuple[subprocess.Popen[str], Path]:
        """Start a run, and return it with the folder that `step` now waits in."""
        (self.box / f"hold-{step}").touch()
        proc = self.start("run", str(self.spec()))
        held = self.box / "held"
        deadline = time.monotonic() + LIMIT_S
        while not held.exists():
            if proc.poll() is not None:
                raise AssertionError(f"the run ended before {step}: {proc.communicate()[0]}")
            assert time.monotonic() < deadline, f"the run did not reach {step}"
            time.sleep(0.02)
        folder = Path(held.read_text(encoding="utf-8").rstrip("\n"))
        assert folder.is_dir()
        return proc, folder

    def killed_during(self, step: str) -> str:
        """Kill a run in `step`, mark the folder it worked in, and return the run id."""
        known = self.runs()
        proc, folder = self.run_until(step)
        proc.kill()
        proc.communicate(timeout=LIMIT_S)
        assert proc.returncode == -signal.SIGKILL
        marker = folder / "left-by-the-killed-process"
        marker.touch()
        (self.box / "marker").write_text(str(marker), encoding="utf-8")
        (run_id,) = self.runs().keys() - known.keys()
        return run_id

    def killed_by_gh(self, verb: str, record: RunRecord) -> None:
        """Run `verb` and kill it while its `gh` call runs, after GitHub did what it asked."""
        call = {"publish": "pr_create", "merge": "pr_merge"}[verb]
        self.rig.forge.plan(**{call: {"kill": "after"}})
        self.hstack(verb, record.run_id, "--sha", str(record.head_sha), code=-signal.SIGKILL)
        self.rig.forge.plan(**{call: {}})

    def release(self) -> None:
        (self.box / "holding").unlink()

    def stop(self) -> None:
        for path in (self.box / "holding", *self.box.glob("hold-*")):
            path.unlink(missing_ok=True)
        for proc in self.started:
            if proc.poll() is None:
                proc.kill()
                with contextlib.suppress(subprocess.TimeoutExpired):
                    proc.communicate(timeout=30)


def set_up(rig: Rig, temp: Path, repo_id: str = "widgets", home: Path | None = None) -> Project:
    """Give a rig one fake `claude` that builds and reviews, and steps that can wait."""
    project = Project(rig, repo_id, home or rig.home, temp)
    box = project.box
    box.mkdir()
    (box / "gate.sh").write_text(GATE.format(box=box), encoding="utf-8")
    review = json.dumps(ANSWER | {"structured_output": PASS})
    script = CLAUDE.format(box=box, build=json.dumps(ANSWER), review=review)
    (box / "claude.sh").write_text(script, encoding="utf-8")
    # `resume` stops an orphan only if its process has the name of the CLI.
    (box / "claude").symlink_to("/bin/sh")
    write_stub(rig.forge.toolchain / "claude", f"exec '{box}/claude' '{box}/claude.sh' \"$@\"\n")
    configure(project)
    return project


def configure(project: Project, extra_toml: str = "") -> None:
    rig, gate = project.rig, str(project.box / "gate.sh")
    rig.write_repo_config(
        verifier_driver="claude",
        verifier_model="claude-opus-5-6",
        allow_same_vendor=True,
        tier1_commands=(("sh", gate, "tier1"), ("sh", "check.sh")),
        extra_toml=extra_toml,
    )
    text = (rig.home / "repos" / "widgets.toml").read_text(encoding="utf-8")
    for old, new in (
        ('repo_id = "widgets"', f'repo_id = "{project.repo_id}"'),
        (f"{rig.home}/deps-cache/widgets", f"{project.home}/deps-cache/{project.repo_id}"),
        ("max_worker_timeout_s = 120", f"max_worker_timeout_s = {LIMIT_S}"),
    ):
        assert old in text
        text = text.replace(old, new)
    (project.home / "repos" / f"{project.repo_id}.toml").write_text(text, encoding="utf-8")


def add_hidden_set(project: Project) -> None:
    hidden = project.home / "holdouts" / project.repo_id / HIDDEN_SET
    write(hidden, "files/tests/hidden/greets.sh", "grep -qx 'hello world' src/app.txt\n")
    commands = [["sh", str(project.box / "gate.sh"), "holdout"], ["sh", "tests/hidden/greets.sh"]]
    manifest = f'files = ["tests/hidden/greets.sh"]\ncommands = {json.dumps(commands)}\n'
    write(hidden, "holdout.toml", manifest)


@pytest.fixture
def one(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[Project]:
    temp = tmp_path.resolve() / "temp"
    temp.mkdir()
    project = set_up(make_rig(tmp_path, monkeypatch), temp)
    yield project
    project.stop()


@pytest.fixture(params=["same home", "another home"])
def two(
    request: pytest.FixtureRequest,
    one: Project,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> Iterator[Project]:
    """Set up a second repo that shares the temp folder with the first, and maybe its home too."""
    root = tmp_path / "second"
    root.mkdir()
    rig = make_rig(root, monkeypatch)
    if request.param == "another home":
        project = set_up(rig, one.temp)
    else:
        project = set_up(rig, one.temp, "gadgets", one.home)
        mirror = ensure_cp_mirror(resolve_repo_config("gadgets", one.home), hstack_home=one.home)
        git(mirror, "config", f"url.{rig.origin}.insteadOf", GITHUB_URL)
    yield project
    project.stop()


@pytest.mark.parametrize("step", ["format", "tier1", "holdout", "review"])
def test_resume_leaves_nothing_of_the_process_that_was_killed(one: Project, step: str) -> None:
    if step == "format":
        command = ["sh", str(one.box / "gate.sh"), "format"]
        configure(one, f"format_commands = {json.dumps([command])}")
    if step == "holdout":
        add_hidden_set(one)
    one.run_to(S.VERIFIED)
    before = temporary(one.temp, one.home)
    run_id = one.killed_during(step)

    one.hstack("resume", run_id)

    assert one.runs()[run_id].state is S.VERIFIED
    assert temporary(one.temp, one.home) - before == set()
    assert not (one.box / "marker-seen").exists(), "the next attempt started before the cleanup"


@pytest.mark.parametrize("step", ["tier1", "holdout", "review"])
def test_resume_leaves_the_folder_of_a_second_run_that_still_works(
    one: Project, two: Project, step: str
) -> None:
    if step == "holdout":
        add_hidden_set(one)
        add_hidden_set(two)
    where = (one.temp, one.home, two.home)
    one.run_to(S.VERIFIED)
    two.run_to(S.VERIFIED)
    idle = temporary(*where)
    second, folder = two.run_until(step)
    while_second_works = temporary(*where)
    run_id = one.killed_during(step)

    one.hstack("resume", run_id)

    after = temporary(*where)
    assert after - while_second_works == set(), "the killed process left something"
    assert while_second_works - after == set(), "the second run lost something"
    assert (folder / "src" / "app.txt").read_text(encoding="utf-8") == "hello world\n"
    two.release()
    out, _ = second.communicate(timeout=LIMIT_S)
    assert second.returncode == 0, out
    assert [run.state for run in two.runs().values()] == [S.VERIFIED, S.VERIFIED]
    assert temporary(*where) - idle == set()


def test_close_leaves_nothing_of_the_process_that_was_killed(one: Project) -> None:
    one.run_to(S.VERIFIED)
    before = temporary(one.temp, one.home)
    run_id = one.killed_during("tier1")

    one.hstack("close", run_id, "--reason", "not needed")

    assert one.runs()[run_id].state is S.ABORTED
    assert temporary(one.temp, one.home) - before == set()


def test_resume_leaves_nothing_of_a_publish_that_was_killed(one: Project) -> None:
    record = one.run_to(S.VERIFIED)
    before = temporary(one.temp, one.home)
    one.killed_by_gh("publish", record)

    one.hstack("resume", record.run_id)

    assert one.runs()[record.run_id].state is S.PR_OPENED
    left = temporary(one.temp, one.home) - before
    assert [path for path in left if not path.is_dir()] == []
    one.hstack("merge", record.run_id, "--sha", str(record.head_sha))
    assert temporary(one.temp, one.home) - before == set()


def test_resume_leaves_nothing_of_a_merge_that_was_killed(one: Project) -> None:
    record = one.run_to(S.VERIFIED)
    before = temporary(one.temp, one.home)
    one.hstack("publish", record.run_id, "--sha", str(record.head_sha))
    one.killed_by_gh("merge", record)

    one.hstack("resume", record.run_id)

    assert one.runs()[record.run_id].state is S.MERGED
    assert temporary(one.temp, one.home) - before == set()


def test_a_run_that_nobody_kills_leaves_nothing(one: Project) -> None:
    one.run_to(S.VERIFIED)
    before = temporary(one.temp, one.home)

    record = one.run_to(S.VERIFIED)
    assert temporary(one.temp, one.home) - before == set()
    one.hstack("publish", record.run_id, "--sha", str(record.head_sha))
    one.hstack("merge", record.run_id, "--sha", str(record.head_sha))
    assert one.runs()[record.run_id].state is S.MERGED
    assert temporary(one.temp, one.home) - before == set()

    (one.box / "red").touch()
    one.run_to(S.BLOCKED_BASELINE)
    assert temporary(one.temp, one.home) - before == set()
