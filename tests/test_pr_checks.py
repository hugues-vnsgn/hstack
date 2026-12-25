import json
from pathlib import Path
from typing import Any

import pytest
from rig import TOKEN, Forge, Rig, StubBuilder, StubVerifier, edit, make_forge, make_rig, review

from factory.cli import main
from factory.engine import publish_verified_run, run_work_item
from factory.safe_output import SafeOutputError, check_pr_checks, merge_pr
from factory.types import RunRecord, RunState

S = RunState
PASSED = ("ci", "pass")
CANCELLED = ("test-macOS", "cancel")


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    return make_rig(tmp_path, monkeypatch)


@pytest.fixture
def forge(tmp_path: Path) -> Forge:
    return make_forge(tmp_path / "forge")


def answer(*checks: tuple[str, str]) -> dict[str, Any]:
    entries = [{"bucket": bucket, "name": name} for name, bucket in checks]
    return {"stdout": json.dumps(entries), "exit": 0}


def opened(rig: Rig) -> RunRecord:
    record = run_work_item(
        rig.spec(),
        hstack_home=rig.home,
        builder_driver=StubBuilder([edit(("src/app.txt", "hello world\n"))]),
        verifier_driver=StubVerifier([review()]),
    )
    publish_verified_run(record.run_id, str(record.head_sha), hstack_home=rig.home)
    return rig.store.get_run(record.run_id)


def merge(rig: Rig, run: RunRecord) -> int:
    return main(["merge", run.run_id, "--sha", str(run.head_sha), "--home", str(rig.home)])


def failures(rig: Rig, run: RunRecord) -> list[dict[str, Any]]:
    events: list[dict[str, Any]] = list(rig.store.get_events(run.run_id))
    return [event["detail"] for event in events if event["kind"] == "safe_output_failed"]


def check(forge: Forge, token: str = TOKEN) -> None:
    check_pr_checks("acme/widgets", 42, token, toolchain_path=forge.toolchain)


def refusal(forge: Forge, *checks: tuple[str, str], token: str = TOKEN) -> str:
    forge.plan(pr_checks=answer(*checks))
    with pytest.raises(SafeOutputError) as caught:
        check(forge, token)
    return str(caught.value)


def test_merge_refuses_a_cancelled_check_until_it_has_passed(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    run = opened(rig)
    rig.forge.plan(pr_checks=answer(PASSED, CANCELLED, ("lint", "pass")))
    message = "gh pr checks: 1 of 3 checks did not pass: 'test-macOS' (cancel)"
    capsys.readouterr()

    assert merge(rig, run) == 1
    assert capsys.readouterr().err == f"hstack: {message}\n"
    refused = rig.store.get_run(run.run_id)
    assert (refused.state, refused.pending_action) == (S.PR_OPENED, None)
    (failure,) = failures(rig, run)
    assert (failure["action"], failure["error"]) == ("pr_checks", message)
    assert "pr merge" not in rig.forge.gh_verbs()

    rig.forge.plan(pr_checks=answer(PASSED, ("test-macOS", "pass"), ("lint", "pass")))
    assert merge(rig, run) == 0
    assert rig.store.get_run(run.run_id).state is S.MERGED
    assert rig.forge.gh_verbs().count("pr merge") == 1


def test_merge_pr_refuses_a_cancelled_check_too(rig: Rig) -> None:
    run = opened(rig)
    rig.forge.plan(pr_checks=answer(PASSED, CANCELLED))
    with pytest.raises(SafeOutputError, match=r"'test-macOS' \(cancel\)"):
        merge_pr(run, rig.config(), rig.mirror, str(run.head_sha))
    assert "pr merge" not in rig.forge.gh_verbs()


@pytest.mark.parametrize(
    "checks",
    [
        (PASSED,),
        (PASSED, ("docs", "skipping")),
        (("docs", "skipping"), ("deploy", "skipping")),
    ],
)
def test_passed_and_skipped_checks_let_the_merge_go_on(
    forge: Forge, checks: tuple[tuple[str, str], ...]
) -> None:
    forge.plan(pr_checks=answer(*checks))
    check(forge)
    (call,) = forge.gh_calls()
    assert call["argv"] == ["pr", "checks", "42", "--repo=acme/widgets", "--json=name,bucket"]


@pytest.mark.parametrize("bucket", ["cancel", "fail", "pending"])
@pytest.mark.parametrize("passed_first", [True, False])
def test_a_passed_check_does_not_make_up_for_another_of_the_same_name(
    forge: Forge, bucket: str, passed_first: bool
) -> None:
    checks = [("test", "pass"), ("test", bucket)]
    message = refusal(forge, *(checks if passed_first else checks[::-1]))
    assert message == f"gh pr checks: 1 of 2 checks did not pass: 'test' ({bucket})"


def test_the_error_names_cancelled_then_failed_then_pending_checks_by_name(forge: Forge) -> None:
    message = refusal(
        forge,
        ("a-slow", "pending"),
        ("z-lint", "fail"),
        ("y-mac", "cancel"),
        PASSED,
        ("b-lint", "fail"),
        ("x-mac", "cancel"),
        ("docs", "skipping"),
    )
    assert message == (
        "gh pr checks: 5 of 7 checks did not pass: 'x-mac' (cancel), 'y-mac' (cancel), "
        "'b-lint' (fail), 'z-lint' (fail), 'a-slow' (pending)"
    )


def test_hundreds_of_pending_checks_do_not_hide_the_cancelled_one(forge: Forge) -> None:
    pending = [(f"shard-{number:03}", "pending") for number in range(400)]
    message = refusal(forge, *pending, CANCELLED)
    head = "gh pr checks: 401 of 401 checks did not pass: "
    assert message.startswith(f"{head}'test-macOS' (cancel), 'shard-000' (pending), ")
    assert len(message) == len(head) + 500


@pytest.mark.parametrize(
    ("step", "match"),
    [
        (
            {"stderr": "no checks reported on the 'x' branch\n", "exit": 1},
            "gh pr checks failed with exit 1: no checks reported on the 'x' branch",
        ),
        (
            {"stderr": "unknown flag: --json\n", "exit": 1},
            "gh pr checks failed with exit 1: unknown flag: --json",
        ),
        (answer(PASSED) | {"exit": 1}, "gh pr checks failed with exit 1: "),
    ],
)
def test_an_exit_code_other_than_zero_refuses_without_a_second_call(
    forge: Forge, step: dict[str, Any], match: str
) -> None:
    forge.plan(pr_checks=step)
    with pytest.raises(SafeOutputError, match=match):
        check(forge)
    assert forge.gh_verbs() == ["pr checks"]


@pytest.mark.parametrize(
    "stdout",
    ["", "ci\tpass\t1m\thttps://ci.example/1\n", "null", '{"name": "ci", "bucket": "pass"}', "[]"],
)
def test_an_answer_that_is_no_list_of_checks_refuses(forge: Forge, stdout: str) -> None:
    forge.plan(pr_checks={"stdout": stdout, "exit": 0})
    with pytest.raises(SafeOutputError, match="gh pr checks returned"):
        check(forge)


@pytest.mark.parametrize(
    "entry",
    [
        None,
        "ci",
        ["ci", "pass"],
        {"bucket": "pass"},
        {"name": None, "bucket": "pass"},
        {"name": 7, "bucket": "pass"},
        {"name": "odd"},
        {"name": "odd", "bucket": None},
        {"name": "odd", "bucket": ["pass"]},
        {"name": "odd", "bucket": ""},
        {"name": "odd", "bucket": "PASS"},
        {"name": "odd", "bucket": "stale"},
    ],
)
def test_one_invalid_entry_beside_a_passed_check_refuses(forge: Forge, entry: object) -> None:
    entries = [{"name": "ci", "bucket": "pass"}, entry]
    forge.plan(pr_checks={"stdout": json.dumps(entries), "exit": 0})
    with pytest.raises(SafeOutputError, match="gh pr checks returned"):
        check(forge)


@pytest.mark.parametrize("bucket", ["cancel", "stale"])
def test_a_check_name_cannot_break_the_line_or_show_the_token(forge: Forge, bucket: str) -> None:
    message = refusal(forge, (f"lint\r\n\x1b[31m\u2028{TOKEN}", bucket))
    assert message.isprintable()
    assert TOKEN not in message
    assert r"'lint\r\n\x1b[31m\u2028[REDACTED]'" in message


def test_the_token_is_removed_before_the_name_is_escaped_and_cut(forge: Forge) -> None:
    # `repr` doubles the backslash, so the token no longer matches in an escaped name.
    token = "opaque\\custom_9876543210"
    assert "9876543210" not in refusal(forge, (f"lint {token}", "cancel"), token=token)
    # The cut after 500 characters falls inside the token.
    assert "opaque" not in refusal(forge, ("x" * 485 + token, "cancel"), token=token)
