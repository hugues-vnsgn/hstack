"""Reference patches: a holdout set shows that it can pass before a builder starts."""

import contextlib
import hashlib
import json
import os
import signal
from collections.abc import Iterator
from pathlib import Path

import pytest
from rig import Rig, StubBuilder, StubVerifier, edit, make_rig, review
from test_holdouts import CHECK, GOOD, HIDDEN, SET, leaks, make_set, spec_with, start
from test_resume import alive, control_plane, kill, resume, wait_for

from factory import engine
from factory.cli import main
from factory.config import ConfigError, load_holdout_set
from factory.drivers import BuilderRequest
from factory.types import BuilderResult, RunState

S = RunState
COMMAND = f"`hstack check-holdout widgets {SET}`"
RIGHT = """\
--- a/src/app.txt
+++ b/src/app.txt
@@ -1 +1 @@
-hello
+hello world
"""
ALSO_RIGHT = (
    RIGHT
    + """\
--- /dev/null
+++ b/src/notes.txt
@@ -0,0 +1 @@
+another author
"""
)
WRONG = RIGHT.replace("+hello world", "+hello there")
DOES_NOT_APPLY = RIGHT.replace("-hello", "-goodbye")
TOUCHES_THE_SET = (
    RIGHT
    + f"""\
--- /dev/null
+++ b/{HIDDEN}
@@ -0,0 +1 @@
+exit 0
"""
)


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    made = make_rig(tmp_path, monkeypatch)
    monkeypatch.setenv("HOME", str(made.tmp))
    return made


@pytest.fixture
def orphans() -> Iterator[list[int]]:
    pids: list[int] = []
    yield pids
    for pid in pids:
        with contextlib.suppress(OSError):
            os.killpg(pid, signal.SIGKILL)


def make_proven_set(rig: Rig, *patches: str, check: str = CHECK) -> Path:
    root = make_set(rig)
    (root / "files" / HIDDEN).write_text(check, encoding="utf-8")
    for number, patch in enumerate(patches, 1):
        name = "reference.patch" if number == 1 else f"reference-{number}.patch"
        (root / name).write_text(patch, encoding="utf-8")
    return root


def check_holdout(rig: Rig) -> int:
    return main(["check-holdout", "widgets", SET, "--home", str(rig.home)])


def left_behind(rig: Rig) -> list[Path]:
    return [*rig.home.glob("hstack-holdout-*"), *rig.home.glob("runs/*check-holdout*")]


CASES = [
    pytest.param((RIGHT,), CHECK, ["red", "green"], id="good"),
    pytest.param((RIGHT, ALSO_RIGHT), CHECK, ["red", "green", "green"], id="two good patches"),
    pytest.param((RIGHT, WRONG), CHECK, ["red", "green", "red"], id="one of two fails"),
    pytest.param((WRONG, RIGHT), CHECK, ["red", "red", "green"], id="the first of two fails"),
    pytest.param((RIGHT,), "if then (\n", ["red", "red"], id="does not compile"),
    pytest.param((RIGHT,), "exit 0\n", ["green", "green"], id="green on the base"),
    pytest.param((DOES_NOT_APPLY,), CHECK, ["red", "red"], id="does not apply"),
    pytest.param(("",), CHECK, ["red", "red"], id="empty patch"),
    pytest.param((TOUCHES_THE_SET,), CHECK, ["red", "red"], id="touches the set"),
]


def result_lines(colors: list[str]) -> list[str]:
    names = ["base", "reference", *(f"reference-{n}" for n in range(2, len(colors)))]
    return [f"{name}: {color}" for name, color in zip(names, colors, strict=True)]


@pytest.mark.parametrize(("patches", "check", "colors"), CASES)
def test_check_holdout_prints_each_result_and_records_no_run(
    rig: Rig,
    capsys: pytest.CaptureFixture[str],
    patches: tuple[str, ...],
    check: str,
    colors: list[str],
) -> None:
    make_proven_set(rig, *patches, check=check)

    good = colors[0] == "red" and set(colors[1:]) == {"green"}
    assert check_holdout(rig) == (0 if good else 1)

    assert capsys.readouterr().out.splitlines() == result_lines(colors)
    assert rig.store.list_runs() == ()
    assert left_behind(rig) == []


@pytest.mark.parametrize(("patches", "check", "colors"), CASES)
def test_a_run_starts_the_builder_only_for_a_set_that_passes_its_check(
    rig: Rig, patches: tuple[str, ...], check: str, colors: list[str]
) -> None:
    make_proven_set(rig, *patches, check=check)
    builder, verifier = StubBuilder([edit(GOOD)]), StubVerifier([review("PASS")])

    record = start(rig, builder, verifier)

    assert left_behind(rig) == []
    assert leaks(rig, builder, verifier) == []
    if colors[0] == "red" and set(colors[1:]) == {"green"}:
        assert record.state is S.VERIFIED
        texts = [builder.requests[0].brief, verifier.requests[0].brief]
        texts += rig.store.load_pr_draft(record.run_id)
        for text in texts:
            assert "patch" not in text.lower() and "reference" not in text.lower()
        return
    assert record.state is S.BLOCKED_BASELINE
    assert (builder.requests, rig.store.get_attempts(record.run_id)) == ([], ())
    assert record.block_reason == (
        f"Holdout set {SET} failed its own check ({', '.join(result_lines(colors))}). "
        f"Fix the set, then run {COMMAND}"
    )


def test_the_blocker_names_a_base_branch_that_is_not_the_default(rig: Rig) -> None:
    make_proven_set(rig, WRONG)
    rig.write_repo_config(default_base="release")

    record = start(rig, StubBuilder([]))

    assert record.state is S.BLOCKED_BASELINE
    command = f"`hstack check-holdout widgets {SET} --base-branch main`"
    assert str(record.block_reason).endswith(f"then run {command}")


def test_check_holdout_is_refused_while_a_run_works_in_the_repo(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    make_proven_set(rig, RIGHT)
    codes: list[int] = []

    def check_then_edit(request: BuilderRequest) -> BuilderResult:
        codes.append(check_holdout(rig))
        return edit(GOOD)(request)

    record = start(rig, StubBuilder([check_then_edit]), StubVerifier([review("PASS")]))

    assert (codes, record.state) == ([1], S.VERIFIED)
    shown = capsys.readouterr()
    assert shown.out == ""
    assert "repo widgets is locked by another run" in shown.err
    assert check_holdout(rig) == 0


def test_a_set_whose_path_is_on_the_base_is_red_everywhere(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    rig.push_upstream(HIDDEN, "exit 0\n", "the set is public")
    removes = f"--- a/{HIDDEN}\n+++ /dev/null\n@@ -1 +0,0 @@\n-exit 0\n"
    make_proven_set(rig, RIGHT, RIGHT + removes)

    assert check_holdout(rig) == 1
    assert capsys.readouterr().out == "base: red\nreference: red\nreference-2: red\n"


def test_a_set_without_a_patch_runs_and_status_says_that_it_is_not_proven(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    root = make_set(rig)
    assert check_holdout(rig) == 1
    assert capsys.readouterr().out == "base: red\nreference: none\n"
    before = len(rig.tier1_shas())

    def holdout_lines(run_id: str) -> list[str]:
        assert main(["status", run_id, "--home", str(rig.home)]) == 0
        return [line for line in capsys.readouterr().out.splitlines() if "not proven" in line]

    record = start(rig, StubBuilder([edit(GOOD)]), StubVerifier([review("PASS")]))
    assert record.state is S.VERIFIED
    assert rig.tier1_shas()[before:] == [record.head_sha] * 2
    (line,) = holdout_lines(record.run_id)
    assert SET in line

    (root / "reference.patch").write_text(RIGHT, encoding="utf-8")
    proven = start(rig, StubBuilder([edit(GOOD)]), StubVerifier([review("PASS")]))
    assert proven.state is S.VERIFIED
    assert holdout_lines(proven.run_id) == []


def test_a_run_remembers_a_pass_for_the_same_hash_and_base(rig: Rig) -> None:
    root = make_proven_set(rig, RIGHT)
    assert check_holdout(rig) == 0

    def runs_on_the_base() -> int:
        before = len(rig.tier1_shas())
        record = start(rig, StubBuilder([edit(GOOD)]), StubVerifier([review("PASS")]))
        assert record.state is S.VERIFIED
        return rig.tier1_shas()[before:].count(record.base_sha)

    assert runs_on_the_base() == 2, "check-holdout must not count as a pass"
    assert runs_on_the_base() == 0
    (root / "reference-2.patch").write_text(ALSO_RIGHT, encoding="utf-8")
    assert runs_on_the_base() == 3
    assert runs_on_the_base() == 0
    rig.push_upstream("src/other.txt", "x\n", "move the base")
    assert runs_on_the_base() == 3


def test_a_run_does_not_remember_a_set_that_failed(rig: Rig) -> None:
    make_proven_set(rig, WRONG)
    for _ in range(2):
        before = len(rig.tier1_shas())
        record = start(rig, StubBuilder([]))
        assert record.state is S.BLOCKED_BASELINE
        assert rig.tier1_shas()[before:] == [record.base_sha] * 2


def test_the_hash_covers_each_patch_and_stays_the_same_without_one(rig: Rig) -> None:
    root = make_set(rig)
    parts = ((root / "holdout.toml").read_bytes(), HIDDEN.encode(), CHECK.encode())
    plain = hashlib.sha256(b"".join(len(part).to_bytes(8, "big") + part for part in parts))
    hashes = [load_holdout_set(rig.home, "widgets", SET).sha256]
    assert hashes == [plain.hexdigest()]

    for name, patch in (
        ("reference.patch", RIGHT),
        ("reference.patch", WRONG),
        ("reference-2.patch", RIGHT),
        ("reference-2.patch", ALSO_RIGHT),
    ):
        (root / name).write_text(patch, encoding="utf-8")
        hashes.append(load_holdout_set(rig.home, "widgets", SET).sha256)
    assert len(set(hashes)) == 5


@pytest.mark.parametrize(
    "names",
    [
        ("reference-2.patch",),
        ("reference.patch", "reference-3.patch"),
        ("reference.patch", "reference-1.patch"),
        ("reference.patch", "reference-02.patch"),
    ],
)
def test_a_gap_in_the_patch_numbers_makes_the_set_malformed(
    rig: Rig, capsys: pytest.CaptureFixture[str], names: tuple[str, ...]
) -> None:
    root = make_set(rig)
    for name in names:
        (root / name).write_text(RIGHT, encoding="utf-8")

    assert check_holdout(rig) == 1
    shown = capsys.readouterr()
    assert shown.out == ""
    assert f"holdout set '{SET}'" in shown.err and "no gap" in shown.err
    builder = StubBuilder([edit(GOOD)])
    with pytest.raises(ConfigError, match=f"holdout set '{SET}'"):
        start(rig, builder)
    assert (builder.requests, rig.store.list_runs()) == ([], ())


def test_resume_repeats_a_check_that_did_not_finish(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    make_proven_set(rig, RIGHT)

    def stop(*args: object, **kwargs: object) -> None:
        raise SystemExit(137)

    with monkeypatch.context() as patched, pytest.raises(SystemExit):
        patched.setattr(engine, "apply_patch", stop)
        start(rig, StubBuilder([]), run_id="stopped")
    assert rig.store.get_run("stopped").state is S.BASELINE_CHECKING
    before = len(rig.tier1_shas())

    record = resume(rig, "stopped", StubBuilder([edit(GOOD)]))

    assert record.state is S.VERIFIED
    assert rig.tier1_shas()[before:].count(record.base_sha) == 2
    assert left_behind(rig) == []


@pytest.mark.parametrize("command", ["run", "check-holdout"])
def test_the_next_command_removes_what_a_killed_check_left(
    rig: Rig, orphans: list[int], command: str
) -> None:
    root = make_proven_set(rig, RIGHT)
    hold, held = rig.tmp / "hold", rig.tmp / "held.pid"
    tell = f"echo $$ > '{held}.tmp'; mv '{held}.tmp' '{held}'"
    wait = f"if [ -f '{hold}' ]; then {tell}; sleep 300; fi"
    commands = [["sh", "-c", wait], ["sh", HIDDEN]]
    (root / "holdout.toml").write_text(
        f"files = {json.dumps([HIDDEN])}\ncommands = {json.dumps(commands)}\n", encoding="utf-8"
    )
    # A holdout set must live below the home directory of each process.
    (rig.tmp / "cp-home").symlink_to(rig.tmp)
    hold.touch()
    argv = [str(spec_with(rig))] if command == "run" else ["widgets", SET]
    proc = control_plane(rig, command, *argv)
    wait_for(held.exists, proc)
    pid = int(held.read_text(encoding="utf-8"))
    orphans.append(pid)
    kill(proc)
    hold.unlink()
    assert len(list(rig.home.glob("hstack-holdout-*"))) == 1

    if command == "run":
        (stopped,) = rig.store.list_runs()
        resumed = resume(rig, stopped.run_id, StubBuilder([edit(GOOD)]))
        assert resumed.state is S.VERIFIED
    else:
        assert rig.store.list_runs() == ()
        assert check_holdout(rig) == 0

    assert left_behind(rig) == []
    assert list((rig.tmp / "cp-tmp").iterdir()) == []
    wait_for(lambda: not alive(pid))


def test_check_holdout_uses_the_branch_it_is_given(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    make_proven_set(rig, RIGHT)
    argv = ["check-holdout", "widgets", SET, "--home", str(rig.home), "--base-branch"]
    assert main([*argv, "main"]) == 0
    assert capsys.readouterr().out == "base: red\nreference: green\n"
    for wrong in ("no-such-branch", ""):
        assert main([*argv, wrong]) == 1
        assert capsys.readouterr().out == ""
