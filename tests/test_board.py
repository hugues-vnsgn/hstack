import os
import subprocess
import sys
from dataclasses import asdict, replace
from datetime import UTC, datetime, timedelta
from pathlib import Path

import pytest
from rig import TOKEN
from test_store import PR_URL, SHA_B, make_attempt, make_run, running

from factory.board import board, events_since, pid_alive, run_detail
from factory.store import RepoLock, SqliteRunStore
from factory.types import RunState, WorkerBeat

STARTED = datetime(2026, 12, 18, 10, 1, tzinfo=UTC)
S = RunState


@pytest.fixture
def ledger(tmp_path: Path) -> SqliteRunStore:
    return SqliteRunStore(tmp_path / "home")


def start(ledger: SqliteRunStore) -> None:
    ledger.create_run(replace(make_run(), state=S.EXECUTING))
    ledger.start_attempt(running(make_attempt()))


def beat(ledger: SqliteRunStore, activity: str | None = None, pid: int = 4242) -> datetime:
    ledger.beat_attempt("run0001", 1, WorkerBeat(pid=pid, last_activity=activity))
    seen = ledger.get_liveness("run0001")[1].heartbeat_at
    assert seen is not None
    return datetime.fromisoformat(seen)


def test_the_board_shows_a_live_run_with_its_latest_attempt(ledger: SqliteRunStore) -> None:
    start(ledger)
    ledger.record_event("run0001", "gate_result")
    beat_at = beat(ledger, "Edit src/app.txt")
    now = beat_at + timedelta(seconds=4)
    with RepoLock(ledger.home, "widgets"):
        shown = board(ledger, now, lambda pid: pid == 4242)
    assert shown == {
        "generated_at": now.isoformat(),
        "events_cursor": 1,
        "runs": [
            {
                "run_id": "run0001",
                "repo_id": "widgets",
                "work_item_id": "wi-1",
                "state": "EXECUTING",
                "review": "cross-vendor",
                "pr_url": None,
                "repo_busy": True,
                "next": None,
                "attempt": {
                    "attempt_id": 1,
                    "role": "builder",
                    "driver": "claude",
                    "model": "claude-opus-5-5",
                    "effort": "high",
                    "status": "running",
                    "liveness": "live",
                    "last_activity": "Edit src/app.txt",
                    "heartbeat_at": beat_at.isoformat(timespec="microseconds"),
                    "age_s": 4.0,
                },
            }
        ],
    }


def test_the_board_and_the_detail_mark_a_same_vendor_run(ledger: SqliteRunStore) -> None:
    ledger.create_run(
        replace(make_run(), verifier_vendor="anthropic", allow_same_vendor_verifier=True)
    )
    now = datetime.now(UTC)
    (shown,) = board(ledger, now, lambda _: True)["runs"]
    assert shown["review"] == "same-vendor"
    assert run_detail(ledger, "run0001", now, lambda _: True)["review"] == "same-vendor"


@pytest.mark.parametrize(
    ("age_s", "alive", "expected"),
    [(30.0, True, "live"), (30.001, True, "stale"), (1.0, False, "stale")],
)
def test_a_running_attempt_goes_stale_when_its_beat_ages_or_its_pid_dies(
    ledger: SqliteRunStore, age_s: float, alive: bool, expected: str
) -> None:
    start(ledger)
    now = beat(ledger) + timedelta(seconds=age_s)
    (run,) = board(ledger, now, lambda _: alive)["runs"]
    assert run["attempt"] is not None
    assert run["attempt"]["liveness"] == expected
    detail = run_detail(ledger, "run0001", now, lambda _: alive)
    assert detail["attempts"][0]["liveness"] == expected


@pytest.mark.parametrize(
    ("state", "command"),
    [
        (S.BASELINE_CHECKING, "hstack resume run0001"),
        (S.EXECUTING, "hstack resume run0001"),
        (S.TIER1_CHECKING, "hstack resume run0001"),
        (S.VERIFIED, f"hstack publish run0001 --sha {SHA_B}"),
    ],
)
def test_a_run_has_no_next_command_while_its_repo_is_busy(
    ledger: SqliteRunStore, state: RunState, command: str
) -> None:
    ledger.create_run(replace(make_run(), state=state, head_sha=SHA_B))

    def shown() -> tuple[bool, str | None]:
        (run,) = board(ledger, STARTED, lambda _: True)["runs"]
        detail = run_detail(ledger, "run0001", STARTED, lambda _: True)
        assert (detail["repo_busy"], detail["next"]) == (run["repo_busy"], run["next"])
        return run["repo_busy"], run["next"]

    with RepoLock(ledger.home, "widgets"):
        assert shown() == (True, None)
    with RepoLock(ledger.home, "gadgets"):
        assert shown() == (False, command)


def test_a_final_run_keeps_its_advice_while_its_repo_is_busy(ledger: SqliteRunStore) -> None:
    ledger.create_run(replace(make_run(), state=S.FAILED_WORKER))
    with RepoLock(ledger.home, "widgets"):
        detail = run_detail(ledger, "run0001", STARTED, lambda _: True)
    assert detail["repo_busy"]
    assert detail["next"] is not None
    assert detail["next"].startswith("this run is final. Read the blocker")


@pytest.mark.parametrize(("age_s", "expected"), [(30, "live"), (31, "stale")])
def test_an_attempt_with_no_beat_yet_ages_from_its_start(
    ledger: SqliteRunStore, age_s: int, expected: str
) -> None:
    start(ledger)
    (run,) = board(ledger, STARTED + timedelta(seconds=age_s), lambda _: False)["runs"]
    assert run["attempt"] is not None
    assert (run["attempt"]["liveness"], run["attempt"]["age_s"]) == (expected, age_s)
    assert run["attempt"]["heartbeat_at"] is None


def test_the_latest_attempt_wins_and_a_finished_one_has_no_liveness(
    ledger: SqliteRunStore,
) -> None:
    ledger.create_run(replace(make_run(), state=S.VERIFIED, head_sha=SHA_B))
    ledger.record_attempt(make_attempt())
    ledger.record_attempt(make_attempt(role="verifier"))
    (run,) = board(ledger, STARTED, lambda _: True)["runs"]
    attempt = run["attempt"]
    assert attempt is not None
    assert (attempt["attempt_id"], attempt["role"], attempt["status"]) == (2, "verifier", "done")
    assert (attempt["liveness"], attempt["age_s"]) == (None, None)
    assert run["next"] == f"hstack publish run0001 --sha {SHA_B}"


def test_the_board_holds_only_the_runs_that_can_still_move(ledger: SqliteRunStore) -> None:
    for state in S:
        ledger.create_run(replace(make_run(state.replace("_", "-")), state=state))
    shown = board(ledger, STARTED, lambda _: True)["runs"]
    assert all(run["attempt"] is None for run in shown)
    assert set(S) - {run["state"] for run in shown} == {
        S.MERGED,
        S.BLOCKED_BASELINE,
        S.BLOCKED_DIFF_GATE,
        S.BLOCKED_CIRCUIT_BREAKER,
        S.BLOCKED_PR_DRIFTED,
        S.FAILED_WORKER,
        S.ABORTED,
    }


def test_run_detail_holds_what_status_prints(ledger: SqliteRunStore) -> None:
    run = replace(make_run(), state=S.VERIFIED, head_sha=SHA_B, pr_url=PR_URL, fix_rounds_used=1)
    ledger.create_run(run)
    ledger.record_attempt(make_attempt())
    ledger.record_attempt(make_attempt(role="verifier"))
    ledger.save_pr_draft("run0001", "Greet the whole world", "Body")
    detail = run_detail(ledger, "run0001", STARTED, lambda _: True)
    assert detail["pr_draft_title"] == "Greet the whole world"
    assert [(a["attempt_id"], a["verdict"], a["head_sha"]) for a in detail["attempts"]] == [
        (1, None, SHA_B),
        (2, "PASS", SHA_B),
    ]
    printed = {"state", "work_item_id", "repo_id", "base_branch", "base_sha", "branch_name"}
    printed |= {"run_id", "head_sha", "fix_rounds_used", "pending_action", "override_sha"}
    printed |= {"block_reason"}
    assert printed <= detail.keys()
    assert {key: value for key, value in detail.items() if key in printed} == {
        key: value for key, value in asdict(run).items() if key in printed
    }
    assert (detail["pr_url"], detail["next"]) == (PR_URL, f"hstack publish run0001 --sha {SHA_B}")


@pytest.mark.parametrize(
    ("activity", "shown"),
    [
        ("Edit {clone}/src/cli.ts", "Edit src/cli.ts"),
        ("Edit {clone}/my src/cli.ts", "Edit my src/cli.ts"),
        ("Read {clone}-old/notes.md", "Read {clone}-old/notes.md"),
        ("Read /backup{clone}/notes.md", "Read /backup{clone}/notes.md"),
        ("Read /etc/hosts", "Read /etc/hosts"),
        ("Bash", "Bash"),
    ],
)
def test_the_last_activity_names_a_path_inside_the_clone(
    ledger: SqliteRunStore, activity: str, shown: str
) -> None:
    start(ledger)
    clone = make_run().clone_path
    now = beat(ledger, activity.format(clone=clone))
    (run,) = board(ledger, now, lambda _: True)["runs"]
    (attempt,) = run_detail(ledger, "run0001", now, lambda _: True)["attempts"]
    assert run["attempt"] is not None
    assert run["attempt"]["last_activity"] == shown.format(clone=clone)
    assert attempt["last_activity"] == shown.format(clone=clone)
    kept = ledger.get_liveness("run0001")[1].last_activity
    assert kept == activity.format(clone=clone)


def test_no_secret_leaves_through_any_view(ledger: SqliteRunStore) -> None:
    run = replace(make_run(), state=S.EXECUTING, block_reason=f"stopped near {TOKEN}")
    ledger.create_run(run)
    ledger.start_attempt(running(make_attempt()))
    now = beat(ledger, f"Read /tmp/{TOKEN}/notes.md")
    ledger.record_event("run0001", "gate_result", detail={"findings": [{"message": TOKEN}]})
    views = [
        board(ledger, now, lambda _: True),
        run_detail(ledger, "run0001", now, lambda _: True),
        events_since(ledger, 0),
    ]
    for view in views:
        assert TOKEN not in str(view)
        assert "[REDACTED]" in str(view)


def test_events_can_be_followed_from_the_board_page_by_page(ledger: SqliteRunStore) -> None:
    ledger.create_run(make_run())
    ledger.record_event("run0001", "gate_result")
    cursor = board(ledger, STARTED, lambda _: True)["events_cursor"]
    assert events_since(ledger, cursor) == {"events_cursor": cursor, "events": []}
    for number in range(60):
        ledger.record_event("run0001", "gate_result", detail={"number": number})
    seen: list[object] = []
    while page := events_since(ledger, cursor)["events"]:
        seen += [event["detail"] for event in page]
        cursor = events_since(ledger, cursor)["events_cursor"]
    assert seen == [{"number": number} for number in range(60)]


def test_a_pid_is_alive_until_its_process_ends() -> None:
    child = subprocess.Popen([sys.executable, "-c", "input()"], stdin=subprocess.PIPE)
    assert pid_alive(child.pid)
    child.communicate(b"\n")
    assert not pid_alive(child.pid)
    assert pid_alive(os.getpid())
    assert pid_alive(1)
