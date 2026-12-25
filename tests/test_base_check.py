"""Which Tier 1 commands run on the base after a red head."""

import json
import shlex
from dataclasses import replace
from pathlib import Path
from typing import Any

import pytest
from rig import Rig, StubBuilder, StubVerifier, edit, make_rig, review
from test_resume import resume, stopped_before_tier1

from factory import engine, gates
from factory.engine import run_work_item
from factory.gates import run_tier1
from factory.types import CommandResult, RunRecord, RunState

S = RunState
APP = "src/app.txt"
GOOD = (APP, "hello world\n")
FORMAT, LINT, TESTS = (("sh", "step.sh", name) for name in ("format", "lint", "tests"))
ALL = ["format", "lint", "tests"]


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    """Each step logs its name and its commit, and fails if the app file holds `bad-<name>`."""
    made = make_rig(tmp_path, monkeypatch)
    script = f"echo \"$1 $(git rev-parse HEAD)\" >> '{made.tmp / 'steps.log'}'\n"
    made.push_upstream("step.sh", f'{script}! grep -q "bad-$1" {APP}\n', "add the steps")
    made.write_repo_config(tier1_commands=(FORMAT, LINT, TESTS))
    return made


def app(text: str) -> tuple[str, str]:
    return (APP, f"{text}\n")


def run(rig: Rig, *texts: str, allowed: tuple[str, ...] = ()) -> RunRecord:
    return run_work_item(
        rig.spec(allowed_failing_base_commands=allowed),
        hstack_home=rig.home,
        builder_driver=StubBuilder([edit(app(text)) for text in texts]),
        verifier_driver=StubVerifier([review()]),
    )


def steps_on(rig: Rig, sha: str | None) -> list[str]:
    lines = [line.split() for line in (rig.tmp / "steps.log").read_text().splitlines()]
    return [name for name, commit in lines if commit == sha]


def details(rig: Rig, record: RunRecord, gate: str) -> list[dict[str, Any]]:
    events: list[dict[str, Any]] = list(rig.store.get_events(record.run_id))
    return [event["detail"] for event in events if event["detail"].get("gate") == gate]


def test_the_base_check_stops_after_the_last_command_that_failed_on_the_head(rig: Rig) -> None:
    record = run(rig, "bad-lint", "hello world")

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 1)
    assert steps_on(rig, record.base_sha) == ["format", "lint"]
    (base,) = details(rig, record, "baseline_tier1")
    assert base["passed"] is True
    assert base["commands"] == ["sh step.sh format", "sh step.sh lint"]
    red, green = details(rig, record, "head_tier1")
    assert red["failed_commands"] == ["sh step.sh lint"]
    assert "failed_commands" not in green


@pytest.mark.parametrize(
    ("heads", "on_base"),
    [
        (("bad-lint", "bad-tests", "bad-tests again"), ["format", "lint", *ALL]),
        (("bad-lint", "bad-format", "bad-format bad-lint"), ["format", "lint"]),
        (("bad-format", "bad-lint", "bad-tests"), ["format", "format", "lint", *ALL]),
        (("bad-format bad-tests", "bad-lint", "bad-tests"), ALL),
    ],
    ids=["later", "earlier", "later each time", "covered by the first check"],
)
def test_a_later_red_head_checks_the_base_only_for_a_later_command(
    rig: Rig, heads: tuple[str, ...], on_base: list[str]
) -> None:
    record = run(rig, *heads)

    assert record.state is S.BLOCKED_CIRCUIT_BREAKER
    assert record.block_reason == "Tier 1 is red after 2 of 2 fix rounds"
    assert steps_on(rig, record.base_sha) == on_base


def test_a_test_that_needs_an_earlier_build_gets_it_on_the_base_too(rig: Rig) -> None:
    build = ("sh", "-c", "echo built > out.txt")
    test = ("sh", "-c", f"test -f out.txt && ! grep -q bad-tests {APP}")
    rig.write_repo_config(tier1_commands=(build, test, LINT))

    record = run(rig, "bad-tests", "hello world")

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 1)
    assert steps_on(rig, record.base_sha) == []


@pytest.mark.parametrize("red", ["bad-lint", "bad-format"])
def test_a_base_that_is_red_on_a_command_of_the_check_blocks_the_run(rig: Rig, red: str) -> None:
    rig.push_upstream(APP, f"{red}\n", "break main")

    record = run(rig, "still bad-lint")

    assert (record.state, record.fix_rounds_used) == (S.BLOCKED_BASELINE, 0)
    assert record.block_reason == f"Tier 1 is red on {record.base_sha}"
    assert steps_on(rig, record.base_sha) == ["format", "lint"]
    (base,) = details(rig, record, "baseline_tier1")
    assert base["passed"] is False


def test_a_later_base_check_that_is_red_blocks_the_run(rig: Rig) -> None:
    rig.push_upstream(APP, "bad-tests\n", "break main")

    record = run(rig, "bad-lint", "still bad-tests")

    assert (record.state, record.fix_rounds_used) == (S.BLOCKED_BASELINE, 1)
    assert steps_on(rig, record.base_sha) == ["format", "lint", *ALL]


def test_a_listed_command_keeps_the_full_check_before_the_builder(rig: Rig) -> None:
    rig.push_upstream(APP, "bad-lint\n", "break the lint")

    record = run(rig, "bad-tests", "hello world", allowed=("sh step.sh lint",))

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 1)
    assert steps_on(rig, record.base_sha) == ALL
    (base,) = details(rig, record, "baseline_tier1")
    assert base["commands"] == [f"sh step.sh {name}" for name in ALL]


def test_a_kill_during_the_base_check_resumes_with_the_same_commands(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    checks: list[int] = []

    def die_on_the_base(*args: Any, **kwargs: Any) -> Any:
        result = run_tier1(*args, **kwargs)
        checks.append(1)
        if len(checks) == 2:
            raise SystemExit(137)
        return result

    with monkeypatch.context() as patched, pytest.raises(SystemExit):
        patched.setattr(engine, "run_tier1", die_on_the_base)
        run(rig, "bad-lint")
    (crashed,) = rig.store.list_runs()
    assert (crashed.state, crashed.fix_rounds_used) == (S.TIER1_CHECKING, 0)
    assert details(rig, crashed, "baseline_tier1") == []

    resumed = resume(rig, crashed.run_id, StubBuilder([edit(GOOD)]))

    assert (resumed.state, resumed.fix_rounds_used) == (S.VERIFIED, 1)
    assert steps_on(rig, crashed.head_sha) == ALL
    assert steps_on(rig, crashed.base_sha) == ["format", "lint"] * 2


OLDER: dict[str, object] = {}
FULL: dict[str, object] = {"commands": [f"sh step.sh {name}" for name in ALL]}
PART: dict[str, object] = {"commands": ["sh step.sh format", "sh step.sh lint"]}
GONE: dict[str, object] = {"failed_commands": ["sh gone.sh", "sh step.sh format"]}
LINTED: dict[str, object] = {"failed_commands": ["sh step.sh lint"]}


@pytest.mark.parametrize(
    ("head", "base", "base_passed", "on_base"),
    [
        (OLDER, None, True, ALL),
        (OLDER, PART, True, ALL),
        (OLDER, FULL, True, []),
        (OLDER, OLDER, True, []),
        (GONE, None, True, ALL),
        (GONE, PART, True, ALL),
        (GONE, FULL, True, []),
        (LINTED, None, True, ["format", "lint"]),
        (LINTED, PART, True, []),
        (LINTED, PART, False, ["format", "lint"]),
        (LINTED, OLDER, True, []),
        (LINTED, OLDER, False, ["format", "lint"]),
    ],
)
def test_resume_reads_from_the_ledger_how_far_the_base_check_goes(
    rig: Rig,
    monkeypatch: pytest.MonkeyPatch,
    head: dict[str, object],
    base: dict[str, object] | None,
    base_passed: bool,
    on_base: list[str],
) -> None:
    record = stopped_before_tier1(rig, monkeypatch)

    def recorded(gate: str, sha: str | None, passed: bool, more: dict[str, object]) -> None:
        detail = {"gate": gate, "passed": passed, "summary": "Tier 1", **more}
        rig.store.record_event(record.run_id, "gate_result", head_sha=sha, detail=detail)

    if base is not None:
        recorded("baseline_tier1", record.base_sha, base_passed, base)
    recorded("head_tier1", record.head_sha, False, head)

    resumed = resume(rig, record.run_id, StubBuilder([edit(GOOD)]))

    assert (resumed.state, resumed.fix_rounds_used) == (S.VERIFIED, 1)
    assert steps_on(rig, record.head_sha) == []
    assert steps_on(rig, record.base_sha) == on_base


def test_of_two_commands_with_the_same_recorded_form_the_later_one_counts(rig: Rig) -> None:
    secrets = ("ghp_FirstBaseCheck0123456789abcdefghi", "ghp_OtherBaseCheck0123456789abcdefghi")
    first, second = ((*LINT, f"--token={secret}") for secret in secrets)
    rig.write_repo_config(tier1_commands=(first, TESTS, second, FORMAT))

    record = run(rig, "bad-tests", "bad-lint", "still bad-lint")

    assert record.state is S.BLOCKED_CIRCUIT_BREAKER
    assert steps_on(rig, record.base_sha) == ["lint", "tests", "lint", "tests", "lint"]
    _, last = details(rig, record, "baseline_tier1")
    one, _, other = last["commands"]
    assert one == other
    ledger = json.dumps(rig.store.get_events(record.run_id))
    assert all(secret not in ledger for secret in secrets)


def test_a_timeout_counts_as_failed_and_a_passed_flake_rerun_does_not(
    rig: Rig, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    checkout = tmp_path / "checkout"
    checkout.mkdir()
    (checkout / "test_a.py").touch()
    flaky, lint, slow, never = ("pytest",), ("lint", "a b"), ("slow",), ("never",)
    results = [
        CommandResult(flaky, 1, "FAILED test_a.py::test_a\n", "", 0.1, False),
        CommandResult(flaky, 0, "", "", 0.1, False),
        CommandResult(lint, 1, "", "", 0.1, False),
        CommandResult(slow, None, "", "", 0.1, True),
    ]
    monkeypatch.setattr(gates, "run_sandboxed_command", lambda *args: results.pop(0))
    config = rig.config()
    verification = replace(config.verification, tier1_commands=(flaky, lint, slow, never))

    result = run_tier1(checkout, verification, config.toolchain_path, 30)

    assert result.passed is False
    assert result.commands == ("pytest", "lint 'a b'", "slow")
    assert result.failed_commands == ("lint 'a b'", "slow")


def test_a_quoted_password_in_a_command_reaches_no_record_brief_or_draft(rig: Rig) -> None:
    secret = "Qk3vTz8mWp1xLr6dNb4s"
    script = f"export PASSWORD='{secret}'; sh step.sh lint"
    lint = ("sh", "-c", script, "lint", "--password", f"it's {secret}")
    rig.write_repo_config(tier1_commands=(FORMAT, lint, TESTS))
    rig.push_upstream(APP, "bad-lint\n", "break the lint")
    builder = StubBuilder([edit(app("bad-tests")), edit(GOOD)])
    verifier = StubVerifier([review()])

    record = run_work_item(
        rig.spec(allowed_failing_base_commands=(shlex.join(lint),)),
        hstack_home=rig.home,
        builder_driver=builder,
        verifier_driver=verifier,
    )

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 1)
    (base,) = details(rig, record, "baseline_tier1")
    assert "sh step.sh lint" in base["commands"][1]
    title, body = rig.store.load_pr_draft(record.run_id)
    briefs = [request.brief for request in builder.requests]
    briefs += [request.brief for request in verifier.requests]
    assert all("sh step.sh lint" in text for text in (*briefs, body))
    for text in (json.dumps(rig.store.get_events(record.run_id)), title, body, *briefs):
        assert secret not in text


def test_a_command_that_the_config_gained_checks_the_whole_base_of_a_listed_spec(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    rig.push_upstream(APP, "bad-lint\n", "break the lint")
    checks: list[int] = []

    def die_on_the_head(*args: Any, **kwargs: Any) -> Any:
        checks.append(1)
        if len(checks) == 2:
            raise SystemExit(137)
        return run_tier1(*args, **kwargs)

    with monkeypatch.context() as patched, pytest.raises(SystemExit):
        patched.setattr(engine, "run_tier1", die_on_the_head)
        run(rig, "bad-late", allowed=("sh step.sh lint",))
    (crashed,) = rig.store.list_runs()
    rig.write_repo_config(tier1_commands=(("sh", "step.sh", "late"), FORMAT, LINT, TESTS))
    builder = StubBuilder([edit(GOOD)])

    resumed = resume(rig, crashed.run_id, builder)

    assert (resumed.state, resumed.fix_rounds_used) == (S.VERIFIED, 1)
    assert steps_on(rig, crashed.base_sha) == [*ALL, "late", *ALL]
    assert "### `sh step.sh lint`" in builder.requests[0].brief


def test_the_base_event_lists_no_command_after_a_timeout(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    real = gates.run_sandboxed_command

    def lint_hangs_on_the_base(command: tuple[str, ...], checkout: Path, *args: Any) -> Any:
        if command == LINT and "bad-tests" not in (checkout / APP).read_text():
            return CommandResult(command, None, "", "", 30.0, True)
        return real(command, checkout, *args)

    monkeypatch.setattr(gates, "run_sandboxed_command", lint_hangs_on_the_base)

    record = run(rig, "bad-tests")

    assert (record.state, record.fix_rounds_used) == (S.BLOCKED_BASELINE, 0)
    (base,) = details(rig, record, "baseline_tier1")
    assert (base["passed"], base["commands"]) == (False, ["sh step.sh format", "sh step.sh lint"])
