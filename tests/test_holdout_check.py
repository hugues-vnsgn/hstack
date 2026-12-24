import os
import shutil
import signal
import subprocess
import sys
from dataclasses import dataclass, field, replace
from pathlib import Path

import pytest
from rig import (
    REAL_GIT,
    BuilderAction,
    Rig,
    StubBuilder,
    StubVerifier,
    commit_all,
    edit,
    git,
    make_rig,
    review,
    write,
)

from factory import engine
from factory import sandbox as sandbox_module
from factory.cli import main
from factory.drivers import BuilderRequest, VerifierRequest
from factory.types import BuilderResult, RunRecord, RunState, VerifierResult

S = RunState
SET = "loud-greeting"
HIDDEN = "tests/lantern/zq_probe.sh"
FIRST, SECOND, THIRD = "reference.patch", "reference-2.patch", "reference-3.patch"
WORD, OTHER_WORD = "umber4471", "indigo9928"
APP = "src/app.txt"
GOOD = (APP, "hello world\n")
WANTS_WORLD = 'grep -qx "hello world" src/app.txt'
ON_BASE = "hello|"
ON_FIRST = f"hello world|{WORD}|"
ON_SECOND = f"hello world|{OTHER_WORD}|"
ON_BUILDER = "hello world|"
PLAIN_SET = {
    "holdout.toml": f'files = ["{HIDDEN}"]\ncommands = [["sh", "{HIDDEN}"]]\n',
    f"files/{HIDDEN}": f"{WANTS_WORLD}\n",
}
# SHA-256 of PLAIN_SET at ad5c0a4: the manifest, then each path and its bytes, each length-prefixed.
PLAIN_HASH = "a425ce97c48b9a3056a74abd7927d35dffbbae9bf69d0dae4c47fbf6a41f51a5"

FRESH_PROCESS = """
import os, sys
from pathlib import Path
tests, sandbox, pid_file, *argv = sys.argv[1:]
sys.path.insert(0, tests)
from rig import StubBuilder, StubVerifier, edit, review
from factory import engine, sandbox as sandbox_module
from factory.cli import main
Path(pid_file).write_text(str(os.getpid()))
sandbox_module.SANDBOX_EXEC = sandbox
builder = StubBuilder([edit(("src/app.txt", "hello world\\n"))])
verifier = StubVerifier([review()])
engine.make_builder_driver = lambda name, **_: builder
engine.make_verifier_driver = lambda name, **_: verifier
sys.exit(main(argv))
"""


def diff(rel: str, old: str | None, new: str | None) -> str:
    """What `git diff` prints when `old` becomes `new`, with None for a file that does not exist."""
    before, after = (old or "").splitlines(), (new or "").splitlines()
    mode = "new file mode 100644\n" if old is None else ""
    mode += "deleted file mode 100644\n" if new is None else ""
    return (
        f"diff --git a/{rel} b/{rel}\n{mode}"
        f"--- {'/dev/null' if old is None else f'a/{rel}'}\n"
        f"+++ {'/dev/null' if new is None else f'b/{rel}'}\n"
        f"@@ -{min(1, len(before))},{len(before)} +{min(1, len(after))},{len(after)} @@\n"
        + "".join(f"-{line}\n" for line in before)
        + "".join(f"+{line}\n" for line in after)
    )


GREETS = diff(APP, "hello\n", "hello world\n")
GOOD_PATCH = diff(APP, "hello\n", f"hello world\n{WORD}\n") + diff(
    f"src/{WORD}.txt", None, f"{WORD}\n"
)
OTHER_GOOD_PATCH = diff(APP, "hello\n", f"hello world\n{OTHER_WORD}\n")
WRONG_TEXT = f"hello half world\n{WORD}\n"
WRONG_PATCH = diff(APP, "hello\n", WRONG_TEXT)
STALE_PATCH = diff(APP, "good morning\n", f"hello world\n{WORD}\n")


@dataclass
class Bench:
    rig: Rig
    monkeypatch: pytest.MonkeyPatch
    capsys: pytest.CaptureFixture[str]
    builder: StubBuilder = field(default_factory=lambda: StubBuilder([]))
    verifier: StubVerifier = field(default_factory=lambda: StubVerifier([]))

    @property
    def log(self) -> Path:
        return self.rig.tmp / "set-runs.log"

    @property
    def kill_at(self) -> Path:
        """While this file exists, the set kills hstack when src/app.txt has the same text."""
        return self.rig.tmp / "kill-at"

    @property
    def pid_file(self) -> Path:
        return self.rig.tmp / "cp.pid"

    def root(self, name: str = SET) -> Path:
        return self.rig.home / "holdouts" / "widgets" / name

    def make_set(self, check: str, *patches: str, name: str = SET) -> None:
        """Write a set whose command logs the src/app.txt it sees and then runs `check`."""
        script = (
            f"{{ tr '\\n' '|' < {APP}; echo; }} >> '{self.log}'\n"
            f"if cmp -s '{self.kill_at}' {APP}; then kill -9 \"$(cat '{self.pid_file}')\"; "
            "exit 1; fi\n"
            "test -f node_modules/dep/index.txt || exit 1\n"
            f"{check}\n"
        )
        write(self.root(name) / "files", HIDDEN, script)
        write(self.root(name), "holdout.toml", PLAIN_SET["holdout.toml"])
        for patch, text in zip((FIRST, SECOND, THIRD), patches, strict=False):
            write(self.root(name), patch, text)

    def set_runs(self) -> list[str]:
        return self.log.read_text().splitlines() if self.log.exists() else []

    def spec(self, *names: str) -> Path:
        path = self.rig.spec()
        line = f"holdouts: [{', '.join(names or (SET,))}]"
        path.write_text(path.read_text().replace("---\n", f"---\n{line}\n", 1), encoding="utf-8")
        return path

    def cli(self, *argv: str) -> tuple[int, str, str]:
        self.capsys.readouterr()
        self.monkeypatch.setattr(engine, "make_builder_driver", lambda name, **_: self.builder)
        self.monkeypatch.setattr(engine, "make_verifier_driver", lambda name, **_: self.verifier)
        code = main(["--home", str(self.rig.home), *argv])
        shown = self.capsys.readouterr()
        return code, shown.out, shown.err

    def check(self, *options: str) -> tuple[int, list[str]]:
        """The exit code and the sorted result lines of `hstack check-holdout`."""
        code, out, _ = self.cli("check-holdout", "widgets", SET, *options)
        lines = [line.strip() for line in out.splitlines()]
        return code, sorted(x for x in lines if x.startswith(("base:", "reference:", "reference-")))

    def run(self, *actions: BuilderAction, sets: tuple[str, ...] = ()) -> int:
        self.builder = StubBuilder(list(actions))
        self.verifier = StubVerifier([review()])
        return self.cli("run", str(self.spec(*sets)))[0]

    def fresh_process(self, *argv: str) -> subprocess.CompletedProcess[str]:
        own_tmp = self.rig.tmp / "cp-tmp"
        own_tmp.mkdir(exist_ok=True)
        rig = (Path(__file__).parent, self.rig.tmp / "sandbox-exec", self.pid_file)
        return subprocess.run(
            [
                *(sys.executable, "-I", "-c", FRESH_PROCESS, *map(str, rig)),
                *("--home", str(self.rig.home), *argv),
            ],
            env=os.environ | {"TMPDIR": str(own_tmp)},
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            check=False,
        )

    def hidden_copies(self) -> list[Path]:
        """Every copy of the hidden test outside its set, and every folder made for one."""
        holdouts = self.rig.home / "holdouts"
        copies = [p for p in self.rig.tmp.rglob(Path(HIDDEN).name) if holdouts not in p.parents]
        return copies + list(self.rig.home.glob("hstack-holdout-*"))

    def states(self) -> list[RunState]:
        """The state of every recorded run, newest first."""
        return [run.state for run in self.rig.store.list_runs()]

    def newest(self) -> RunRecord:
        return self.rig.store.list_runs()[0]


@pytest.fixture(scope="session")
def first_rig(tmp_path_factory: pytest.TempPathFactory) -> tuple[Rig, Path]:
    """One rig for all tests of a worker, and a copy of it. To make one takes about 1 s."""
    with pytest.MonkeyPatch.context() as patch:
        rig = make_rig(tmp_path_factory.mktemp("rig"), patch)
    copy = tmp_path_factory.mktemp("copy") / "rig"
    shutil.copytree(rig.tmp, copy, symlinks=True)
    return rig, copy


@pytest.fixture
def bench(
    first_rig: tuple[Rig, Path],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> Bench:
    """A fresh rig. It always has the same path, because files in it name that path."""
    rig, copy = first_rig
    while rig.tmp.exists():
        shutil.rmtree(rig.tmp, ignore_errors=True)
    shutil.copytree(copy, rig.tmp, symlinks=True)
    monkeypatch.setenv("HOME", str(rig.tmp))
    monkeypatch.setattr(sandbox_module, "SANDBOX_EXEC", str(rig.tmp / "sandbox-exec"))
    monkeypatch.delenv("GH_TOKEN", raising=False)
    monkeypatch.delenv("GITHUB_TOKEN", raising=False)
    return Bench(rig, monkeypatch, capsys)


def assert_sandboxed(bench: Bench) -> None:
    """Every run of the set went through the sandbox. The stub logs one line for each start."""
    assert len(bench.rig.tier1_shas()) >= len(bench.set_runs()) > 0


def assert_refused(bench: Bench, code: int, name: str = SET) -> None:
    assert code == 1
    assert bench.states()[:1] == [S.BLOCKED_BASELINE]
    run = bench.newest()
    assert bench.builder.requests == []
    assert bench.rig.store.get_attempts(run.run_id) == ()
    reason = str(run.block_reason)
    assert name in reason
    assert "check-holdout" in reason
    for secret in (HIDDEN, "zq_probe", "lantern", str(bench.root(name))):
        assert secret not in reason


@pytest.mark.parametrize(
    ("check", "patches", "code", "lines"),
    [
        pytest.param(
            WANTS_WORLD,
            (GOOD_PATCH, OTHER_GOOD_PATCH),
            0,
            ["base: red", "reference-2: green", "reference: green"],
            id="two good patches",
        ),
        pytest.param(WANTS_WORLD, (), 1, ["base: red", "reference: none"], id="no patch"),
        pytest.param("true", (), 1, ["base: green", "reference: none"], id="green without patch"),
    ],
)
def test_check_holdout_prints_each_result_and_leaves_nothing_behind(
    bench: Bench, check: str, patches: tuple[str, ...], code: int, lines: list[str]
) -> None:
    bench.make_set(check, *patches)

    assert bench.check() == (code, lines)

    assert bench.rig.store.list_runs() == ()
    assert bench.builder.requests == [] and bench.verifier.requests == []
    assert_sandboxed(bench)
    assert bench.hidden_copies() == []


@pytest.mark.parametrize(
    ("check", "patches", "lines"),
    [
        pytest.param(
            "if then (",
            (GOOD_PATCH,),
            ["base: red", "reference: red"],
            id="a set that does not run at all",
        ),
        pytest.param(
            "grep -q hello src/app.txt",
            (GOOD_PATCH,),
            ["base: green", "reference: green"],
            id="a set that is green on the base",
        ),
        pytest.param(
            WANTS_WORLD,
            (WRONG_PATCH,),
            ["base: red", "reference: red"],
            id="a set that fails on its own patch",
        ),
        pytest.param(
            WANTS_WORLD,
            (GOOD_PATCH, WRONG_PATCH),
            ["base: red", "reference-2: red", "reference: green"],
            id="a set that fails on its second patch",
        ),
        pytest.param(
            WANTS_WORLD,
            (WRONG_PATCH, OTHER_GOOD_PATCH),
            ["base: red", "reference-2: green", "reference: red"],
            id="a set that passes only on its second patch",
        ),
        pytest.param(
            "true",
            (STALE_PATCH,),
            ["base: green", "reference: red"],
            id="a patch that does not apply",
        ),
        pytest.param(
            WANTS_WORLD,
            ("say hello world\n",),
            ["base: red", "reference: red"],
            id="a patch that is no diff",
        ),
    ],
)
def test_a_bad_set_is_red_for_the_command_and_stops_a_run_before_the_builder(
    bench: Bench, check: str, patches: tuple[str, ...], lines: list[str]
) -> None:
    bench.make_set(check, *patches)

    assert bench.check() == (1, lines)
    assert_refused(bench, bench.run(edit(GOOD)))
    assert_sandboxed(bench)


@pytest.mark.parametrize("touch", ["adds", "edits", "removes"])
def test_a_patch_that_touches_a_path_of_the_set_is_red(bench: Bench, touch: str) -> None:
    bench.make_set(WANTS_WORLD)
    if touch == "adds":
        patch = diff(HIDDEN, None, "exit 0\n")
    elif touch == "edits":
        patch = diff(HIDDEN, (bench.root() / "files" / HIDDEN).read_text(), "exit 0\n")
    else:
        bench.rig.push_upstream(HIDDEN, "exit 0\n", "the base has a file at the hidden path")
        patch = diff(HIDDEN, "exit 0\n", None)
    bench.make_set(WANTS_WORLD, GREETS + patch)

    code, lines = bench.check()

    assert (code, "reference: red" in lines) == (1, True)
    assert_refused(bench, bench.run(edit(GOOD)))


@pytest.mark.parametrize("gap", [(SECOND,), (FIRST, THIRD)])
def test_a_gap_in_the_numbers_of_the_patches_is_refused(bench: Bench, gap: tuple[str, ...]) -> None:
    patches = (GOOD_PATCH, OTHER_GOOD_PATCH)[: len(gap)]
    bench.make_set(WANTS_WORLD)
    for name, text in zip(gap, patches, strict=True):
        write(bench.root(), name, text)

    assert bench.cli("check-holdout", "widgets", SET)[0] != 0
    bench.builder, bench.verifier = StubBuilder([edit(GOOD)]), StubVerifier([review()])
    code, out, err = bench.cli("run", str(bench.spec()))
    assert code != 0
    assert SET in out + err
    assert bench.builder.requests == []

    (bench.root() / gap[-1]).unlink()
    bench.make_set(WANTS_WORLD, *patches)
    assert bench.check()[0] == 0


def test_check_holdout_fetches_the_configured_base_branch_or_the_one_it_is_told(
    bench: Bench,
) -> None:
    bench.make_set(WANTS_WORLD, GOOD_PATCH)
    git(bench.rig.upstream, "checkout", "-q", "-b", "release")
    write(bench.rig.upstream, *GOOD)
    commit_all(bench.rig.upstream, "release greets the world")
    release = "+HEAD:refs/heads/release"
    git(bench.rig.origin, "fetch", "-q", str(bench.rig.upstream), release)
    bench.rig.write_repo_config(default_base="release")

    code, lines = bench.check()
    assert (code, "base: green" in lines) == (1, True)
    assert bench.check("--base-branch", "main") == (0, ["base: red", "reference: green"])

    bench.rig.push_upstream(APP, "hello world\nagain\n", "main greets the world too")
    code, lines = bench.check("--base-branch", "main")
    assert (code, "base: green" in lines) == (1, True)


def test_run_checks_every_set_and_names_the_bad_one(bench: Bench) -> None:
    bench.make_set(WANTS_WORLD, GOOD_PATCH)
    bench.make_set(WANTS_WORLD, WRONG_PATCH, name="quiet-greeting")

    code = bench.run(edit(GOOD), sets=(SET, "quiet-greeting"))

    assert_refused(bench, code, "quiet-greeting")


def everything_in(folder: Path) -> str:
    """Every file name, file and git object below `folder`, as text."""
    parts = [str(path.relative_to(folder)).encode() for path in folder.rglob("*")]
    parts += [p.read_bytes() for p in folder.rglob("*") if p.is_file() and not p.is_symlink()]
    if (folder / ".git").exists():
        objects = ["cat-file", "--batch-all-objects", "--batch"]
        done = subprocess.run(
            [REAL_GIT, "-C", str(folder), *objects],
            capture_output=True,
            check=True,
            stdin=subprocess.DEVNULL,
        )
        parts.append(done.stdout)
    return b"\n".join(parts).decode("utf-8", errors="replace")


def not_proven(bench: Bench, run_id: str) -> list[str]:
    code, out, err = bench.cli("status", run_id)
    assert (code, run_id in out) == (0, True), err
    return [line for line in out.splitlines() if "not proven" in line]


def test_a_good_set_runs_as_before_and_no_worker_or_draft_learns_of_a_patch(bench: Bench) -> None:
    bench.make_set(WANTS_WORLD, GOOD_PATCH, OTHER_GOOD_PATCH)
    seen: list[str] = []

    def build(text: str) -> BuilderAction:
        def act(request: BuilderRequest) -> BuilderResult:
            seen.extend([request.brief, everything_in(request.cwd)])
            return edit((APP, text))(request)

        return act

    def judge(request: VerifierRequest) -> VerifierResult:
        seen.extend([request.brief, everything_in(request.cwd)])
        return review()(request)

    bench.builder = StubBuilder([build("hello half world\n"), build("hello world\n")])
    bench.verifier = StubVerifier([judge])
    code, out, _ = bench.cli("run", str(bench.spec()))

    assert (code, bench.states()) == (0, [S.VERIFIED]), out
    run = bench.newest()
    assert run.fix_rounds_used == 1
    assert sorted(bench.set_runs()[:3]) == sorted([ON_BASE, ON_FIRST, ON_SECOND])
    assert bench.set_runs()[3:] == ["hello half world|", ON_BUILDER]
    assert len(seen) == 6
    seen.append("\n".join(bench.rig.store.load_pr_draft(run.run_id)))
    for text in seen:
        for secret in (WORD, OTHER_WORD, FIRST, SECOND, str(bench.root())):
            assert secret not in text
    assert not_proven(bench, run.run_id) == []


def test_a_pass_is_remembered_for_the_next_run(bench: Bench) -> None:
    bench.make_set(WANTS_WORLD, GOOD_PATCH, OTHER_GOOD_PATCH)
    checked = [ON_BASE, ON_FIRST, ON_SECOND]

    first = bench.fresh_process("run", str(bench.spec()))
    assert first.returncode == 0, first.stdout + first.stderr
    assert sorted(bench.set_runs()) == sorted([*checked, ON_BUILDER])

    second = bench.fresh_process("run", str(bench.spec()))
    assert second.returncode == 0, second.stdout + second.stderr
    assert sorted(bench.set_runs()) == sorted([*checked, ON_BUILDER, ON_BUILDER])
    assert bench.states() == [S.VERIFIED, S.VERIFIED]


def test_a_remembered_pass_ends_when_the_set_or_the_base_changes(bench: Bench) -> None:
    bench.make_set(WANTS_WORLD, GOOD_PATCH, OTHER_GOOD_PATCH)
    assert (bench.run(edit(GOOD)), bench.states()) == (0, [S.VERIFIED])

    for path, text in ((FIRST, WRONG_PATCH), (SECOND, WRONG_PATCH), (f"files/{HIDDEN}", "exit 0")):
        good = (bench.root() / path).read_text()
        write(bench.root(), path, text)
        assert_refused(bench, bench.run(edit(GOOD)))
        write(bench.root(), path, good)

    bench.rig.push_upstream(*GOOD, "someone else greets the world")
    assert_refused(bench, bench.run(edit((APP, "hello world\nagain\n"))))


def test_a_refused_set_is_refused_again_by_the_next_run(bench: Bench) -> None:
    bench.make_set(WANTS_WORLD, WRONG_PATCH)

    assert_refused(bench, bench.run(edit(GOOD)))
    assert_refused(bench, bench.run(edit(GOOD)))
    assert len(bench.states()) == 2


@pytest.mark.parametrize(
    ("second_patch", "kill_at", "good"),
    [
        pytest.param(OTHER_GOOD_PATCH, "hello\n", True, id="on the base"),
        pytest.param(WRONG_PATCH, WRONG_TEXT, False, id="on the second patch"),
    ],
)
def test_a_resume_after_a_kill_in_the_check_repeats_it_and_removes_its_folders(
    bench: Bench, second_patch: str, kill_at: str, good: bool
) -> None:
    bench.make_set(WANTS_WORLD, GOOD_PATCH, second_patch)
    bench.kill_at.write_text(kill_at)
    died = bench.fresh_process("run", str(bench.spec()))
    assert died.returncode == -signal.SIGKILL, died.stdout + died.stderr
    bench.kill_at.unlink()
    (run,) = bench.rig.store.list_runs()
    before = len(bench.set_runs())

    bench.builder, bench.verifier = StubBuilder([edit(GOOD)]), StubVerifier([review()])
    code, out, err = bench.cli("resume", run.run_id)

    if good:
        assert (code, bench.states()) == (0, [S.VERIFIED]), out + err
        assert {ON_BASE, ON_FIRST, ON_SECOND, ON_BUILDER} <= set(bench.set_runs()[before:])
    else:
        assert_refused(bench, code)
    assert bench.hidden_copies() == []


def test_a_patch_that_changes_after_the_run_started_stops_the_run(bench: Bench) -> None:
    bench.make_set(WANTS_WORLD, GOOD_PATCH, OTHER_GOOD_PATCH)

    def swap(request: BuilderRequest) -> BuilderResult:
        write(bench.root(), SECOND, WRONG_PATCH)
        return edit(GOOD)(request)

    bench.builder, bench.verifier = StubBuilder([swap]), StubVerifier([review()])
    code, _, err = bench.cli("run", str(bench.spec()))

    assert len(bench.builder.requests) == 1
    assert code == 1
    assert SET in err
    assert bench.verifier.requests == []


def test_a_set_without_a_patch_goes_straight_to_the_builder_and_status_says_not_proven(
    bench: Bench,
) -> None:
    unproven = ("quiet-greeting", "shy-greeting")
    bench.make_set(WANTS_WORLD, GOOD_PATCH)
    bench.make_set(WANTS_WORLD, name=unproven[0])
    bench.make_set("true", name=unproven[1])

    assert (bench.run(edit(GOOD), sets=(SET, *unproven)), bench.states()) == (0, [S.VERIFIED])

    assert sorted(bench.set_runs()) == sorted([ON_BASE, ON_FIRST, *[ON_BUILDER] * 3])
    lines = not_proven(bench, bench.newest().run_id)
    for name in unproven:
        assert any(name in line for line in lines), lines


def test_a_set_without_a_patch_keeps_its_hash_and_status_still_shows_an_older_run(
    bench: Bench,
) -> None:
    for rel, text in PLAIN_SET.items():
        write(bench.root(), rel, text)

    assert (bench.run(edit(GOOD)), bench.states()) == (0, [S.VERIFIED])

    run, store = bench.newest(), bench.rig.store
    details = [event["detail"] for event in store.get_events(run.run_id)]
    results = [d for d in details if isinstance(d, dict) and d.get("gate") == "holdout"]
    assert [result["sha256"] for result in results] == [PLAIN_HASH]

    store.create_run(replace(run, run_id="older", state=S.INTAKE, head_sha=None))
    pinned = {"holdouts": {SET: PLAIN_HASH}}
    store.transition_run("older", S.BASELINE_CHECKING, detail=pinned)
    shutil.rmtree(bench.root())
    not_proven(bench, "older")


@pytest.mark.parametrize("patches", [(GOOD_PATCH,), ()], ids=["with a patch", "without a patch"])
def test_after_the_last_red_fix_round_the_owner_hears_how_to_check_the_set(
    bench: Bench, patches: tuple[str, ...]
) -> None:
    bench.make_set(WANTS_WORLD, *patches)
    config = bench.rig.home / "repos" / "widgets.toml"
    config.write_text(config.read_text().replace("max_fix_rounds = 2", "max_fix_rounds = 1"))

    code = bench.run(edit((APP, "hello half world\n")), edit((APP, "hi world\n")))

    assert (code, bench.states()) == (1, [S.BLOCKED_CIRCUIT_BREAKER])
    reason = str(bench.newest().block_reason)
    assert f"Holdout set {SET} is red" in reason
    assert "check-holdout" in reason
    assert len(bench.builder.requests) == 2
    for request in bench.builder.requests:
        assert SET not in request.brief
        assert "check-holdout" not in request.brief
