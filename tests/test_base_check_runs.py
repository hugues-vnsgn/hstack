"""Which Tier 1 commands run on the base after a red head, seen in a log that they write."""

import json
import os
import shlex
import shutil
import signal
import subprocess
import sys
from dataclasses import dataclass
from itertools import groupby
from pathlib import Path
from typing import Any

import pytest
from rig import (
    BuilderAction,
    Rig,
    StubBuilder,
    StubVerifier,
    edit,
    git,
    make_rig,
    review,
    write,
    write_stub,
)

from factory import sandbox as sandbox_module
from factory.drivers import BuilderRequest
from factory.engine import resume_run, run_work_item
from factory.types import BuilderResult, RunRecord, RunState

S = RunState
RUN_ID = "heron001"
APP = "src/app.txt"
SECRET = "ghp_Heron0123456789abcdefABCDEF012345"
Command = tuple[str, ...]


def step(name: str, *more: str) -> Command:
    return ("sh", "step.sh", name, *more)


NAMES = ("build", "lint", "test", "docs")
STEPS = tuple(step(name) for name in NAMES)

# src/app.txt decides what each step does. `test` needs what `build` made in the same checkout.
# While `kill-at` holds "<step> <base or head>", that step kills hstack there, once.
STEP_SH = """name=$1
sha=$(git rev-parse HEAD)
where=head; [ "$sha" = "$(cat '{tmp}/base-sha')" ] && where=base
echo "$name $sha" >> '{tmp}/steps.log'
if [ "$(cat '{tmp}/kill-at' 2>/dev/null)" = "$name $where" ]; then
  rm '{tmp}/kill-at'
  kill -9 "$(cat '{tmp}/hstack.pid')"
  exit 1
fi
if grep -q "hang-$name" src/app.txt; then exec sleep 300; fi
if [ "$name" = build ]; then mkdir -p out && echo built > out/app; fi
if [ "$name" = test ] && ! [ -f out/app ]; then echo "nothing is built" >&2; exit 1; fi
if grep -q "flaky-$name" src/app.txt && ! [ -f "out/$name-ran" ]; then
  : > "out/$name-ran"
  echo "FAILED tests/test_greet.py::test_greet - flaky"
  exit 1
fi
if grep -q "no-$name" src/app.txt; then
  echo "FAILED tests/test_greet.py::test_greet - no $name here"
  exit 1
fi
"""

FRESH_PROCESS = """
import json, os, sys
from pathlib import Path
tests, sandbox, pid_file, home, spec, run_id, heads = sys.argv[1:]
sys.path.insert(0, tests)
from rig import StubBuilder, StubVerifier, edit
from factory import sandbox as sandbox_module
from factory.engine import run_work_item
Path(pid_file).write_text(str(os.getpid()))
sandbox_module.SANDBOX_EXEC = sandbox
run_work_item(
    Path(spec),
    hstack_home=Path(home),
    builder_driver=StubBuilder([edit(("src/app.txt", text)) for text in json.loads(heads)]),
    verifier_driver=StubVerifier([]),
    run_id=run_id,
)
"""


@dataclass
class Bench:
    rig: Rig
    builder: StubBuilder
    verifier: StubVerifier

    @property
    def base(self) -> str:
        return git(self.rig.upstream, "rev-parse", "HEAD")

    def set_base(self, app: str) -> None:
        if (self.rig.upstream / APP).read_text(encoding="utf-8") != app:
            self.rig.push_upstream(APP, app, "change the base")
        write(self.rig.tmp, "base-sha", self.base)

    def configure(
        self, *commands: Command, max_fix_rounds: int = 2, timeout_s: int | None = None
    ) -> None:
        self.rig.write_repo_config(tier1_commands=commands or STEPS)
        path = self.rig.home / "repos" / "widgets.toml"
        text = path.read_text(encoding="utf-8")
        text = text.replace("max_fix_rounds = 2", f"max_fix_rounds = {max_fix_rounds}")
        if timeout_s is not None:
            text = text.replace("max_worker_timeout_s = 120", f"max_worker_timeout_s = {timeout_s}")
        path.write_text(text, encoding="utf-8")

    def workers(self, *heads: str | BuilderAction) -> tuple[StubBuilder, StubVerifier]:
        """A builder that writes the next text in src/app.txt each time, and a content reviewer."""
        self.builder = StubBuilder(
            [edit((APP, head)) if isinstance(head, str) else head for head in heads]
        )
        self.verifier = StubVerifier([review()])
        return self.builder, self.verifier

    def run(self, *heads: str | BuilderAction, listed: tuple[str, ...] = ()) -> RunRecord:
        builder, verifier = self.workers(*heads)
        return run_work_item(
            self.rig.spec(allowed_failing_base_commands=listed),
            hstack_home=self.rig.home,
            builder_driver=builder,
            verifier_driver=verifier,
            run_id=RUN_ID,
        )

    def run_killed_at(self, name: str, where: str, *heads: str) -> RunRecord:
        """Run hstack in its own process until `name` kills it on the base or on a head."""
        write(self.rig.tmp, "kill-at", f"{name} {where}")
        own_tmp = self.rig.tmp / "hstack-tmp"
        own_tmp.mkdir()
        done = subprocess.run(
            [
                *(sys.executable, "-I", "-c", FRESH_PROCESS, str(Path(__file__).parent)),
                *(str(self.rig.tmp / "sandbox-exec"), str(self.rig.tmp / "hstack.pid")),
                *(str(self.rig.home), str(self.rig.spec()), RUN_ID, json.dumps(heads)),
            ],
            env=os.environ | {"TMPDIR": str(own_tmp)},
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            check=False,
        )
        assert done.returncode == -signal.SIGKILL, done.stdout + done.stderr
        record = self.rig.store.get_run(RUN_ID)
        assert record.state is S.TIER1_CHECKING
        return record

    def resume(self, *heads: str) -> RunRecord:
        builder, verifier = self.workers(*heads)
        return resume_run(
            RUN_ID, hstack_home=self.rig.home, builder_driver=builder, verifier_driver=verifier
        )

    def trace(self) -> list[tuple[str, list[str]]]:
        """Each commit that Tier 1 ran on, in order: "base" or "head", and the steps that ran.

        Two runs on the same commit without another between them are split at the first step.
        A step that runs again at once, as the flake rerun does, counts once.
        """
        log = self.rig.tmp / "steps.log"
        lines = log.read_text(encoding="utf-8").splitlines() if log.exists() else []
        found: list[tuple[str, list[str]]] = []
        for sha, group in groupby((line.split() for line in lines), key=lambda line: line[1]):
            where = "base" if sha == self.base else "head"
            found.append((where, []))
            for name, _ in group:
                steps = found[-1][1]
                if steps and name != steps[-1] and NAMES.index(name) < NAMES.index(steps[-1]):
                    steps = []
                    found.append((where, steps))
                if name not in steps[-1:]:
                    steps.append(name)
        return found

    def on_base(self) -> list[list[str]]:
        return [steps for where, steps in self.trace() if where == "base"]

    def details(self, gate: str) -> list[dict[str, Any]]:
        events = self.rig.store.get_events(RUN_ID)
        found = [e["detail"] for e in events if e["kind"] == "gate_result"]
        return [detail for detail in found if isinstance(detail, dict) and detail["gate"] == gate]

    def base_commands(self) -> list[list[Command]]:
        """What each check of the base says it ran."""
        return [argvs(detail["commands"]) for detail in self.details("baseline_tier1")]

    def failed_commands(self) -> list[list[Command]]:
        """What each red head says that failed on it."""
        return [
            argvs(detail["failed_commands"])
            for detail in self.details("head_tier1")
            if not detail["passed"]
        ]

    def record(self, gate: str, sha: str, **detail: object) -> None:
        """Write a gate event as another hstack process would have done."""
        self.rig.store.record_event(
            RUN_ID, "gate_result", head_sha=sha, detail={"gate": gate, **detail}
        )


def argvs(commands: Any) -> list[Command]:
    """The argv of each shell-quoted string. A command that ran twice may be there twice."""
    assert isinstance(commands, list)
    assert all(isinstance(command, str) for command in commands)
    return [tuple(shlex.split(command)) for command, _ in groupby(commands)]


def up_to(name: str) -> list[str]:
    return list(NAMES[: NAMES.index(name) + 1])


@pytest.fixture(scope="session")
def first_rig(tmp_path_factory: pytest.TempPathFactory) -> tuple[Rig, Path]:
    """One rig for all tests of a worker, and a copy of it. To make one takes about 1 s."""
    with pytest.MonkeyPatch.context() as patch:
        rig = make_rig(tmp_path_factory.mktemp("rig"), patch)
        write(rig.upstream, "tests/test_greet.py", "def test_greet() -> None: ...\n")
        rig.push_upstream("step.sh", STEP_SH.format(tmp=rig.tmp), "add the steps")
        # `hstack` repeats a failed command only for a test runner that it knows.
        write_stub(rig.forge.toolchain / "pytest", "exec sh step.sh test\n")
    copy = tmp_path_factory.mktemp("copy") / "rig"
    shutil.copytree(rig.tmp, copy, symlinks=True)
    return rig, copy


@pytest.fixture
def bench(first_rig: tuple[Rig, Path], monkeypatch: pytest.MonkeyPatch) -> Bench:
    """A fresh rig. It always has the same path, because files in it name that path."""
    rig, copy = first_rig
    while rig.tmp.exists():
        shutil.rmtree(rig.tmp, ignore_errors=True)
    shutil.copytree(copy, rig.tmp, symlinks=True)
    monkeypatch.setenv("HOME", str(rig.tmp))
    monkeypatch.setattr(sandbox_module, "SANDBOX_EXEC", str(rig.tmp / "sandbox-exec"))
    monkeypatch.delenv("GH_TOKEN", raising=False)
    monkeypatch.delenv("GITHUB_TOKEN", raising=False)
    made = Bench(rig, StubBuilder([]), StubVerifier([]))
    made.configure()
    made.set_base("hello\n")
    return made


@pytest.mark.parametrize(
    ("base", "rounds"),
    [
        pytest.param("hello", [("no-lint", "lint")], id="green tests are not checked"),
        pytest.param("no-test", [("no-lint", "lint")], id="a later red command is not seen"),
        pytest.param("hello", [("no-build", "build")], id="only the first command"),
        pytest.param("hello", [("no-build no-test", "test")], id="up to the last failed one"),
        pytest.param("hello", [("no-lint no-docs", "docs")], id="up to the last command"),
        pytest.param(
            "hello", [("no-lint", "lint"), ("no-lint again", None)], id="the same command again"
        ),
        pytest.param(
            "hello", [("no-test", "test"), ("no-lint no-build", None)], id="then earlier commands"
        ),
        pytest.param(
            "hello",
            [("no-lint", "lint"), ("no-build no-test", "test"), ("no-lint", None)],
            id="then a later command and then an earlier one",
        ),
        pytest.param(
            "hello",
            [("no-build", "build"), ("no-test", "test"), ("no-test again", None)],
            id="then a later command twice",
        ),
        pytest.param(
            "hello",
            [("no-build", "build"), ("no-lint", "lint"), ("no-docs", "docs")],
            id="a later command each time",
        ),
    ],
)
def test_the_base_runs_the_commands_up_to_the_last_one_that_failed_on_the_head(
    bench: Bench, base: str, rounds: list[tuple[str, str | None]]
) -> None:
    """Each round is the text that the builder writes, and the last step that must run on the base.

    None means that this head does not need another check of the base.
    """
    bench.set_base(f"{base}\n")
    bench.configure(max_fix_rounds=3)

    record = bench.run(*(f"{text}\n" for text, _ in rounds), "hello world\n")

    expected: list[tuple[str, list[str]]] = []
    for _, last in rounds:
        expected.append(("head", list(NAMES)))
        if last is not None:
            expected.append(("base", up_to(last)))
    assert bench.trace() == [*expected, ("head", list(NAMES))]
    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, len(rounds))
    assert bench.base_commands() == [[step(x) for x in steps] for steps in bench.on_base()]
    assert all(detail["passed"] is True for detail in bench.details("baseline_tier1"))
    assert bench.failed_commands() == [
        [step(name) for name in NAMES if f"no-{name}" in text] for text, _ in rounds
    ]


@pytest.mark.parametrize(
    ("base", "heads", "on_base"),
    [
        pytest.param("no-lint", ["no-lint"], ["lint"], id="the failed command"),
        pytest.param("no-build", ["no-lint"], ["lint"], id="an earlier command"),
        pytest.param("no-test", ["no-lint", "no-test"], ["lint", "test"], id="in round two"),
    ],
)
def test_a_red_base_still_blocks_the_run(
    bench: Bench, base: str, heads: list[str], on_base: list[str]
) -> None:
    bench.set_base(f"{base}\n")

    record = bench.run(*(f"{head} now\n" for head in heads), "hello world\n")

    assert (record.state, record.fix_rounds_used) == (S.BLOCKED_BASELINE, len(heads) - 1)
    assert record.block_reason == f"Tier 1 is red on {bench.base}"
    assert len(bench.builder.requests) == len(heads)
    seen = bench.on_base()
    if base == "no-build":
        # A check that stops at the first red command tells the same.
        assert seen in ([["build"]], [up_to("lint")])
    else:
        assert seen == [up_to(name) for name in on_base]
    assert bench.base_commands() == [[step(name) for name in steps] for steps in seen]
    assert [detail["passed"] for detail in bench.details("baseline_tier1")][-1] is False


def test_a_command_that_timed_out_counts_as_failed(bench: Bench) -> None:
    # Long enough that no other step times out on a busy Mac.
    bench.configure(timeout_s=20)

    record = bench.run("hang-lint\n", "hello world\n")

    assert record.state is S.VERIFIED
    assert bench.trace() == [
        ("head", up_to("lint")),
        ("base", up_to("lint")),
        ("head", list(NAMES)),
    ]
    assert bench.failed_commands() == [[step("lint")]]
    assert bench.base_commands() == [[step("build"), step("lint")]]


@pytest.mark.parametrize(
    ("head", "failed"),
    [
        pytest.param("no-lint flaky-test", ["lint"], id="passes in the rerun"),
        pytest.param("no-lint no-test", ["lint", "test"], id="fails in the rerun"),
    ],
)
def test_a_command_counts_as_failed_only_if_its_flake_rerun_fails(
    bench: Bench, head: str, failed: list[str]
) -> None:
    argv = {name: step(name) for name in NAMES} | {"test": ("pytest", "-q", "tests")}
    bench.configure(*argv.values())

    record = bench.run(f"{head}\n", "hello world\n")

    log = (bench.rig.tmp / "steps.log").read_text(encoding="utf-8").split()[::2]
    assert log[:5] == ["build", "lint", "test", "test", "docs"], "the head got no flake rerun"
    assert record.state is S.VERIFIED
    assert bench.on_base() == [up_to(failed[-1])]
    assert bench.failed_commands() == [[argv[name] for name in failed]]
    assert bench.base_commands() == [[argv[name] for name in up_to(failed[-1])]]


def test_commands_are_shell_quoted_and_hide_their_secrets(bench: Bench) -> None:
    lint = step("lint", f"--token={SECRET}")
    bench.configure(step("build", "two words", "$HOME"), lint, step("test"), step("docs"))

    record = bench.run("no-lint\n", "no-lint again\n", "hello world\n")

    assert record.state is S.VERIFIED
    assert bench.on_base() == [up_to("lint")]
    ((build, shown),) = bench.base_commands()
    assert build == step("build", "two words", "$HOME")
    assert shown[:3] == lint[:3]
    assert "[REDACTED]" in " ".join(shown[3:])
    assert bench.failed_commands() == [[shown], [shown]]
    assert SECRET not in json.dumps(bench.rig.store.get_events(RUN_ID), default=str)


def test_a_spec_with_listed_commands_checks_the_whole_base_before_the_builder(
    bench: Bench,
) -> None:
    bench.set_base("no-lint\n")
    before_builder: list[tuple[str, list[str]]] = []

    def first(request: BuilderRequest) -> BuilderResult:
        before_builder.extend(bench.trace())
        return edit((APP, "no-lint no-docs\n"))(request)

    record = bench.run(first, "no-test\n", "hello world\n", listed=("sh step.sh lint",))

    assert record.state is S.VERIFIED
    assert before_builder == [("base", list(NAMES))]
    assert bench.trace() == [("base", list(NAMES)), *[("head", list(NAMES))] * 3]
    assert bench.base_commands() == [list(STEPS)]
    (baseline,) = bench.details("baseline_tier1")
    assert baseline["passed"] is True
    assert [failure["command"] for failure in baseline["allowed_failures"]] == ["sh step.sh lint"]


@pytest.mark.parametrize("base", ["hello", "no-lint"], ids=["green base", "red base"])
@pytest.mark.parametrize("more", [(), (f"--token={SECRET}",)], ids=["plain", "with a secret"])
def test_a_run_killed_in_the_base_check_resumes_with_the_same_commands(
    bench: Bench, base: str, more: tuple[str, ...]
) -> None:
    bench.set_base(f"{base}\n")
    bench.configure(step("build"), step("lint", *more), step("test"), step("docs"))
    bench.run_killed_at("lint", "base", "no-lint now\n")

    record = bench.resume("hello world\n")

    red_head = [("head", list(NAMES)), *[("base", up_to("lint"))] * 2]
    if base == "hello":
        assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 1)
        assert bench.trace() == [*red_head, ("head", list(NAMES))]
    else:
        assert (record.state, record.fix_rounds_used) == (S.BLOCKED_BASELINE, 0)
        assert record.block_reason == f"Tier 1 is red on {bench.base}"
        assert bench.trace() == red_head
        assert bench.builder.requests == []


def test_a_run_killed_in_the_second_base_check_resumes_with_the_same_commands(
    bench: Bench,
) -> None:
    bench.run_killed_at("test", "base", "no-lint\n", "no-test\n")

    record = bench.resume("no-build\n", "hello world\n")

    # The kill took one of two rounds, so the third red head may use the last one.
    assert record.fix_rounds_used == 2
    assert record.block_reason == "Tier 1 is red after 2 of 2 fix rounds"
    assert bench.trace() == [
        ("head", list(NAMES)),
        ("base", up_to("lint")),
        ("head", list(NAMES)),
        ("base", up_to("test")),
        ("base", up_to("test")),
        ("head", list(NAMES)),
    ]


def test_a_recorded_red_base_never_starts_a_fix_round(bench: Bench) -> None:
    """The run ended after it recorded the red base and before it blocked."""
    bench.set_base("no-lint\n")
    bench.run_killed_at("lint", "base", "no-lint now\n")
    commands = ["sh step.sh build", "sh step.sh lint"]
    summary = "Tier 1 FAIL"
    bench.record("baseline_tier1", bench.base, passed=False, summary=summary, commands=commands)

    record = bench.resume("hello world\n")

    assert record.state is S.BLOCKED_BASELINE
    assert record.block_reason == f"Tier 1 is red on {bench.base}"
    assert bench.builder.requests == []


@pytest.mark.parametrize("old_base", [False, True], ids=["head only", "head and base"])
def test_events_of_an_older_hstack_count_as_a_full_check(bench: Bench, old_base: bool) -> None:
    head = str(bench.run_killed_at("build", "head", "no-lint\n").head_sha)
    bench.record("head_tier1", head, passed=False, summary="Tier 1 FAIL\n- `lint`: exit 1")
    if old_base:
        bench.record("baseline_tier1", bench.base, passed=True, summary="Tier 1 PASS")

    record = bench.resume("no-docs\n", "hello world\n")

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 2)
    on_base = [] if old_base else [("base", list(NAMES))]
    assert bench.trace() == [("head", ["build"]), *on_base, *[("head", list(NAMES))] * 2]
    if not old_base:
        assert bench.base_commands() == [list(STEPS)]


def test_briefs_and_the_pr_draft_do_not_tell_of_the_base_check(bench: Bench) -> None:
    record = bench.run("no-lint\n", "hello world\n")

    assert bench.on_base() == [up_to("lint")]
    red, green = bench.details("head_tier1")
    first, fix = (request.brief for request in bench.builder.requests)
    (reviewed,) = (request.brief for request in bench.verifier.requests)
    _, draft = bench.rig.store.load_pr_draft(RUN_ID)
    # The fix round still sees the result of every command on the head.
    assert all(f"`sh step.sh {name}`: exit" in red["summary"] for name in NAMES)
    assert red["summary"] in fix
    assert green["summary"] in reviewed
    assert f"Tier 1 PASS, run in a sandboxed depth-1 checkout of `{record.head_sha}`" in draft
    known = {*first.splitlines(), *red["summary"].splitlines()}
    added = [line for line in fix.splitlines() if line not in known]
    verification = draft.partition("## Verification")[2].splitlines()
    assert [line for line in (*added, *verification) if "base" in line.lower()] == []
    for text in (first, fix, reviewed, draft):
        assert "Red base checks" not in text
        assert "failed_commands" not in text
    assert bench.base not in first + fix + reviewed
