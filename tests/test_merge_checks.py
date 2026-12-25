"""Which answers of `gh pr checks` let `hstack merge` go on, seen in the CLI and the ledger."""

import json
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import pytest
from rig import (
    FAKE_GH,
    Rig,
    StubBuilder,
    StubVerifier,
    edit,
    make_rig,
    review,
    write_stub,
)

from factory.cli import main
from factory.engine import publish_verified_run, run_work_item
from factory.safe_output import SafeOutputError, merge_pr
from factory.types import RunRecord, RunState

OPAQUE_TOKEN = "opaque-forge-token-" + "9f8e7d6c5b4a39281706" * 6

# `gh pr checks` as in gh 2.106.0: the same buckets, exit codes and errors. Every other command goes
# to the fake of the repository. `old` is a gh before 2.50.0, which has no --json here.
CHECKS_PY = '''
import json, sys
from pathlib import Path

BUCKETS = {
    "SUCCESS": "pass", "SKIPPED": "skipping", "NEUTRAL": "skipping", "CANCELLED": "cancel",
    "ERROR": "fail", "FAILURE": "fail", "TIMED_OUT": "fail", "ACTION_REQUIRED": "fail",
}
FIELDS = {
    "bucket", "completedAt", "description", "event", "link", "name", "startedAt", "state",
    "workflow",
}
answer = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
args = sys.argv[4:]


def stop(code, out="", err=""):
    sys.stdout.write(out)
    sys.stderr.write(err)
    sys.exit(code)


fields = None
while args:
    name, equals, value = args.pop(0).partition("=")
    if name in ("--repo", "-R", "--json"):
        if name == "--json" and answer["old"]:
            stop(1, err="unknown flag: --json\\n\\nUsage:  gh pr checks [<number>] [flags]\\n")
        value = value if equals else args.pop(0)
        if name == "--json":
            fields = value.split(",")
    elif name == "--required":
        stop(1, err="no required checks reported on the 'work' branch\\n")
    elif name.startswith("-"):
        stop(1, err=f"unknown flag: {name}\\n")
unknown = sorted(set(fields or ()) - FIELDS)
if unknown:
    stop(1, err=f'Unknown JSON field: "{unknown[0]}"\\n')
if answer["text"] is not None:
    stop(0, out=answer["text"])
if not answer["checks"]:
    stop(1, err="no checks reported on the 'work' branch\\n")
checks = [
    dict.fromkeys(FIELDS, "") | {"name": n, "state": s, "bucket": BUCKETS.get(s, "pending")}
    for n, s in answer["checks"]
]
if fields is not None:
    stop(0, out=json.dumps([{field: check[field] for field in fields} for check in checks]) + "\\n")
for check in checks:
    shown = "fail" if check["bucket"] == "cancel" else check["bucket"]
    sys.stdout.write(f"{check['name']}\\t{shown}\\t1s\\thttps://ci.example/1\\t\\n")
found = {check["bucket"] for check in checks}
stop(1 if "fail" in found else 8 if "pending" in found else 0)
'''


@dataclass
class Bench:
    rig: Rig
    run: RunRecord
    capsys: pytest.CaptureFixture[str]

    @property
    def sha(self) -> str:
        assert self.run.head_sha is not None
        return self.run.head_sha

    def answer(
        self, *checks: tuple[str, str], text: str | None = None, old: bool = False
    ) -> None:
        """Say what `gh pr checks` finds: names with GitHub's states, or its output as it is."""
        path = self.rig.forge.root / "checks.json"
        path.write_text(json.dumps({"checks": checks, "text": text, "old": old}), encoding="utf-8")

    def merge(self) -> tuple[int, str]:
        self.capsys.readouterr()
        code = main(["merge", self.run.run_id, "--sha", self.sha, "--home", str(self.rig.home)])
        shown = self.capsys.readouterr()
        return code, shown.out if code == 0 else shown.err

    def failures(self) -> list[dict[str, Any]]:
        events = self.rig.store.get_events(self.run.run_id)
        return [event for event in events if event["kind"] == "safe_output_failed"]

    def pr_state(self) -> str:
        (pr,) = self.rig.forge.prs()
        return str(pr["state"])

    def refused(self) -> str:
        """Merge, see that nothing moved but one new event, and give the error of that event."""
        before = len(self.failures())
        code, shown = self.merge()
        assert code == 1, f"merged: {shown}"
        assert self.pr_state() == "OPEN"
        assert "pr merge" not in self.rig.forge.gh_verbs()
        run = self.rig.store.get_run(self.run.run_id)
        assert (run.state, run.pending_action) == (RunState.PR_OPENED, None)
        failures = self.failures()
        assert len(failures) == before + 1
        event = failures[-1]
        assert event["head_sha"] == self.sha
        assert event["detail"]["action"] == "pr_checks"
        error = event["detail"]["error"]
        assert isinstance(error, str) and error
        assert error in shown
        return error

    def merged(self) -> None:
        code, shown = self.merge()
        assert code == 0, shown
        assert self.pr_state() == "MERGED"
        assert self.rig.store.get_run(self.run.run_id).state is RunState.MERGED


@pytest.fixture
def bench(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> Bench:
    """A run with an open pull request, and a `gh` whose checks each test sets."""
    rig = make_rig(tmp_path, monkeypatch)
    record = run_work_item(
        rig.spec(),
        hstack_home=rig.home,
        builder_driver=StubBuilder([edit(("src/app.txt", "hello world\n"))]),
        verifier_driver=StubVerifier([review()]),
        run_id="checks01",
    )
    publish_verified_run(record.run_id, str(record.head_sha), hstack_home=rig.home)
    script = rig.forge.root / "checks.py"
    script.write_text(CHECKS_PY, encoding="utf-8")
    answer = rig.forge.root / "checks.json"
    python = f"exec '{sys.executable}' -I"
    write_stub(
        rig.forge.toolchain / "gh",
        f'if [ "$1 $2" = "pr checks" ]; then {python} \'{script}\' \'{answer}\' "$@"; fi\n'
        f"{python} '{FAKE_GH}' '{rig.forge.root}' \"$@\"\n",
    )
    return Bench(rig, rig.store.get_run(record.run_id), capsys)


def test_a_cancelled_check_stops_the_merge_until_it_ran_again(bench: Bench) -> None:
    bench.answer(("lint", "SUCCESS"), ("test-macOS", "CANCELLED"), ("docs", "SKIPPED"))
    error = bench.refused()
    assert "test-macOS" in error
    assert "lint" not in error and "docs" not in error
    assert "test-macOS" in bench.refused()

    bench.answer(("lint", "SUCCESS"), ("test-macOS", "SUCCESS"), ("docs", "SKIPPED"))
    bench.merged()


@pytest.mark.parametrize(
    "checks",
    [
        pytest.param([("test-macOS", "CANCELLED")], id="cancelled alone"),
        pytest.param([("test-macOS", "CANCELLED"), ("test-macOS", "SUCCESS")], id="one name twice"),
        pytest.param([("test-macOS", "FAILURE"), ("lint", "SUCCESS")], id="failed"),
        pytest.param([("lint", "SUCCESS"), ("test-macOS", "IN_PROGRESS")], id="pending"),
    ],
)
def test_the_merge_waits_for_every_check(bench: Bench, checks: list[tuple[str, str]]) -> None:
    bench.answer(*checks)
    error = bench.refused()
    assert "test-macOS" in error
    assert "lint" not in error


@pytest.mark.parametrize(
    "checks",
    [
        pytest.param([("lint", "SUCCESS"), ("a", "SKIPPED"), ("b", "NEUTRAL")], id="beside passed"),
        pytest.param([("a", "SKIPPED"), ("b", "NEUTRAL")], id="alone"),
    ],
)
def test_skipped_and_neutral_checks_pass(bench: Bench, checks: list[tuple[str, str]]) -> None:
    bench.answer(*checks)
    bench.merged()


def test_an_error_of_gh_stops_the_merge_and_is_shown(bench: Bench) -> None:
    bench.answer()
    assert "no checks reported" in bench.refused()
    bench.answer(("lint", "SUCCESS"), old=True)
    assert "unknown flag: --json" in bench.refused()


def test_an_answer_that_is_no_list_of_checks_stops_the_merge(bench: Bench) -> None:
    table = "lint\tpass\t1s\thttps://ci.example/1\t\n"
    for text in ("", table, "[]", "null", '{"name": "lint", "bucket": "pass"}'):
        bench.answer(text=text)
        bench.refused()


def test_an_entry_that_is_no_known_check_stops_the_merge(bench: Bench) -> None:
    good = {"name": "lint", "bucket": "pass"}
    for bad in (
        {"name": "test-macOS", "bucket": "stale"},
        {"name": "test-macOS", "bucket": ["pass"]},
        {"name": "test-macOS", "bucket": None},
        {"name": "test-macOS"},
        {"name": None, "bucket": "cancel"},
        "pass",
        None,
    ):
        bench.answer(text=json.dumps([good, bad]))
        bench.refused()


def test_a_long_list_starts_with_the_cancelled_checks_and_stays_short(bench: Bench) -> None:
    waiting = [(f"a-pending-shard-{number:03}", "QUEUED") for number in range(200)]
    failed = [(f"b-failed-shard-{number:03}", "FAILURE") for number in range(2)]
    cancelled = [(f"c-cancelled-shard-{number:03}", "CANCELLED") for number in range(2)]
    bench.answer(*waiting, *failed, *reversed(cancelled), ("lint", "SUCCESS"))
    error = bench.refused()
    assert len(error) < 1000
    places = [error.index(name) for name, _ in (*cancelled, *failed, waiting[0])]
    assert places == sorted(places)
    assert "204" in error


def test_a_check_name_cannot_write_to_the_terminal_or_show_the_token(bench: Bench) -> None:
    bench.rig.forge.plan(auth_token={"stdout": f"{OPAQUE_TOKEN}\n"})
    bench.answer(("mac\x1b[2J\rOS\nmerged PR #42", "CANCELLED"))
    error = bench.refused()
    assert "mac" in error
    assert error.isprintable()

    # A cut inside the token must not leave a readable part of it.
    parts = [OPAQUE_TOKEN[at : at + 12] for at in range(len(OPAQUE_TOKEN) - 11)]
    for before in (0, 60, 160, 420):
        bench.answer(("x" * before + OPAQUE_TOKEN, "CANCELLED"))
        error = bench.refused()
        assert not [part for part in parts if part in error]


def test_the_merge_step_itself_refuses_a_cancelled_check(bench: Bench) -> None:
    rig = bench.rig
    bench.answer(("lint", "SUCCESS"), ("test-macOS", "CANCELLED"))
    with pytest.raises(SafeOutputError, match="test-macOS"):
        merge_pr(bench.run, rig.config(), rig.mirror, bench.sha)
    assert bench.pr_state() == "OPEN"
    assert "pr merge" not in rig.forge.gh_verbs()
