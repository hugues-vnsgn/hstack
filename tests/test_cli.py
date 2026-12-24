import json
import os
import signal
import subprocess
import sys
import time
import tomllib
from pathlib import Path
from typing import Any

import pytest
from rig import (
    PR_URL,
    TOKEN,
    Rig,
    StubBuilder,
    StubVerifier,
    claude_only,
    claude_verifier,
    edit,
    make_rig,
    review,
)
from test_store import _create_old_ledger, copies, make_attempt, running

from factory import cli, engine, sandbox
from factory.cli import main
from factory.engine import run_work_item
from factory.store import SqliteRunStore, acquire_repo_lock, utc_now
from factory.types import VALID_TRANSITIONS, RunRecord, RunState, WorkerBeat

GOOD = ("src/app.txt", "hello world\n")

CLAUDE_STUB = """#!{python} -I
import json, os, sys
if sys.argv[1:2] == ["--version"]:
    print("claude 2.1.348")
    sys.exit(0)
brief = sys.stdin.read()
with open({log!r}, "a", encoding="utf-8") as log:
    log.write(json.dumps({{"argv": sys.argv[1:], "cwd": os.getcwd(), "brief": brief}}) + "\\n")
with open("src/app.txt", "w", encoding="utf-8") as handle:
    handle.write("hello world\\n")
print(json.dumps({{
    "type": "result",
    "subtype": "success",
    "is_error": False,
    "result": "done",
    "total_cost_usd": 0.12,
    "num_turns": 2,
    "session_id": "sess-claude-1",
    "permission_denials": [],
}}))
"""

AGY_STUB = """#!{python} -I
import json, os, sys
if sys.argv[1:2] == ["--version"]:
    print("agy 1.6.0")
    sys.exit(0)
with open({log!r}, "a", encoding="utf-8") as log:
    log.write(json.dumps({{"argv": sys.argv[1:2], "cwd": os.getcwd()}}) + "\\n")
if sys.argv[1:2] == ["usage"]:
    groups = [{{"name": "Gemini Models", "buckets": [{{"id": "g", "remaining_fraction": 1.0}}]}}]
    print(json.dumps({{"command": {{"data": {{"groups": groups}}}}}}))
    sys.exit(0)
print(json.dumps({{
    "event": "result",
    "conversation_id": "conv-agy-1",
    "result": {{
        "status": "SUCCESS",
        "denied_actions": [],
        "structured_output": {{"verdict": "PASS", "findings": [], "unchecked": []}},
    }},
}}))
"""


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    return make_rig(tmp_path, monkeypatch)


def use_drivers(
    monkeypatch: pytest.MonkeyPatch, builder: StubBuilder, verifier: StubVerifier
) -> None:
    monkeypatch.setattr(engine, "make_builder_driver", lambda name, **_: builder)
    monkeypatch.setattr(engine, "make_verifier_driver", lambda name, **_: verifier)


def run_cli(*args: str) -> int:
    return main(list(args))


def test_run_status_publish_and_merge_through_the_cli(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    use_drivers(monkeypatch, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    home = str(rig.home)

    assert run_cli("run", str(rig.spec()), "--home", home) == 0
    (record,) = rig.store.list_runs()
    shown = capsys.readouterr().out
    assert f"run         {record.run_id}\n" in shown
    assert "state       VERIFIED\n" in shown
    assert f"next        hstack publish {record.run_id} --sha {record.head_sha}\n" in shown
    assert rig.forge.gh_verbs() == ["auth token"]

    assert run_cli("status", "--home", home) == 0
    listing = capsys.readouterr().out.splitlines()
    assert listing[0].split() == ["RUN", "STATE", "REVIEW", "WORK", "ITEM", "CREATED"]
    assert listing[1].split()[:4] == [record.run_id, "VERIFIED", "cross-vendor", "wi-1"]

    assert run_cli("status", record.run_id, "--home", home) == 0
    detail = capsys.readouterr().out
    assert "review      cross-vendor\n" in detail
    assert "   1 builder  claude-opus-5-5 high done at " in detail
    assert f"   2 verifier gemini-4-neon high done PASS at {record.head_sha}" in detail
    assert "pr draft    Greet the whole world\n" in detail

    assert run_cli("publish", record.run_id, "--sha", str(record.head_sha), "--home", home) == 0
    assert capsys.readouterr().out == f"opened PR #42 {PR_URL} at {record.head_sha}\n"
    assert rig.store.get_run(record.run_id).state is RunState.PR_OPENED

    assert run_cli("status", record.run_id, "--home", home) == 0
    opened_detail = capsys.readouterr().out
    assert f"pr          {PR_URL}\n" in opened_detail
    assert f"next        hstack merge {record.run_id} --sha {record.head_sha}\n" in opened_detail

    rig.forge.plan(
        pr_view={
            "stdout": json.dumps(
                {"number": 42, "url": PR_URL, "state": "OPEN", "headRefOid": record.head_sha}
            )
        },
        pr_checks={"exit": 0},
        pr_merge={"exit": 0},
    )
    assert run_cli("merge", record.run_id, "--sha", str(record.head_sha), "--home", home) == 0
    assert capsys.readouterr().out == f"merged PR #42 {PR_URL} at {record.head_sha}\n"
    assert rig.store.get_run(record.run_id).state is RunState.MERGED


def test_status_reads_hstack_home_from_the_environment(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.setenv("HSTACK_HOME", str(rig.home))
    assert run_cli("status") == 0
    assert capsys.readouterr().out == f"no runs under {rig.home}\n"
    assert not (rig.home / "ledger.db").exists()


def test_the_command_that_upgrades_the_ledger_says_so_once_on_stderr(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    ledger = SqliteRunStore(tmp_path.resolve() / "home")
    _create_old_ledger(ledger, 3)
    status = ("status", "--home", str(ledger.home))
    for board in (("--json",), ("run0001", "--json"), ("--watch",)):
        assert run_cli(*status, *board) == 1
    assert "upgraded" not in capsys.readouterr().err
    assert copies(ledger) == {}

    assert run_cli(*status, "run0001") == 0
    first = capsys.readouterr()
    assert first.err == (
        f"hstack: upgraded ledger {ledger.path} from schema version 3 to 4; "
        f"the old ledger is kept at {ledger.path}.v3-backup\n"
    )
    assert run_cli(*status, "run0001") == 0
    assert capsys.readouterr() == (first.out, "")


def test_a_blocked_run_exits_one_and_names_the_blocker(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    use_drivers(monkeypatch, StubBuilder([edit()]), StubVerifier([]))
    assert run_cli("run", str(rig.spec()), "--home", str(rig.home)) == 1
    shown = capsys.readouterr().out
    assert "state       FAILED_WORKER\n" in shown
    assert "blocker     builder left no diff\n" in shown
    assert "next        this run is final." in shown
    assert "hstack resume" not in shown


FINAL = "this run is final. "
NEXT_STEPS = {
    RunState.BLOCKED_BASELINE: FINAL + "Read the blocker. Fix the failing [setup] command "
    'or holdout set, or make Tier 1 green on main (see "Fix a red base" in docs/FACTORY.md), '
    "then hstack run {spec}",
    RunState.BLOCKED_BUILDER_QUOTA: "hstack resume {run_id}",
    RunState.BLOCKED_DIFF_GATE: FINAL + "Read the blocker for each broken rule and path, "
    "and the builder attempts in {attempts}. Narrow the work item, or for a protected-path "
    "rule list an intended path in allowed_protected_paths, then hstack run {spec}",
    RunState.BLOCKED_CIRCUIT_BREAKER: FINAL + "Read the blocker and the attempts in "
    "{attempts}. Split or clarify the work item, check the holdout set if it stayed red, or raise "
    "[budgets] in the repo config if the builder ran out of budget or time, then hstack run {spec}",
    RunState.BLOCKED_VERIFIER_UNAVAILABLE: "hstack resume {run_id} (owner only: "
    'hstack override-verifier {run_id} --sha {head_sha} --reason "<text>")',
    RunState.BLOCKED_PR_DRIFTED: FINAL + "The PR head no longer matches head_sha, so "
    "hstack merge refuses it. Read the blocker and check the PR on GitHub. For more "
    "changes, write a new work item and hstack run it",
    RunState.FAILED_WORKER: FINAL + "Read the blocker and the last builder attempt in "
    "{attempts}. Fix the cause, then hstack run {spec}",
    RunState.ABORTED: FINAL + "It ended without a merge, and the blocker names the cause. "
    "To try again, hstack run {spec}",
}
RESUMABLE = {RunState.BLOCKED_BUILDER_QUOTA, RunState.BLOCKED_VERIFIER_UNAVAILABLE}


def seed_run(
    rig: Rig, state: RunState, *, block_reason: str = "stopped", spec_path: Path | None = None
) -> str:
    run_id = f"stop-{state.lower().replace('_', '-')}"
    now = utc_now()
    rig.store.create_run(
        RunRecord(
            run_id=run_id,
            work_item_id="wi-1",
            repo_id="widgets",
            spec_path=str(spec_path or rig.spec()),
            spec_sha256="a" * 64,
            base_branch="main",
            base_sha="1" * 40,
            branch_name="hstack/wi-1-stop",
            clone_path=str(rig.home / "work" / run_id),
            head_sha="2" * 40,
            builder_vendor="anthropic",
            verifier_vendor="google",
            state=state,
            block_reason=block_reason,
            pending_action=None,
            fix_rounds_used=0,
            override_sha=None,
            pr_number=42,
            pr_url=PR_URL,
            created_at=now,
            updated_at=now,
        )
    )
    return run_id


def test_status_shows_a_same_vendor_pass_as_advice(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    claude_only(rig)
    use_drivers(monkeypatch, StubBuilder([edit(GOOD)]), claude_verifier(review()))
    home = str(rig.home)
    assert run_cli("run", str(rig.spec()), "--home", home) == 0
    shown = capsys.readouterr().out
    (record,) = rig.store.list_runs()
    advice = "same-vendor, so a PASS is advice only: no second vendor checks this run"
    assert f"review      {advice}\n" in shown
    reviewed = "   2 verifier claude-opus-5-6 high done PASS (same-vendor, advice only) at "
    assert f"{reviewed}{record.head_sha}\n" in shown
    assert run_cli("status", "--home", home) == 0
    listing = capsys.readouterr().out.splitlines()
    assert listing[1].split()[:3] == [record.run_id, "VERIFIED", "same-vendor"]


def next_line(shown: str) -> str:
    (line,) = [line for line in shown.splitlines() if line.startswith("next ")]
    return line


@pytest.mark.parametrize("state", sorted(NEXT_STEPS))
def test_status_names_the_true_next_step_for_each_stopped_state(
    rig: Rig, state: RunState, capsys: pytest.CaptureFixture[str]
) -> None:
    run_id = seed_run(rig, state)
    home = str(rig.home)
    assert run_cli("status", run_id, "--home", home) == 0
    hint = NEXT_STEPS[state].format(
        run_id=run_id,
        head_sha="2" * 40,
        spec=rig.spec(),
        attempts=f"{rig.home}/runs/{run_id}/attempts/",
    )
    shown = capsys.readouterr().out
    assert f"next        {hint}\n" in shown
    line = next_line(shown)
    assert ("override-verifier" in line) == ("owner only:" in line)

    if state in RESUMABLE:
        assert hint.startswith(f"hstack resume {run_id}")
    else:
        assert "hstack resume" not in hint
        assert run_cli("resume", run_id, "--home", home) == 1
        assert "non-resumable" in capsys.readouterr().err


def test_a_setup_failure_on_base_points_at_the_setup_command(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    reason = "[setup] failed on base: npm ci --prefer-offline exited 7"
    run_id = seed_run(rig, RunState.BLOCKED_BASELINE, block_reason=reason)
    assert run_cli("status", run_id, "--home", str(rig.home)) == 0
    shown = capsys.readouterr().out
    assert f"blocker     {reason}\n" in shown
    assert "Fix the failing [setup] command" in next_line(shown)


def test_the_next_line_quotes_a_spec_path_with_spaces(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    spec = rig.home / "my specs" / "wi 1.md"
    spec.parent.mkdir()
    spec.write_bytes(rig.spec().read_bytes())
    run_id = seed_run(rig, RunState.ABORTED, spec_path=spec)
    assert run_cli("status", run_id, "--home", str(rig.home)) == 0
    assert next_line(capsys.readouterr().out).endswith(f"hstack run '{spec}'")


def seed_live_run(rig: Rig, activity: str) -> str:
    run_id = seed_run(rig, RunState.EXECUTING, block_reason="")
    rig.store.start_attempt(running(make_attempt(run_id)))
    rig.store.beat_attempt(run_id, 1, WorkerBeat(os.getpid(), activity))
    return run_id


def test_status_json_prints_the_board_or_one_run(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    home = str(rig.home)
    assert run_cli("status", "--json", "--home", home) == 0
    empty = json.loads(capsys.readouterr().out)
    assert (empty["runs"], empty["events_cursor"]) == ([], 0)
    assert not (rig.home / "ledger.db").exists()

    run_id = seed_live_run(rig, "Edit src/app.txt")
    assert run_cli("status", "--json", "--home", home) == 0
    (shown,) = json.loads(capsys.readouterr().out)["runs"]
    resume = f"hstack resume {run_id}"
    assert (shown["run_id"], shown["state"], shown["next"]) == (run_id, "EXECUTING", resume)
    assert shown["attempt"]["liveness"] == "live"

    assert run_cli("status", run_id, "--json", "--home", home) == 0
    detail = json.loads(capsys.readouterr().out)
    assert (detail["branch_name"], detail["next"]) == ("hstack/wi-1-stop", resume)
    assert detail["attempts"][0]["last_activity"] == "Edit src/app.txt"

    assert run_cli("status", "ghost", "--json", "--home", home) == 1
    assert "hstack: no run ghost in" in capsys.readouterr().err


def test_status_never_tells_the_owner_to_resume_while_the_engine_works(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    run_id = seed_run(rig, RunState.BASELINE_CHECKING, block_reason="")
    with acquire_repo_lock(rig.home, "widgets"):
        assert run_cli("status", run_id, "--home", str(rig.home)) == 0
        assert "resume" not in capsys.readouterr().out
        assert run_cli("resume", run_id, "--home", str(rig.home)) == 1
        assert "is locked by another run" in capsys.readouterr().err
    assert run_cli("status", run_id, "--home", str(rig.home)) == 0
    assert next_line(capsys.readouterr().out) == f"next        hstack resume {run_id}"


def close(rig: Rig, run_id: str, reason: str = "not needed") -> int:
    return run_cli("close", run_id, "--reason", reason, "--home", str(rig.home))


def board_runs(rig: Rig, capsys: pytest.CaptureFixture[str]) -> list[str]:
    capsys.readouterr()
    assert run_cli("status", "--json", "--home", str(rig.home)) == 0
    return [run["run_id"] for run in json.loads(capsys.readouterr().out)["runs"]]


@pytest.mark.parametrize(
    "state", sorted(s for s in RunState if VALID_TRANSITIONS[s] and s is not RunState.PR_OPENED)
)
def test_close_ends_a_run_that_can_still_move_and_takes_it_off_the_board(
    rig: Rig, state: RunState, capsys: pytest.CaptureFixture[str]
) -> None:
    run_id = seed_run(rig, state)
    assert board_runs(rig, capsys) == [run_id]

    assert close(rig, run_id, f" replaced by wi-2, see {TOKEN} ") == 0
    reason = "closed by the owner: replaced by wi-2, see [REDACTED]"
    shown = capsys.readouterr().out
    assert "state       ABORTED\n" in shown
    assert f"blocker     {reason}\n" in shown
    assert next_line(shown).startswith(f"next        {FINAL}It ended without a merge")

    assert board_runs(rig, capsys) == []
    assert rig.store.get_run(run_id).block_reason == reason
    (event,) = rig.store.get_events(run_id)
    assert (event["from_state"], event["to_state"]) == (state, RunState.ABORTED)
    assert event["detail"] == {"reason": reason}
    assert rig.forge.gh_verbs() == []


def test_close_sends_a_run_with_a_pending_action_to_resume(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    run_id = seed_run(rig, RunState.VERIFIED)
    rig.store.set_pending_action(run_id, "push", head_sha="2" * 40)
    before = rig.store.get_run(run_id)
    assert close(rig, run_id) == 1
    assert capsys.readouterr().err == (
        f"hstack: run {run_id} has pending action push; run `hstack resume {run_id}`\n"
    )
    assert rig.store.get_run(run_id) == before


def test_close_sends_a_run_with_an_open_pr_to_github(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    run_id = seed_run(rig, RunState.PR_OPENED)
    assert close(rig, run_id) == 1
    assert capsys.readouterr().err == (
        f"hstack: run {run_id} is PR_OPENED; close its PR on GitHub, "
        f"then run `hstack resume {run_id}`\n"
    )
    assert rig.store.get_run(run_id).state is RunState.PR_OPENED


@pytest.mark.parametrize("state", sorted(s for s in RunState if not VALID_TRANSITIONS[s]))
def test_close_refuses_a_run_that_already_ended(
    rig: Rig, state: RunState, capsys: pytest.CaptureFixture[str]
) -> None:
    run_id = seed_run(rig, state)
    before = rig.store.get_run(run_id)
    assert close(rig, run_id) == 1
    assert capsys.readouterr().err == (
        f"hstack: run {run_id} is already final in state {state}; nothing to close\n"
    )
    assert rig.store.get_run(run_id) == before


def test_a_closed_run_can_no_longer_be_published(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    run_id = seed_run(rig, RunState.VERIFIED)
    assert close(rig, run_id) == 0
    argv = ["publish", run_id, "--sha", "2" * 40, "--home", str(rig.home)]
    assert run_cli(*argv) == 1
    assert "ABORTED" in capsys.readouterr().err
    assert rig.forge.gh_verbs() == []
    assert list(rig.origin_branches()) == ["main"]


def dead_pid() -> int:
    child = subprocess.Popen([sys.executable, "-c", ""])
    child.wait()
    return child.pid


def test_status_text_drops_control_characters_and_secrets(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    reason = f"bad path \x1b[2Ja\nnext        hstack merge x {TOKEN}"
    run_id = seed_run(rig, RunState.BLOCKED_DIFF_GATE, block_reason=reason)
    assert run_cli("status", run_id, "--home", str(rig.home)) == 0
    shown = capsys.readouterr().out
    assert "blocker     bad path [2Ja next        hstack merge x [REDACTED]\n" in shown
    assert "this run is final" in next_line(shown)


def test_watch_redraws_the_live_column_until_ctrl_c(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    run_id = seed_live_run(rig, "Edit \x1b[2Jsrc/app.txt")
    seed_run(rig, RunState.ABORTED)
    pauses: list[float] = []

    def pause(seconds: float) -> None:
        pauses.append(seconds)
        if len(pauses) == 2:
            raise KeyboardInterrupt
        rig.store.beat_attempt(run_id, 1, WorkerBeat(dead_pid(), "Read notes.md"))

    monkeypatch.setattr(time, "sleep", pause)
    assert run_cli("status", "--watch", "--home", str(rig.home)) == 0
    assert pauses == [2, 2]
    shown = capsys.readouterr().out
    assert "\x1b" not in shown
    _, header, first, _, again, second = shown.splitlines()
    for titles in (header, again):
        assert " ".join(titles.split()) == (
            "RUN STATE REVIEW WORK ITEM BUSY LIVE ATTEMPT AGE LAST ACTIVITY"
        )
    shown_run = [run_id, "EXECUTING", "cross-vendor", "wi-1", "no", "live", "1", "builder"]
    assert first.split()[:8] == shown_run
    assert first.endswith("Edit [2Jsrc/app.txt")
    assert second.split()[5] == "stale"
    assert second.endswith("Read notes.md")


def test_ctrl_c_ends_a_real_watch_with_no_traceback(rig: Rig) -> None:
    run_id = seed_live_run(rig, "Edit src/app.txt")
    watch = subprocess.Popen(
        [sys.executable, "-I", "-m", "factory", "--home", str(rig.home), "status", "--watch"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        preexec_fn=lambda: signal.signal(signal.SIGINT, signal.default_int_handler),
    )
    assert watch.stdout is not None
    assert any(run_id in watch.stdout.readline() for _ in range(3))
    watch.send_signal(signal.SIGINT)
    assert watch.communicate(timeout=10)[1] == ""
    assert watch.returncode == 0


def test_version_prints_the_package_version(capsys: pytest.CaptureFixture[str]) -> None:
    pyproject = Path(__file__).resolve().parent.parent / "pyproject.toml"
    declared = tomllib.loads(pyproject.read_text(encoding="utf-8"))["project"]["version"]
    assert main(["--version"]) == 0
    assert capsys.readouterr().out == f"hstack {declared}\n"


def test_runtime_errors_exit_one_with_a_message(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    home = str(rig.home)
    assert run_cli("status", "ghost", "--home", home) == 1
    assert "hstack: no run ghost in" in capsys.readouterr().err
    assert run_cli("run", str(rig.tmp / "missing.md"), "--home", home) == 1
    assert "cannot read spec" in capsys.readouterr().err

    use_drivers(monkeypatch, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    assert run_cli("run", str(rig.spec()), "--home", home) == 0
    (record,) = rig.store.list_runs()
    capsys.readouterr()
    assert run_cli("publish", record.run_id, "--sha", record.base_sha, "--home", home) == 1
    assert "does not match" in capsys.readouterr().err
    assert rig.forge.gh_verbs() == ["auth token"]


@pytest.mark.parametrize(
    "argv",
    [
        [],
        ["auto-merge", "run1"],
        ["init-repo", "widgets"],
        ["run"],
        ["status", "../escape"],
        ["status", "a/b"],
        ["publish", "run1"],
        ["publish", "run1", "--sha", "abc123"],
        ["publish", "../escape", "--sha", "a" * 40],
        ["doctor", "--repo", "../escape"],
        ["resume"],
        ["resume", "../escape"],
        ["override-verifier", "run1"],
        ["override-verifier", "run1", "--sha", "a" * 40],
        ["override-verifier", "run1", "--sha", "short", "--reason", "ok"],
        ["override-verifier", "run1", "--sha", "a" * 40, "--reason", "   "],
        ["override-verifier", "run1", "--sha", "a" * 40, "--reason", "a\nb"],
        ["close"],
        ["close", "run1"],
        ["close", "../escape", "--reason", "ok"],
        ["close", "run1", "--reason", "   "],
        ["close", "run1", "--reason", "a\nb"],
        ["merge", "run1"],
        ["merge", "run1", "--sha", "abc123"],
        ["merge", "../escape", "--sha", "a" * 40],
        ["ingest"],
        ["ingest", "gitlab", "widgets", "1"],
        ["ingest", "gh"],
        ["ingest", "gh", "widgets"],
        ["ingest", "gh", "../escape", "1"],
        ["ingest", "gh", "widgets", "0"],
        ["ingest", "gh", "widgets", "-1"],
        ["ingest", "gh", "widgets", "01"],
        ["ingest", "gh", "widgets", "abc"],
        ["ingest", "gh", "widgets", "1" + "0" * 10],
        ["status", "--bogus"],
        ["status", "--json", "--watch"],
        ["status", "run1", "--watch"],
    ],
)
def test_invalid_arguments_exit_two(
    argv: list[str], tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    assert main([*argv, "--home", str(tmp_path)] if argv else argv) == 2
    assert "usage: hstack" in capsys.readouterr().err
    assert not (tmp_path / "runs").exists()
    assert not (tmp_path / "ledger.db").exists()


def test_help_exits_zero(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["--help"]) == 0
    assert "usage: hstack" in capsys.readouterr().out


def test_python_dash_m_factory_lists_exact_eleven_commands(tmp_path: Path) -> None:
    proc = subprocess.run(
        [sys.executable, "-I", "-m", "factory", "--help"],
        cwd=tmp_path,
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr
    commands = [
        line.split()[0]
        for line in proc.stdout.splitlines()
        if line.startswith("    ") and not line.startswith("     ")
    ]
    assert commands == [
        "run",
        "status",
        "publish",
        "doctor",
        "resume",
        "override-verifier",
        "merge",
        "close",
        "ingest",
        "mcp",
        "check-holdout",
    ]


def test_home_works_before_and_after_the_command_and_expands_the_user(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    use_drivers(monkeypatch, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    monkeypatch.setenv("HOME", str(rig.tmp))
    monkeypatch.chdir(rig.tmp)
    tilde = f"~/{rig.home.name}"
    assert run_cli("--home", tilde, "run", str(rig.spec())) == 0
    (record,) = rig.store.list_runs()
    capsys.readouterr()
    for argv in (["--home", tilde, "status"], ["status", "--home", tilde]):
        assert run_cli(*argv) == 0
        assert record.run_id in capsys.readouterr().out
    assert run_cli("--home", "/nowhere", "status", "--home", str(rig.home)) == 0
    assert record.run_id in capsys.readouterr().out
    assert not (rig.tmp / "~").exists()


def test_errors_are_redacted_on_stderr(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    leaky = rig.tmp / f"token={TOKEN}" / "wi-1.md"
    assert run_cli("run", str(leaky), "--home", str(rig.home)) == 1
    err = capsys.readouterr().err
    assert err.startswith("hstack: ")
    assert "token=[REDACTED]" in err
    assert TOKEN not in err


@pytest.mark.parametrize("error", [OSError, ValueError])
def test_unexpected_os_and_value_errors_exit_one_redacted(
    rig: Rig,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    error: type[Exception],
) -> None:
    def explode(*args: Any, **kwargs: Any) -> None:
        raise error(f"disk on fire near {TOKEN}")

    monkeypatch.setattr(cli, "run_work_item", explode)
    assert run_cli("run", str(rig.spec()), "--home", str(rig.home)) == 1
    err = capsys.readouterr().err
    assert err == "hstack: disk on fire near [REDACTED]\n"


def test_status_survives_a_missing_pr_draft_but_publish_fails_closed(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    use_drivers(monkeypatch, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    home = str(rig.home)
    assert run_cli("run", str(rig.spec()), "--home", home) == 0
    (record,) = rig.store.list_runs()
    (rig.home / "runs" / record.run_id / "pr-draft.json").unlink()
    capsys.readouterr()

    assert run_cli("status", record.run_id, "--home", home) == 0
    shown = capsys.readouterr().out
    assert "pr draft    (missing)\n" in shown
    assert f"next        hstack publish {record.run_id} --sha {record.head_sha}\n" in shown

    assert run_cli("publish", record.run_id, "--sha", str(record.head_sha), "--home", home) == 1
    assert "no PR draft" in capsys.readouterr().err
    assert rig.forge.gh_verbs() == ["auth token"]
    assert rig.store.get_run(record.run_id).state is RunState.VERIFIED


def test_override_verifier_and_resume_and_doctor_commands_end_to_end(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    home = str(rig.home)
    use_drivers(
        monkeypatch, StubBuilder([edit(GOOD)]), StubVerifier([review(None, status="timeout")])
    )
    assert run_cli("run", str(rig.spec()), "--home", home) == 1
    (blocked,) = rig.store.list_runs()
    assert blocked.state is RunState.BLOCKED_VERIFIER_UNAVAILABLE
    out = capsys.readouterr().out
    assert "override-verifier" in out

    assert (
        run_cli(
            "override-verifier",
            blocked.run_id,
            "--sha",
            str(blocked.head_sha),
            "--reason",
            "manual owner review",
            "--home",
            home,
        )
        == 0
    )
    overridden_out = capsys.readouterr().out
    assert "state       VERIFIED\n" in overridden_out
    assert f"override    {blocked.head_sha}\n" in overridden_out

    assert run_cli("publish", blocked.run_id, "--sha", str(blocked.head_sha), "--home", home) == 0
    capsys.readouterr()

    rig.forge.plan(
        pr_view={
            "stdout": json.dumps(
                {"number": 42, "url": PR_URL, "state": "MERGED", "headRefOid": "f" * 40}
            )
        }
    )
    assert run_cli("resume", blocked.run_id, "--home", home) == 1
    drifted_out = capsys.readouterr().out
    assert "state       BLOCKED_PR_DRIFTED\n" in drifted_out

    use_drivers(
        monkeypatch,
        StubBuilder([edit(GOOD, status="blocked", quota_exhausted=True), edit(GOOD)]),
        StubVerifier([review("PASS")]),
    )
    assert run_cli("run", str(rig.spec()), "--home", home) == 1
    quota_run = next(r for r in rig.store.list_runs() if r.state is RunState.BLOCKED_BUILDER_QUOTA)
    capsys.readouterr()
    assert run_cli("resume", quota_run.run_id, "--home", home) == 0
    assert "state       VERIFIED\n" in capsys.readouterr().out
    verified_quota = rig.store.get_run(quota_run.run_id)
    assert verified_quota.head_sha is not None

    rig.store.set_pending_action(
        verified_quota.run_id, "pr_create", head_sha=verified_quota.head_sha
    )
    assert run_cli("status", verified_quota.run_id, "--home", home) == 0
    pending_out = capsys.readouterr().out
    assert "pending     pr_create\n" in pending_out
    assert f"next        hstack resume {verified_quota.run_id}\n" in pending_out
    rig.forge.plan(
        pr_list={
            "stdout": json.dumps(
                [
                    {
                        "number": 42,
                        "url": PR_URL,
                        "state": "OPEN",
                        "headRefOid": verified_quota.head_sha,
                    }
                ]
            )
        }
    )
    assert run_cli("resume", verified_quota.run_id, "--home", home) == 0
    assert "state       PR_OPENED\n" in capsys.readouterr().out


def test_doctor_command_exits_zero_when_healthy_and_one_when_failing(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    logs = {name: rig.tmp / f"{name}-doc.jsonl" for name in ("claude", "agy")}
    for name, stub in (("claude", CLAUDE_STUB), ("agy", AGY_STUB)):
        binary = rig.forge.toolchain / name
        binary.write_text(stub.format(python=sys.executable, log=str(logs[name])))
        binary.chmod(0o755)
    monkeypatch.setattr(sandbox, "SANDBOX_EXEC", "sandbox-exec")

    assert run_cli("doctor", "--repo", "widgets", "--home", str(rig.home)) == 0
    healthy = capsys.readouterr().out
    assert "doctor: PASS\n" in healthy
    assert "PASS  repo:widgets" in healthy
    assert "PASS  sqlite_ledger" in healthy

    assert run_cli("--home", str(rig.tmp / "no-repos"), "doctor") == 1
    failing = capsys.readouterr().out
    assert "doctor: FAIL\n" in failing
    assert "FAIL  repos" in failing


def test_cli_imports_m1_json_runs_transparently(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    m1_run = run_work_item(
        rig.spec(),
        hstack_home=rig.home,
        store=rig.json_store,
        builder_driver=StubBuilder([edit(GOOD)]),
        verifier_driver=StubVerifier([review("PASS")]),
        run_id="ecd80f1a",
    )
    assert not (rig.home / "ledger.db").exists()
    home = str(rig.home)

    assert run_cli("status", "ecd80f1a", "--home", home) == 0
    out = capsys.readouterr().out
    assert "run         ecd80f1a\n" in out
    assert "state       VERIFIED\n" in out
    assert (rig.home / "ledger.db").exists()

    assert run_cli("publish", "ecd80f1a", "--sha", str(m1_run.head_sha), "--home", home) == 0
    assert capsys.readouterr().out == f"opened PR #42 {PR_URL} at {m1_run.head_sha}\n"


def test_cli_subprocess_status_and_doctor(rig: Rig) -> None:
    proc = subprocess.run(
        [sys.executable, "-I", "-m", "factory", "status", "--home", str(rig.home)],
        cwd=rig.tmp,
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr
    assert f"no runs under {rig.home}" in proc.stdout

    doc = subprocess.run(
        [sys.executable, "-I", "-m", "factory", "--home", str(rig.tmp / "empty"), "doctor"],
        cwd=rig.tmp,
        capture_output=True,
        text=True,
        check=False,
    )
    assert doc.returncode == 1
    assert "doctor: FAIL" in doc.stdout


def test_real_drivers_run_the_toolchain_binaries_end_to_end(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    logs = {name: rig.tmp / f"{name}-calls.jsonl" for name in ("claude", "agy")}
    for name, stub in (("claude", CLAUDE_STUB), ("agy", AGY_STUB)):
        binary = rig.forge.toolchain / name
        binary.write_text(stub.format(python=sys.executable, log=str(logs[name])))
        binary.chmod(0o755)
    token = rig.tmp / "empty-home" / ".gemini" / "antigravity-cli" / "antigravity-oauth-token"
    token.parent.mkdir(parents=True)
    token.write_text("{}", encoding="utf-8")
    monkeypatch.setenv("HOME", str(rig.tmp / "empty-home"))
    home = str(rig.home)

    assert run_cli("--home", home, "run", str(rig.spec())) == 0
    (record,) = rig.store.list_runs()
    assert record.state is RunState.VERIFIED
    assert f"next        hstack publish {record.run_id} --sha {record.head_sha}\n" in (
        capsys.readouterr().out
    )
    (build,) = [json.loads(line) for line in logs["claude"].read_text().splitlines()]
    assert build["cwd"] == record.clone_path
    assert "Greet the whole world" in build["brief"]
    agy_calls = [json.loads(line) for line in logs["agy"].read_text().splitlines()]
    assert [call["argv"][:1] for call in agy_calls] == [["usage"], ["-p"]]
    assert all(call["cwd"] != record.clone_path for call in agy_calls)
    assert rig.forge.gh_verbs() == ["auth token"]

    assert run_cli("--home", home, "status", record.run_id) == 0
    detail = capsys.readouterr().out
    assert "review      cross-vendor\n" in detail
    assert "   1 builder  claude-opus-5-5 high done at " in detail
    assert f"   2 verifier gemini-4-neon high done PASS at {record.head_sha}" in detail

    assert run_cli("--home", home, "publish", record.run_id, "--sha", str(record.head_sha)) == 0
    assert capsys.readouterr().out == f"opened PR #42 {PR_URL} at {record.head_sha}\n"
    assert rig.store.get_run(record.run_id).state is RunState.PR_OPENED
    assert rig.origin_branches()[record.branch_name] == record.head_sha
