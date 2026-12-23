import fcntl
import hashlib
import itertools
import json
import os
import signal
import sqlite3
import stat
import subprocess
import sys
import threading
from collections.abc import Callable
from dataclasses import asdict, fields, replace
from pathlib import Path
from typing import Any

import pytest

from factory.store import (
    JsonRunStore,
    RepoLock,
    RepoLockedError,
    SqliteRunStore,
    StoreError,
    TransitionError,
    acquire_repo_lock,
    check_run_id,
    import_json_runs,
)
from factory.types import AttemptLiveness, AttemptRecord, RunRecord, RunState, WorkerBeat

Store = JsonRunStore | SqliteRunStore
S = RunState
SHA_A = "a" * 40
SHA_B = "b" * 40
SHA_C = "c" * 40
T0 = "2026-12-18T10:00:00.000000+00:00"
T1 = "2026-12-18T10:05:00.000000+00:00"
PR_URL = "https://github.com/acme/widgets/pull/7"


def make_run(run_id: str = "run0001", created_at: str = T0) -> RunRecord:
    return RunRecord(
        run_id=run_id,
        work_item_id="wi-1",
        repo_id="widgets",
        spec_path="/specs/wi-1.md",
        spec_sha256="c" * 64,
        base_branch="main",
        base_sha=SHA_A,
        branch_name=f"hstack/wi-1-{run_id[:8]}",
        clone_path=f"/home/.hstack/work/{run_id}",
        head_sha=None,
        builder_vendor="anthropic",
        verifier_vendor="google",
        state=RunState.INTAKE,
        block_reason=None,
        pending_action=None,
        fix_rounds_used=0,
        override_sha=None,
        pr_number=None,
        pr_url=None,
        created_at=created_at,
        updated_at=created_at,
    )


def make_attempt(run_id: str = "run0001", role: str = "builder") -> AttemptRecord:
    builder = role == "builder"
    return AttemptRecord(
        attempt_id=0,
        run_id=run_id,
        role="builder" if builder else "verifier",
        driver="claude" if builder else "agy",
        vendor="anthropic" if builder else "google",
        model="claude-opus-5-5" if builder else "gemini-4-neon",
        effort="high",
        head_sha=SHA_B,
        status="done",
        verdict=None if builder else "PASS",
        cost_usd=0.25 if builder else None,
        duration_s=12.5,
        artifact_dir=f"/runs/{run_id}/attempts/{role}-1",
        started_at="2026-12-18T10:01:00.000000+00:00",
        finished_at="2026-12-18T10:02:00.000000+00:00",
    )


def running(attempt: AttemptRecord) -> AttemptRecord:
    return replace(
        attempt, status="running", verdict=None, cost_usd=None, duration_s=None, finished_at=None
    )


@pytest.fixture(params=["json", "sqlite"])
def store(request: pytest.FixtureRequest, tmp_path: Path) -> Store:
    kind = JsonRunStore if request.param == "json" else SqliteRunStore
    return kind(tmp_path / "home")


JSON_ONLY = pytest.mark.parametrize("store", ["json"], indirect=True)


@pytest.fixture
def ledger(tmp_path: Path) -> SqliteRunStore:
    return SqliteRunStore(tmp_path / "home")


def home_of(store: Store) -> Path:
    return store.runs_dir.parent


def status_path(store: JsonRunStore, run_id: str = "run0001") -> Path:
    return store.runs_dir / run_id / "status.json"


def snapshot(store: Store, run_id: str = "run0001") -> tuple[object, ...]:
    return store.get_run(run_id), store.get_attempts(run_id), store.get_events(run_id)


def python(code: str, *args: str) -> subprocess.Popen[str]:
    return subprocess.Popen(
        [sys.executable, "-c", code, *args],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )


def test_run_round_trips_every_field(store: Store) -> None:
    run = make_run()
    store.create_run(run)
    assert store.get_run("run0001") == run

    full = replace(
        run,
        head_sha=SHA_B,
        state=RunState.PR_OPENED,
        block_reason="was blocked once",
        pending_action="pr_create",
        fix_rounds_used=2,
        override_sha=SHA_B,
        pr_number=17,
        pr_url="https://github.com/acme/widgets/pull/17",
        updated_at="2026-12-18T11:00:00.000000+00:00",
    )
    store.update_run(full)
    loaded = store.get_run("run0001")
    assert loaded == full
    assert loaded.state is RunState.PR_OPENED


def test_attempt_ids_are_monotonic_per_run(store: Store) -> None:
    store.create_run(make_run("run0001"))
    store.create_run(make_run("run0002"))
    first = store.record_attempt(replace(make_attempt("run0001"), attempt_id=99))
    second = store.record_attempt(make_attempt("run0001", "verifier"))
    other = store.record_attempt(make_attempt("run0002"))
    third = store.record_attempt(make_attempt("run0001"))
    assert [first.attempt_id, second.attempt_id, third.attempt_id] == [1, 2, 3]
    assert other.attempt_id == 1
    assert store.get_attempts("run0001") == (first, second, third)
    assert second == replace(make_attempt("run0001", "verifier"), attempt_id=2)


def test_attempt_for_a_missing_run_is_refused(store: Store) -> None:
    with pytest.raises(StoreError, match="no run"):
        store.record_attempt(make_attempt("ghost"))


def test_events_log_in_order_with_detail(store: Store) -> None:
    store.create_run(make_run())
    store.record_event(
        "run0001",
        "transition",
        from_state=RunState.INTAKE,
        to_state=RunState.BASELINE_CHECKING,
    )
    store.record_event(
        "run0001",
        "gate_result",
        head_sha=SHA_B,
        detail={"gate": "diff_gate", "passed": False, "files": ("a", "b")},
    )
    first, second = store.get_events("run0001")
    assert first["event_id"] == 1
    assert first["run_id"] == second["run_id"] == "run0001"
    assert (first["kind"], first["from_state"], first["to_state"]) == (
        "transition",
        "INTAKE",
        "BASELINE_CHECKING",
    )
    assert first["detail"] == {}
    assert second["event_id"] == 2
    assert second["head_sha"] == SHA_B
    assert second["detail"] == {"gate": "diff_gate", "passed": False, "files": ["a", "b"]}


def test_event_detail_must_be_json(store: Store) -> None:
    store.create_run(make_run())
    with pytest.raises(StoreError, match="not JSON"):
        store.record_event("run0001", "gate_result", detail={"path": Path("/x")})
    assert store.get_events("run0001") == ()


def test_pr_draft_round_trips(store: Store) -> None:
    store.create_run(make_run())
    path = store.save_pr_draft("run0001", "fix: parser", "## Why\n\nBecause.\n")
    assert path == store.runs_dir / "run0001" / "pr-draft.json"
    assert store.load_pr_draft("run0001") == ("fix: parser", "## Why\n\nBecause.\n")


@pytest.mark.parametrize(
    ("title", "body"), [("", "body"), ("title", "  \n"), ("two\nlines", "body")]
)
def test_pr_draft_rejects_bad_title_or_body(store: Store, title: str, body: str) -> None:
    store.create_run(make_run())
    with pytest.raises(StoreError):
        store.save_pr_draft("run0001", title, body)
    with pytest.raises(StoreError, match="no PR draft"):
        store.load_pr_draft("run0001")


def test_pr_draft_needs_an_existing_run(store: Store) -> None:
    with pytest.raises(StoreError, match="no run"):
        store.save_pr_draft("ghost", "title", "body")


def test_list_runs_is_newest_first_and_skips_junk(store: Store) -> None:
    assert store.list_runs() == ()
    store.create_run(make_run("old", "2026-12-17T09:00:00.000000+00:00"))
    store.create_run(make_run("new", "2026-12-18T09:00:00.000000+00:00"))
    store.create_run(make_run("west", "2026-12-18T08:00:00.000000-03:00"))
    store.runs_dir.mkdir(parents=True, exist_ok=True)
    (store.runs_dir / ".DS_Store").write_text("junk")
    (store.runs_dir / "half-created").mkdir()
    assert [run.run_id for run in store.list_runs()] == ["west", "new", "old"]


def test_duplicate_run_is_rejected_and_the_first_survives(store: Store) -> None:
    run = make_run()
    store.create_run(run)
    store.record_event("run0001", "transition")
    with pytest.raises(StoreError, match="already exists"):
        store.create_run(replace(run, work_item_id="other"))
    assert store.get_run("run0001") == run
    assert len(store.get_events("run0001")) == 1


def test_a_half_created_run_directory_can_still_be_created(store: Store) -> None:
    (store.runs_dir / "run0001").mkdir(parents=True)
    store.create_run(make_run())
    assert store.get_run("run0001") == make_run()


def test_update_of_a_missing_run_is_refused(store: Store) -> None:
    with pytest.raises(StoreError, match="no run"):
        store.update_run(make_run())
    with pytest.raises(StoreError, match="no run"):
        store.get_run("run0001")


@pytest.mark.parametrize(
    "run_id",
    ["", "..", "../escape", "a/b", "a\\b", "a\x00b", ".hidden", "-flag", "a.b", "x" * 65, "é"],
)
def test_unsafe_run_ids_never_touch_the_filesystem(store: Store, run_id: str) -> None:
    with pytest.raises(StoreError, match="run id"):
        check_run_id(run_id)
    with pytest.raises(StoreError, match="run id"):
        store.get_run(run_id)
    with pytest.raises(StoreError, match="run id"):
        store.create_run(make_run(run_id))
    with pytest.raises(StoreError, match="run id"):
        store.load_pr_draft(run_id)
    with pytest.raises(StoreError, match="run id"):
        store.transition_run(run_id, S.BASELINE_CHECKING)
    with pytest.raises(StoreError, match="run id"):
        store.has_passing_verdict(run_id, SHA_B)
    assert not home_of(store).exists()


def test_missing_run_is_a_store_error(store: Store) -> None:
    with pytest.raises(StoreError, match="no run"):
        store.get_run("ghost")
    with pytest.raises(StoreError, match="no run"):
        store.get_events("ghost")


def test_a_second_verdict_on_one_head_is_refused(store: Store) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt(role="verifier"))
    with pytest.raises(StoreError):
        store.record_attempt(replace(make_attempt(role="verifier"), verdict="FAIL"))
    store.record_attempt(replace(make_attempt(role="verifier"), head_sha=SHA_A, verdict="FAIL"))
    store.record_attempt(replace(make_attempt(role="verifier"), status="failed", verdict=None))
    assert [a.verdict for a in store.get_attempts("run0001")] == ["PASS", "FAIL", None]


@pytest.mark.parametrize(
    "change",
    [
        {"vendor": "google"},
        {"driver": "agy", "vendor": "google"},
        {"role": "verifier"},
        {"verdict": "PASS"},
        {"cost_usd": float("nan")},
        {"cost_usd": float("inf")},
        {"duration_s": -0.5},
        {"model": " "},
        {"artifact_dir": "a\x00b"},
        {"status": "running"},
        {"finished_at": None},
    ],
)
def test_record_attempt_refuses_records_the_ledger_rejects(
    store: Store, change: dict[str, Any]
) -> None:
    store.create_run(make_run())
    with pytest.raises(StoreError):
        store.record_attempt(replace(make_attempt(), **change))
    assert store.get_attempts("run0001") == ()


def test_verdicts_need_a_done_verifier_on_a_head(store: Store) -> None:
    store.create_run(make_run())
    for change in ({"status": "timeout"}, {"head_sha": None}):
        with pytest.raises(StoreError, match="verdict"):
            store.record_attempt(replace(make_attempt(role="verifier"), **change))
    assert store.get_attempts("run0001") == ()


@pytest.mark.parametrize(
    "change",
    [
        {"verifier_vendor": "anthropic"},
        {"pr_number": 0},
        {"repo_id": ""},
        {"base_branch": " "},
        {"block_reason": "a\x00b"},
    ],
)
def test_create_run_refuses_an_invalid_run_before_writing(
    store: Store, change: dict[str, Any]
) -> None:
    with pytest.raises(StoreError):
        store.create_run(replace(make_run(), **change))
    assert not home_of(store).exists()


@pytest.mark.parametrize("kind", [JsonRunStore, SqliteRunStore])
def test_hstack_home_expands_the_user_directory(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, kind: type[Store]
) -> None:
    monkeypatch.setenv("HOME", str(tmp_path / "user"))
    monkeypatch.chdir(tmp_path)
    kind(Path("~/hstack-home")).create_run(make_run())
    assert kind(tmp_path / "user" / "hstack-home").get_run("run0001") == make_run()
    assert not (tmp_path / "~").exists()


@pytest.mark.parametrize("kind", [JsonRunStore, SqliteRunStore])
def test_a_symlinked_ancestor_directory_is_followed(tmp_path: Path, kind: type[Store]) -> None:
    (tmp_path / "real").mkdir()
    (tmp_path / "link").symlink_to(tmp_path / "real", target_is_directory=True)
    store = kind(tmp_path / "link" / "home")
    store.create_run(make_run())
    store.save_pr_draft("run0001", "title", "body")
    with acquire_repo_lock(tmp_path / "link" / "home", "widgets"):
        assert kind(tmp_path / "real" / "home").get_run("run0001") == make_run()


def test_concurrent_writers_lose_no_update(store: Store) -> None:
    store.create_run(make_run())

    def write_events() -> None:
        for _ in range(10):
            store.record_event("run0001", "transition")

    writers = [threading.Thread(target=write_events) for _ in range(6)]
    for writer in writers:
        writer.start()
    for writer in writers:
        writer.join()
    assert [event["event_id"] for event in store.get_events("run0001")] == list(range(1, 61))


WRITE_EVENTS = """
import sys
from pathlib import Path
import factory.store
store = getattr(factory.store, sys.argv[1])(Path(sys.argv[2]))
for number in range(int(sys.argv[3])):
    store.record_event("run0001", "gate_result", detail={"writer": sys.argv[4], "n": number})
    store.start_attempt(store.get_attempts("run0001")[0])
"""


def test_concurrent_processes_lose_no_update(store: Store) -> None:
    store.create_run(make_run())
    store.record_attempt(running(make_attempt()))
    writers = [
        python(WRITE_EVENTS, type(store).__name__, str(home_of(store)), "15", str(writer))
        for writer in range(4)
    ]
    for writer in writers:
        _, err = writer.communicate(timeout=60)
        assert writer.returncode == 0, err
    events = store.get_events("run0001")
    assert [event["event_id"] for event in events] == list(range(1, 61))
    details: list[Any] = [event["detail"] for event in events]
    for name in map(str, range(4)):
        assert [d["n"] for d in details if d["writer"] == name] == list(range(15))
    assert [a.attempt_id for a in store.get_attempts("run0001")] == list(range(1, 62))


def test_reading_or_writing_a_missing_run_creates_nothing(store: Store) -> None:
    assert store.list_runs() == ()
    for read in (store.get_run, store.get_attempts, store.get_events):
        with pytest.raises(StoreError, match="no run run0001"):
            read("run0001")
    with pytest.raises(StoreError, match="no run run0001"):
        store.has_passing_verdict("run0001", SHA_B)
    with pytest.raises(StoreError, match="no run run0001"):
        store.record_attempt(make_attempt())
    with pytest.raises(StoreError, match="no run run0001"):
        store.transition_run("run0001", S.BASELINE_CHECKING)
    assert not home_of(store).exists()


@pytest.mark.parametrize("sha", ["", " ", "\n"])
def test_blank_shas_are_refused_on_write(store: Store, sha: str) -> None:
    with pytest.raises(StoreError, match="head_sha"):
        store.create_run(replace(make_run(), head_sha=sha))
    with pytest.raises(StoreError, match="override_sha"):
        store.create_run(replace(make_run(), override_sha=sha))
    store.create_run(make_run())
    with pytest.raises(StoreError, match="head_sha"):
        store.update_run(replace(make_run(), head_sha=sha))
    with pytest.raises(StoreError, match="head_sha"):
        store.transition_run("run0001", S.BASELINE_CHECKING, head_sha=sha)
    with pytest.raises(StoreError, match="head_sha"):
        store.record_event("run0001", "gate_result", head_sha=sha)
    for role in ("builder", "verifier"):
        with pytest.raises(StoreError, match="head_sha"):
            store.record_attempt(replace(make_attempt(role=role), head_sha=sha))
    assert snapshot(store) == (make_run(), (), ())


def test_transition_run_moves_state_and_logs_one_event(store: Store) -> None:
    store.create_run(make_run())
    moved = store.transition_run(
        "run0001", S.BASELINE_CHECKING, expected_state=S.INTAKE, detail={"why": "spec ok"}
    )
    assert moved == store.get_run("run0001")
    assert moved == replace(make_run(), state=S.BASELINE_CHECKING, updated_at=moved.updated_at)
    assert moved.updated_at > T0
    blocked = store.transition_run("run0001", S.BLOCKED_BASELINE, block_reason="Tier 1 is red")
    assert blocked.block_reason == "Tier 1 is red"
    events = store.get_events("run0001")
    assert [(e["kind"], e["from_state"], e["to_state"], e["detail"]) for e in events] == [
        ("transition", "INTAKE", "BASELINE_CHECKING", {"why": "spec ok"}),
        ("transition", "BASELINE_CHECKING", "BLOCKED_BASELINE", {"reason": "Tier 1 is red"}),
    ]
    assert events[1]["created_at"] == blocked.updated_at


def test_transition_run_changes_only_the_fields_it_is_given(store: Store) -> None:
    run = replace(make_run(), state=S.TIER3_REVIEWING, head_sha=SHA_B, fix_rounds_used=1)
    store.create_run(run)
    steps: list[tuple[RunState, dict[str, Any]]] = [
        (S.BLOCKED_VERIFIER_UNAVAILABLE, {"block_reason": "agy quota"}),
        (S.VERIFIED, {"override_sha": SHA_B}),
        (S.PR_OPENED, {"pr_number": 7, "pr_url": PR_URL, "pending_action": None}),
        (S.BLOCKED_PR_DRIFTED, {"head_sha": None, "block_reason": "head moved"}),
    ]
    expected = run
    for to_state, changes in steps:
        moved = store.transition_run("run0001", to_state, **changes)
        reset: dict[str, Any] = {"block_reason": None, **changes}
        expected = replace(expected, state=to_state, **reset)
        assert moved == replace(expected, updated_at=moved.updated_at)
        expected = moved
    assert store.get_run("run0001") == expected
    assert [e["head_sha"] for e in store.get_events("run0001")] == [SHA_B, SHA_B, SHA_B, None]


@pytest.mark.parametrize(
    ("to_state", "expected_state", "error"),
    [
        (S.VERIFIED, None, TransitionError),
        (S.MERGED, None, TransitionError),
        (S.INTAKE, None, TransitionError),
        (S.BASELINE_CHECKING, S.EXECUTING, TransitionError),
    ],
)
def test_an_illegal_or_stale_transition_changes_nothing(
    store: Store, to_state: RunState, expected_state: RunState | None, error: type[Exception]
) -> None:
    store.create_run(make_run())
    with pytest.raises(error):
        store.transition_run(
            "run0001", to_state, expected_state=expected_state, head_sha=SHA_B, fix_rounds_used=1
        )
    assert snapshot(store) == (make_run(), (), ())


@pytest.mark.parametrize(
    "changes",
    [{"pr_number": 0}, {"fix_rounds_used": -1}, {"detail": {"path": Path("/x")}}],
)
def test_a_transition_with_a_bad_change_changes_nothing(
    store: Store, changes: dict[str, Any]
) -> None:
    store.create_run(make_run())
    with pytest.raises(StoreError):
        store.transition_run("run0001", S.BASELINE_CHECKING, **changes)
    assert snapshot(store) == (make_run(), (), ())


def test_one_change_stamps_the_run_and_its_events_alike(store: Store) -> None:
    store.create_run(replace(make_run(), state=S.VERIFIED, head_sha=SHA_B, pending_action="push"))
    done = store.clear_pending_action(
        "run0001", event_kind="safe_output_done", to_state=S.PR_OPENED, pr_number=7, pr_url=PR_URL
    )
    assert [e["created_at"] for e in store.get_events("run0001")] == [done.updated_at] * 2


ROLLBACK_STEPS: list[tuple[str, Callable[[SqliteRunStore], object]]] = [
    (
        "transition",
        lambda s: s.clear_pending_action(
            "run0001",
            event_kind="safe_output_done",
            to_state=S.PR_OPENED,
            pr_number=7,
            pr_url=PR_URL,
        ),
    ),
    (
        "safe_output_failed",
        lambda s: s.clear_pending_action("run0001", event_kind="safe_output_failed"),
    ),
    ("transition", lambda s: s.transition_run("run0002", S.PR_OPENED, pr_number=7, pr_url=PR_URL)),
    ("safe_output_intent", lambda s: s.set_pending_action("run0002", "pr_create")),
    ("gate_result", lambda s: s.record_event("run0002", "gate_result", head_sha=SHA_B)),
]


@pytest.mark.parametrize(("kind", "step"), ROLLBACK_STEPS)
def test_a_failed_event_insert_rolls_back_the_whole_change(
    ledger: SqliteRunStore,
    monkeypatch: pytest.MonkeyPatch,
    kind: str,
    step: Callable[[SqliteRunStore], object],
) -> None:
    verified = replace(make_run(), state=S.VERIFIED, head_sha=SHA_B)
    ledger.create_run(replace(verified, pending_action="push"))
    ledger.create_run(replace(verified, run_id="run0002"))
    before = [snapshot(ledger, run_id) for run_id in ("run0001", "run0002")]
    connect = sqlite3.connect

    def failing(*args: Any, **kwargs: Any) -> sqlite3.Connection:
        db: sqlite3.Connection = connect(*args, **kwargs)
        db.execute(
            "CREATE TEMP TRIGGER fail_event BEFORE INSERT ON main.events"
            f" WHEN NEW.kind = '{kind}' BEGIN SELECT RAISE(ABORT, 'disk gone'); END"
        )
        return db

    monkeypatch.setattr(sqlite3, "connect", failing)
    with pytest.raises(StoreError, match="disk gone"):
        step(ledger)
    monkeypatch.undo()
    assert [snapshot(ledger, run_id) for run_id in ("run0001", "run0002")] == before


def test_an_opted_in_run_may_share_a_vendor_and_the_ledger_keeps_the_choice(store: Store) -> None:
    same = replace(make_run(), verifier_vendor="anthropic", allow_same_vendor_verifier=True)
    store.create_run(same)
    opted_in = replace(make_run("run0002"), allow_same_vendor_verifier=True)
    store.create_run(opted_in)
    assert store.get_run("run0001") == same
    assert store.get_run("run0002") == opted_in
    assert (same.review, opted_in.review) == ("same-vendor", "cross-vendor")
    assert store.get_run("run0001").allow_same_vendor_verifier is True

    reviewed = replace(make_attempt(role="verifier"), driver="claude", vendor="anthropic")
    store.record_attempt(reviewed)
    assert store.has_passing_verdict("run0001", SHA_B)
    with pytest.raises(StoreError, match="allow_same_vendor_verifier"):
        store.update_run(replace(same, allow_same_vendor_verifier=False))
    assert store.get_run("run0001") == same


@JSON_ONLY
def test_a_status_file_from_before_the_opt_in_reads_as_not_opted_in(store: JsonRunStore) -> None:
    store.create_run(make_run())
    path = status_path(store)
    doc = json.loads(path.read_text())
    del doc["run"]["allow_same_vendor_verifier"]
    path.write_text(json.dumps(doc))
    assert store.get_run("run0001") == make_run()
    ledger = SqliteRunStore(home_of(store))
    assert import_json_runs(home_of(store), ledger) == 1
    assert ledger.get_run("run0001").allow_same_vendor_verifier is False

    doc["run"]["verifier_vendor"] = "anthropic"
    path.write_text(json.dumps(doc))
    with pytest.raises(StoreError, match="share vendor"):
        store.get_run("run0001")


def test_run_vendors_cannot_change_under_its_attempts(store: Store) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt())
    with pytest.raises(StoreError):
        store.update_run(replace(make_run(), builder_vendor="google", verifier_vendor="anthropic"))
    assert store.get_run("run0001") == make_run()


START_AND_DIE = """
import json, os, signal, sys
from pathlib import Path
import factory.store
from factory.types import AttemptRecord
store = getattr(factory.store, sys.argv[1])(Path(sys.argv[2]))
attempt = store.start_attempt(AttemptRecord(**json.loads(sys.argv[3])))
print(attempt.attempt_id, flush=True)
os.kill(os.getpid(), signal.SIGKILL)
"""


def test_a_started_attempt_survives_a_crash_and_finishes_once(store: Store) -> None:
    store.create_run(replace(make_run(), state=S.TIER3_REVIEWING, head_sha=SHA_B))
    attempt = running(make_attempt(role="verifier"))
    child = python(
        START_AND_DIE, type(store).__name__, str(home_of(store)), json.dumps(asdict(attempt))
    )
    out, err = child.communicate(timeout=30)
    assert child.returncode == -signal.SIGKILL, err
    assert out.strip() == "1"

    fresh = type(store)(home_of(store))
    started = replace(attempt, attempt_id=1)
    assert fresh.get_attempts("run0001") == (started,)
    assert not fresh.has_passing_verdict("run0001", SHA_B)
    finish: dict[str, Any] = {
        "head_sha": SHA_B,
        "status": "done",
        "verdict": "PASS",
        "cost_usd": None,
        "duration_s": 30.0,
        "finished_at": T1,
    }
    done = fresh.finish_attempt("run0001", 1, **finish)
    assert done == replace(started, status="done", verdict="PASS", duration_s=30.0, finished_at=T1)
    assert fresh.has_passing_verdict("run0001", SHA_B)
    with pytest.raises(StoreError, match="already finished"):
        fresh.finish_attempt("run0001", 1, **{**finish, "verdict": "FAIL"})
    assert fresh.get_attempts("run0001") == (done,)


def test_start_attempt_records_a_running_attempt_with_no_outcome(store: Store) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt())
    started = store.start_attempt(running(make_attempt(role="verifier")))
    assert started == replace(running(make_attempt(role="verifier")), attempt_id=2)
    assert store.get_attempts("run0001")[1] == started


@pytest.mark.parametrize(
    "outcome",
    [
        {"status": "done"},
        {"verdict": "PASS"},
        {"cost_usd": 0.0},
        {"duration_s": 0.0},
        {"finished_at": T1},
    ],
)
def test_start_attempt_refuses_an_attempt_that_already_has_an_outcome(
    store: Store, outcome: dict[str, Any]
) -> None:
    store.create_run(make_run())
    with pytest.raises(StoreError, match="must be running with no outcome"):
        store.start_attempt(replace(running(make_attempt(role="verifier")), **outcome))
    assert store.get_attempts("run0001") == ()


@pytest.mark.parametrize(
    "changes",
    [
        {"verdict": "FAIL"},
        {"status": "running"},
        {"cost_usd": -1.0},
        {"status": "timeout", "verdict": "PASS"},
        {"head_sha": " "},
        {"finished_at": "later"},
    ],
)
def test_a_refused_finish_leaves_the_attempt_running(store: Store, changes: dict[str, Any]) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt(role="verifier"))
    started = store.start_attempt(running(make_attempt(role="verifier")))
    finish: dict[str, Any] = {
        "head_sha": SHA_B,
        "status": "done",
        "verdict": None,
        "cost_usd": None,
        "duration_s": 3.0,
        "finished_at": T1,
    }
    with pytest.raises(StoreError):
        store.finish_attempt("run0001", 2, **(finish | changes))
    assert store.get_attempts("run0001")[1] == started
    assert store.finish_attempt("run0001", 2, **finish).status == "done"


@pytest.mark.parametrize("attempt_id", [0, 2, -1])
def test_finish_attempt_needs_a_known_attempt(store: Store, attempt_id: int) -> None:
    store.create_run(make_run())
    store.start_attempt(running(make_attempt()))
    with pytest.raises(StoreError, match="no attempt"):
        store.finish_attempt(
            "run0001",
            attempt_id,
            head_sha=SHA_B,
            status="done",
            verdict=None,
            cost_usd=0.1,
            duration_s=1.0,
            finished_at=T1,
        )


def test_has_passing_verdict_needs_a_done_pass_on_that_head(store: Store) -> None:
    store.create_run(make_run())
    assert not store.has_passing_verdict("run0001", SHA_B)
    store.record_attempt(replace(make_attempt(role="verifier"), verdict="FAIL"))
    store.start_attempt(running(replace(make_attempt(role="verifier"), head_sha=SHA_A)))
    store.record_attempt(make_attempt())
    assert not store.has_passing_verdict("run0001", SHA_B)
    assert not store.has_passing_verdict("run0001", SHA_A)
    store.record_attempt(replace(make_attempt(role="verifier"), head_sha=SHA_C))
    assert store.has_passing_verdict("run0001", SHA_C)
    assert not store.has_passing_verdict("run0001", SHA_A)
    with pytest.raises(StoreError, match="no run"):
        store.has_passing_verdict("ghost", SHA_C)


def test_a_safe_output_logs_intent_then_outcome_with_its_transition(store: Store) -> None:
    store.create_run(replace(make_run(), state=S.VERIFIED, head_sha=SHA_B))
    intent = store.set_pending_action("run0001", "push", head_sha=SHA_B, detail={"to": "origin"})
    assert intent.pending_action == "push"
    assert store.get_run("run0001") == intent
    done = store.clear_pending_action(
        "run0001",
        event_kind="safe_output_done",
        head_sha=SHA_B,
        detail={"pr_number": 7},
        to_state=S.PR_OPENED,
        pr_number=7,
        pr_url=PR_URL,
    )
    assert done == store.get_run("run0001")
    assert (done.pending_action, done.state, done.pr_number, done.pr_url) == (
        None,
        S.PR_OPENED,
        7,
        PR_URL,
    )
    events = store.get_events("run0001")
    assert [(e["kind"], e["head_sha"], e["to_state"], e["detail"]) for e in events] == [
        ("safe_output_intent", SHA_B, None, {"to": "origin", "action": "push"}),
        ("safe_output_done", SHA_B, None, {"pr_number": 7, "action": "push"}),
        ("transition", SHA_B, "PR_OPENED", {}),
    ]

    store.set_pending_action("run0001", "pr_merge")
    failed = store.clear_pending_action(
        "run0001", event_kind="safe_output_failed", detail={"error": "checks red"}
    )
    assert failed == replace(done, updated_at=failed.updated_at)
    assert store.get_events("run0001")[-1]["detail"] == {
        "error": "checks red",
        "action": "pr_merge",
    }


def test_a_second_intent_is_refused_while_one_is_pending(store: Store) -> None:
    store.create_run(replace(make_run(), state=S.VERIFIED, head_sha=SHA_B))
    store.set_pending_action("run0001", "push")
    before = snapshot(store)
    with pytest.raises(StoreError, match="pending action"):
        store.set_pending_action("run0001", "pr_create")
    assert snapshot(store) == before


@pytest.mark.parametrize(
    "changes",
    [
        {"to_state": S.MERGED},
        {"to_state": S.EXECUTING},
        {"to_state": S.PR_OPENED, "pr_number": 0},
        {"detail": {"path": Path("/x")}},
    ],
)
def test_a_refused_outcome_keeps_the_intent_pending(store: Store, changes: dict[str, Any]) -> None:
    store.create_run(replace(make_run(), state=S.VERIFIED, head_sha=SHA_B))
    store.set_pending_action("run0001", "push")
    before = snapshot(store)
    with pytest.raises(StoreError):
        store.clear_pending_action("run0001", event_kind="safe_output_done", **changes)
    assert snapshot(store) == before


def test_an_outcome_needs_an_intent_and_a_reason_needs_a_state(store: Store) -> None:
    store.create_run(replace(make_run(), state=S.VERIFIED, head_sha=SHA_B))
    with pytest.raises(StoreError, match="no pending action"):
        store.clear_pending_action("run0001", event_kind="safe_output_done")
    store.set_pending_action("run0001", "push")
    with pytest.raises(StoreError, match="to_state"):
        store.clear_pending_action("run0001", event_kind="safe_output_failed", block_reason="x")
    assert store.get_run("run0001").pending_action == "push"


@JSON_ONLY
def test_status_file_is_private_json_and_leaves_no_temp_files(store: JsonRunStore) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt())
    store.record_event("run0001", "transition", from_state=RunState.INTAKE)
    path = status_path(store)
    assert stat.S_IMODE(path.stat().st_mode) == 0o600
    assert stat.S_IMODE((path.parent / ".lock").stat().st_mode) == 0o600
    assert json.loads(path.read_text())["run"]["state"] == "INTAKE"
    assert sorted(p.name for p in path.parent.iterdir()) == [".lock", "status.json"]


@JSON_ONLY
def test_a_failed_write_keeps_the_previous_file_and_cleans_up(
    store: JsonRunStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = make_run()
    store.create_run(run)
    before = status_path(store).read_bytes()

    def boom(src: str, dst: str) -> None:
        raise OSError("disk full")

    monkeypatch.setattr(os, "replace", boom)
    with pytest.raises(StoreError, match="disk full"):
        store.update_run(replace(run, state=RunState.BASELINE_CHECKING))
    assert status_path(store).read_bytes() == before
    assert sorted(p.name for p in status_path(store).parent.iterdir()) == [".lock", "status.json"]


Edit = Callable[[dict[str, Any]], object]


def _rewrite(store: JsonRunStore, edit: str | Edit) -> None:
    path = status_path(store)
    if isinstance(edit, str):
        path.write_text(edit)
        return
    doc = json.loads(path.read_text())
    edit(doc)
    path.write_text(json.dumps(doc))


def _set_run(key: str, value: object) -> Edit:
    return lambda doc: doc["run"].__setitem__(key, value)


@JSON_ONLY
@pytest.mark.parametrize(
    "edit",
    [
        "",
        "{not json",
        '{"format": 1, "format": 1}',
        '{"format": NaN}',
        "[]",
        _set_run("state", "BOGUS"),
        _set_run("state", None),
        _set_run("fix_rounds_used", "1"),
        _set_run("fix_rounds_used", True),
        _set_run("fix_rounds_used", -1),
        _set_run("pr_number", 1.5),
        _set_run("builder_vendor", "Anthropic"),
        _set_run("pending_action", "deploy"),
        _set_run("head_sha", 7),
        _set_run("created_at", "yesterday"),
        _set_run("updated_at", "2026-12-18T10:00:00"),
        _set_run("run_id", "other-run"),
        lambda doc: doc["run"].pop("base_sha"),
        lambda doc: doc["run"].__setitem__("surprise", 1),
        lambda doc: doc.__setitem__("format", 2),
        lambda doc: doc.__setitem__("format", True),
        lambda doc: doc.__setitem__("format", 1.0),
        _set_run("verifier_vendor", "anthropic"),
        _set_run("pr_number", 0),
        _set_run("pr_number", -3),
        _set_run("block_reason", "red\x00tier"),
        _set_run("head_sha", ""),
        _set_run("head_sha", " "),
        _set_run("override_sha", ""),
        _set_run("work_item_id", "wi\x00-1"),
        *(
            _set_run(key, blank)
            for key in (
                "work_item_id",
                "repo_id",
                "spec_path",
                "spec_sha256",
                "base_branch",
                "base_sha",
                "branch_name",
                "clone_path",
                "created_at",
                "updated_at",
            )
            for blank in ("", "  ")
        ),
        lambda doc: doc.pop("events"),
        lambda doc: doc.__setitem__("attempts", {}),
        lambda doc: doc.__setitem__("events", [{"event_id": 1}]),
    ],
)
def test_corrupt_status_fails_closed(store: JsonRunStore, edit: str | Edit) -> None:
    store.create_run(make_run())
    _rewrite(store, edit)
    with pytest.raises(StoreError):
        store.get_run("run0001")
    with pytest.raises(StoreError):
        store.list_runs()


@JSON_ONLY
@pytest.mark.parametrize(
    "change",
    [
        {"attempt_id": 2},
        {"run_id": "other"},
        {"role": "judge"},
        {"status": "PASS"},
        {"verdict": "MAYBE"},
        {"cost_usd": "free"},
        {"finished_at": "later"},
        {"driver": "claude", "vendor": "google"},
        {"driver": "agy", "vendor": "google"},
        {"verdict": "PASS"},
        {"cost_usd": -0.01},
        {"duration_s": -1},
        {"model": ""},
        {"model": "claude\x00-opus"},
        {"artifact_dir": " "},
        {"started_at": ""},
        {"head_sha": ""},
        {"head_sha": " "},
        {"status": "running"},
        {"finished_at": None},
    ],
)
def test_corrupt_attempts_fail_closed(store: JsonRunStore, change: dict[str, object]) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt())
    _rewrite(store, lambda doc: doc["attempts"][0].update(change))
    with pytest.raises(StoreError):
        store.get_attempts("run0001")


@JSON_ONLY
@pytest.mark.parametrize(
    "change",
    [
        {"event_id": 5},
        {"kind": "deploy"},
        {"to_state": "DONE"},
        {"detail": []},
        {"created_at": 1},
        {"run_id": "run0002"},
        {"head_sha": "a\x00b"},
        {"head_sha": " "},
    ],
)
def test_corrupt_events_fail_closed(store: JsonRunStore, change: dict[str, object]) -> None:
    store.create_run(make_run())
    store.record_event("run0001", "transition")
    _rewrite(store, lambda doc: doc["events"][0].update(change))
    with pytest.raises(StoreError):
        store.get_events("run0001")


@JSON_ONLY
def test_a_second_verdict_in_the_status_file_fails_closed(store: JsonRunStore) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt(role="verifier"))
    store.record_attempt(replace(make_attempt(role="verifier"), head_sha=SHA_A, verdict="FAIL"))
    _rewrite(store, lambda doc: doc["attempts"][1].__setitem__("head_sha", SHA_B))
    with pytest.raises(StoreError, match="second verdict"):
        store.get_attempts("run0001")


@JSON_ONLY
def test_a_status_file_with_an_infinite_cost_fails_closed(store: JsonRunStore) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt())
    text = status_path(store).read_text().replace('"cost_usd": 0.25', '"cost_usd": 1e999')
    status_path(store).write_text(text)
    with pytest.raises(StoreError, match="cost_usd"):
        store.get_attempts("run0001")


def _hijack(store: JsonRunStore, name: str, outside: Path) -> None:
    if name == "runs":
        store.runs_dir.parent.mkdir(parents=True, exist_ok=True)
        store.runs_dir.symlink_to(outside, target_is_directory=True)
    elif name == "run_dir":
        store.runs_dir.mkdir(parents=True)
        (store.runs_dir / "run0001").symlink_to(outside, target_is_directory=True)
    else:
        store.create_run(make_run())
        target = store.runs_dir / "run0001" / name
        target.unlink(missing_ok=True)
        target.symlink_to(outside / name)


@JSON_ONLY
@pytest.mark.parametrize("name", ["runs", "run_dir", "status.json", "pr-draft.json", ".lock"])
def test_symlinks_in_the_store_fail_closed(store: JsonRunStore, tmp_path: Path, name: str) -> None:
    outside = tmp_path / "outside"
    outside.mkdir()
    _hijack(store, name, outside)
    with pytest.raises(StoreError, match="is a symlink"):
        if name == "pr-draft.json":
            store.save_pr_draft("run0001", "title", "body")
        elif name == "status.json":
            store.get_run("run0001")
        elif name == ".lock":
            store.update_run(make_run())
        else:
            store.create_run(make_run())
    with pytest.raises(StoreError, match="is a symlink"):
        if name == "pr-draft.json":
            store.load_pr_draft("run0001")
        elif name == "runs":
            store.list_runs()
        else:
            store.record_event("run0001", "transition")
    assert list(outside.iterdir()) == []


@JSON_ONLY
def test_writers_wait_for_the_run_lock(store: JsonRunStore) -> None:
    store.create_run(make_run())
    lock = os.open(store.runs_dir / "run0001" / ".lock", os.O_RDWR | os.O_CREAT, 0o600)
    fcntl.flock(lock, fcntl.LOCK_EX)
    writer = threading.Thread(target=store.record_event, args=("run0001", "transition"))
    try:
        writer.start()
        writer.join(timeout=0.3)
        assert writer.is_alive()
        assert store.get_events("run0001") == ()
    finally:
        os.close(lock)
    writer.join(timeout=5)
    assert not writer.is_alive()
    assert len(store.get_events("run0001")) == 1


@JSON_ONLY
def test_filesystem_errors_become_store_errors(store: JsonRunStore, tmp_path: Path) -> None:
    blocked = JsonRunStore(tmp_path / "file-not-dir")
    (tmp_path / "file-not-dir").write_text("x")
    with pytest.raises(StoreError, match="cannot create run"):
        blocked.create_run(make_run())
    store.create_run(make_run())
    store.runs_dir.chmod(0o000)
    try:
        with pytest.raises(StoreError, match="cannot list runs"):
            store.list_runs()
    finally:
        store.runs_dir.chmod(0o755)


@JSON_ONLY
@pytest.mark.parametrize("sha", ["", " ", "\n"])
def test_blank_shas_in_the_status_file_fail_closed(store: JsonRunStore, sha: str) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt(role="verifier"))
    _rewrite(store, lambda doc: doc["attempts"][0].update(head_sha=sha))
    with pytest.raises(StoreError, match="head_sha"):
        store.get_attempts("run0001")


@JSON_ONLY
def test_a_pr_draft_needs_its_run_to_load(store: JsonRunStore) -> None:
    store.create_run(make_run())
    store.save_pr_draft("run0001", "title", "body")
    _rewrite(store, "{not json")
    with pytest.raises(StoreError, match="corrupt JSON"):
        store.load_pr_draft("run0001")
    status_path(store).unlink()
    with pytest.raises(StoreError, match="no run"):
        store.load_pr_draft("run0001")


def raw(ledger: SqliteRunStore) -> sqlite3.Connection:
    db = sqlite3.connect(ledger.path, isolation_level=None)
    db.execute("PRAGMA foreign_keys = ON")
    return db


def seeded(ledger: SqliteRunStore) -> sqlite3.Connection:
    ledger.create_run(make_run())
    ledger.record_attempt(make_attempt())
    ledger.record_attempt(make_attempt(role="verifier"))
    ledger.record_event("run0001", "transition", from_state=S.INTAKE, to_state=S.EXECUTING)
    return raw(ledger)


def trace(monkeypatch: pytest.MonkeyPatch) -> list[list[str]]:
    connections: list[list[str]] = []
    connect = sqlite3.connect

    def traced(*args: Any, **kwargs: Any) -> sqlite3.Connection:
        db: sqlite3.Connection = connect(*args, **kwargs)
        statements: list[str] = []
        connections.append(statements)
        db.set_trace_callback(statements.append)
        return db

    monkeypatch.setattr(sqlite3, "connect", traced)
    return connections


def test_the_ledger_schema_is_strict_versioned_and_matches_the_records(
    ledger: SqliteRunStore,
) -> None:
    ledger.create_run(make_run())
    db = raw(ledger)
    assert db.execute("PRAGMA user_version").fetchone() == (4,)
    assert db.execute("PRAGMA journal_mode").fetchone() == ("wal",)
    strict = {row[1]: row[5] for row in db.execute("PRAGMA table_list") if row[2] == "table"}
    assert {name: strict[name] for name in ("runs", "attempts", "events")} == {
        "runs": 1,
        "attempts": 1,
        "events": 1,
    }
    held = {
        "runs": fields(RunRecord),
        "attempts": (*fields(AttemptRecord), *fields(AttemptLiveness)),
    }
    for table, expected in held.items():
        columns = [row[1] for row in db.execute(f"PRAGMA table_info({table})")]
        assert columns == [field.name for field in expected], table
    names = {row[0] for row in db.execute("SELECT name FROM sqlite_schema WHERE sql IS NOT NULL")}
    assert names == {
        "runs",
        "attempts",
        "events",
        "idx_runs_created_at",
        "idx_attempts_run_id",
        "idx_one_verdict_per_sha",
        "idx_events_run_id",
        "trg_attempt_vendor",
        "trg_attempt_vendor_update",
        "trg_run_vendor",
    }


def test_every_ledger_connection_sets_its_pragmas_and_writes_begin_immediate(
    ledger: SqliteRunStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    ledger.create_run(make_run())
    connections = trace(monkeypatch)
    ledger.get_run("run0001")
    ledger.transition_run("run0001", S.BASELINE_CHECKING)
    ledger.start_attempt(running(make_attempt()))
    ledger.finish_attempt(
        "run0001",
        1,
        head_sha=SHA_B,
        status="done",
        verdict=None,
        cost_usd=0.1,
        duration_s=1.0,
        finished_at=T1,
    )
    ledger.record_event("run0001", "gate_result")
    ledger.list_runs()
    ledger.create_run(make_run("run0002"))
    assert len(connections) == 7
    for statements in connections:
        setup = list(itertools.takewhile(_setup_statement, statements))
        assert [sql for sql in setup if sql.startswith("PRAGMA")] == [
            "PRAGMA foreign_keys = ON",
            "PRAGMA busy_timeout = 5000",
            "PRAGMA user_version",
            "PRAGMA journal_mode = WAL",
            "PRAGMA synchronous = FULL",
        ]
        writes = [i for i, sql in enumerate(statements) if sql.startswith(("INSERT", "UPDATE"))]
        if writes:
            assert "BEGIN IMMEDIATE" in statements[: writes[0]]
            assert statements[-1] == "COMMIT"
        assert not any("SELECT *" in sql for sql in statements)
    assert sum(1 for statements in connections if "BEGIN IMMEDIATE" in statements) == 5


def _setup_statement(sql: str) -> bool:
    return sql.startswith("PRAGMA") or "FROM sqlite_schema" in sql


def test_ledger_queries_search_by_index(
    ledger: SqliteRunStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    for number in range(1, 41):
        run_id = f"run{number:04}"
        ledger.create_run(make_run(run_id, f"2026-12-18T10:{number:02}:00.000000+00:00"))
        ledger.record_attempt(make_attempt(run_id))
        ledger.record_attempt(make_attempt(run_id, "verifier"))
        ledger.record_event(run_id, "transition")
        ledger.record_event(run_id, "gate_result", head_sha=SHA_B)
    connections = trace(monkeypatch)
    ledger.get_attempts("run0002")
    ledger.get_events("run0002")
    assert ledger.has_passing_verdict("run0002", SHA_B)
    ledger.record_attempt(make_attempt("run0002"))
    ledger.record_event("run0002", "gate_result")
    ledger.list_runs()
    db = raw(ledger)
    db.execute("ANALYZE")
    assert db.execute("SELECT count(*) FROM sqlite_stat1").fetchone()[0] >= 4
    plans = {}
    for sql in itertools.chain.from_iterable(connections):
        if sql.startswith("SELECT") and "sqlite_schema" not in sql:
            plans[sql] = " | ".join(row[3] for row in db.execute(f"EXPLAIN QUERY PLAN {sql}"))
    child_plans = [
        plan for sql, plan in plans.items() if " FROM attempts" in sql or " FROM events" in sql
    ]
    assert len(child_plans) >= 5
    for plan in child_plans:
        assert "SEARCH" in plan, plan
        assert "SCAN attempts" not in plan, plan
        assert "SCAN events" not in plan, plan
    for plan in plans.values():
        assert "TEMP B-TREE" not in plan, plan
    joined = " ".join(plans.values())
    for index in (
        "idx_attempts_run_id",
        "idx_events_run_id",
        "idx_one_verdict_per_sha",
        "idx_runs_created_at",
    ):
        assert index in joined
    (listing,) = (plan for sql, plan in plans.items() if "ORDER BY created_at DESC" in sql)
    assert listing == "SCAN runs USING INDEX idx_runs_created_at"


def test_ledger_files_are_private(ledger: SqliteRunStore) -> None:
    mask = os.umask(0o022)
    try:
        ledger.create_run(make_run())
        reader = raw(ledger)
        reader.execute("BEGIN")
        reader.execute("SELECT run_id FROM runs").fetchall()
        ledger.record_event("run0001", "transition")
        modes = {
            name: stat.S_IMODE((ledger.home / name).stat().st_mode)
            for name in ("ledger.db", "ledger.db-wal", "ledger.db-shm")
        }
        reader.close()
    finally:
        os.umask(mask)
    assert modes == {"ledger.db": 0o600, "ledger.db-wal": 0o600, "ledger.db-shm": 0o600}


COLD_START = """
import json, sqlite3, sys
from pathlib import Path
from factory.store import SqliteRunStore
from factory.types import RunRecord, RunState
fields = json.loads(sys.argv[2])
store = SqliteRunStore(Path(sys.argv[1]))
sys.stdin.readline()
store.create_run(RunRecord(**{**fields, "state": RunState(fields["state"])}))
reader = sqlite3.connect(store.path)
reader.execute("BEGIN")
reader.execute("SELECT run_id FROM runs").fetchall()
print("created", flush=True)
sys.stdin.read()
"""


def test_cold_start_writers_share_one_private_ledger(ledger: SqliteRunStore) -> None:
    run_ids = [f"run{number:04}" for number in range(1, 7)]
    mask = os.umask(0)
    try:
        writers = [
            python(COLD_START, str(ledger.home), json.dumps(asdict(make_run(run_id))))
            for run_id in run_ids
        ]
    finally:
        os.umask(mask)
    try:
        for writer in writers:
            assert writer.stdin is not None
            writer.stdin.write("go\n")
            writer.stdin.flush()
        for writer in writers:
            assert writer.stdout is not None
            assert writer.stdout.readline() == "created\n"
        modes = {
            path.name: stat.S_IMODE(path.lstat().st_mode) for path in ledger.home.iterdir()
        }
    finally:
        errors = [writer.communicate(timeout=60)[1] for writer in writers]
    assert [writer.returncode for writer in writers] == [0] * 6, errors
    assert modes == {"ledger.db": 0o600, "ledger.db-wal": 0o600, "ledger.db-shm": 0o600}
    assert sorted(run.run_id for run in ledger.list_runs()) == run_ids


def _insert(db: sqlite3.Connection, table: str, row: dict[str, object]) -> None:
    marks = ", ".join("?" * len(row))
    db.execute(f"INSERT INTO {table} ({', '.join(row)}) VALUES ({marks})", tuple(row.values()))


def _sql_run(run_id: str) -> dict[str, object]:
    return {**asdict(make_run(run_id)), "state": "INTAKE"}


def _sql_attempt(attempt_id: int) -> dict[str, object]:
    return {**asdict(make_attempt()), "attempt_id": attempt_id}


def _sql_event(event_id: int) -> dict[str, object]:
    return {
        "event_id": event_id,
        "run_id": "run0001",
        "kind": "gate_result",
        "head_sha": None,
        "from_state": None,
        "to_state": None,
        "detail_json": "{}",
        "created_at": T0,
    }


VERIFIER = {"role": "verifier", "driver": "agy", "vendor": "google"}
BAD_ROWS: list[tuple[str, dict[str, object]]] = [
    ("runs", {"builder_vendor": "Anthropic"}),
    ("runs", {"verifier_vendor": "anthropic"}),
    ("runs", {"verifier_vendor": "anthropic", "allow_same_vendor_verifier": 0}),
    ("runs", {"allow_same_vendor_verifier": 2}),
    ("runs", {"allow_same_vendor_verifier": None}),
    ("runs", {"state": "BOGUS"}),
    ("runs", {"state": None}),
    ("runs", {"pending_action": "deploy"}),
    ("runs", {"fix_rounds_used": -1}),
    ("runs", {"fix_rounds_used": "one"}),
    ("runs", {"pr_number": 0}),
    ("runs", {"pr_number": 1.5}),
    ("runs", {"work_item_id": " \t"}),
    ("runs", {"base_sha": None}),
    ("runs", {"head_sha": ""}),
    ("runs", {"override_sha": "\n"}),
    ("runs", {"run_id": "../escape"}),
    ("runs", {"run_id": "-flag"}),
    ("runs", {"run_id": "x" * 65}),
    ("runs", {"created_at": ""}),
    ("runs", {"block_reason": "stuck\0"}),
    ("runs", {"pr_url": "https://example.test/pull/1\0"}),
    ("attempts", {"role": "judge"}),
    ("attempts", {"driver": "claude", "vendor": "google"}),
    ("attempts", {"effort": "max"}),
    ("attempts", {"status": "PASS"}),
    ("attempts", {"model": " "}),
    ("attempts", {"cost_usd": -0.01}),
    ("attempts", {"cost_usd": "free"}),
    ("attempts", {"duration_s": -1.0}),
    ("attempts", {"cost_usd": 9e999}),
    ("attempts", {"duration_s": 9e999}),
    ("attempts", {"artifact_dir": ""}),
    ("attempts", {"verdict": "PASS"}),
    ("attempts", {**VERIFIER, "head_sha": SHA_A, "verdict": "MAYBE"}),
    ("attempts", {**VERIFIER, "head_sha": SHA_A, "verdict": "PASS", "status": "denied"}),
    ("attempts", {**VERIFIER, "verdict": "PASS", "head_sha": None}),
    ("attempts", {**VERIFIER, "verdict": "FAIL"}),
    ("attempts", {"role": "verifier"}),
    ("attempts", {"status": "running"}),
    ("attempts", {"finished_at": None}),
    ("attempts", {"attempt_id": 0}),
    ("attempts", {"attempt_id": 1}),
    ("attempts", {"run_id": "ghost"}),
    ("attempts", {"pid": 0}),
    ("attempts", {"pid": "one"}),
    ("attempts", {"heartbeat_at": " "}),
    ("attempts", {"last_activity": "x" * 201}),
    ("events", {"kind": "deploy"}),
    ("events", {"detail_json": "[]"}),
    ("events", {"detail_json": "not json"}),
    ("events", {"detail_json": None}),
    ("events", {"from_state": "DONE"}),
    ("events", {"to_state": "intake"}),
    ("events", {"head_sha": " "}),
    ("events", {"event_id": 0}),
    ("events", {"event_id": 1}),
    ("events", {"run_id": "ghost"}),
]


@pytest.mark.parametrize(("table", "change"), BAD_ROWS)
def test_sqlite_itself_refuses_a_bad_row(
    ledger: SqliteRunStore, table: str, change: dict[str, object]
) -> None:
    db = seeded(ledger)
    good = {"runs": _sql_run("run0002"), "attempts": _sql_attempt(9), "events": _sql_event(9)}
    bad = {"runs": _sql_run("run0003"), "attempts": _sql_attempt(10), "events": _sql_event(10)}
    _insert(db, table, good[table])
    with pytest.raises(sqlite3.IntegrityError):
        _insert(db, table, bad[table] | change)


CLEAN_TEXT: dict[str, dict[str, object]] = {
    "runs": {
        "head_sha": SHA_A,
        "block_reason": "waiting on ci",
        "pending_action": "push",
        "override_sha": SHA_A,
        "pr_url": "https://example.test/pull/1",
    },
    "attempts": {
        **VERIFIER,
        "head_sha": "f" * 40,
        "verdict": "PASS",
        "heartbeat_at": T1,
        "last_activity": "Read src/app.txt",
    },
    "events": {"head_sha": SHA_A, "from_state": "INTAKE", "to_state": "EXECUTING"},
}


@pytest.mark.parametrize("table", CLEAN_TEXT)
def test_sqlite_refuses_a_nul_byte_in_every_text_column(ledger: SqliteRunStore, table: str) -> None:
    db = seeded(ledger)
    rows = {"runs": _sql_run("run0003"), "attempts": _sql_attempt(10), "events": _sql_event(10)}
    row = rows[table] | CLEAN_TEXT[table]
    info = db.execute(f"PRAGMA table_xinfo({table})").fetchall()
    columns = [name for _, name, kind, *_ in info if kind == "TEXT"]
    accepted: list[str] = []
    for change in [{}, *({column: f"{row[column]}\0"} for column in columns)]:
        db.execute("SAVEPOINT probe")
        try:
            _insert(db, table, row | change)
            accepted.append(next(iter(change), "clean row"))
        except sqlite3.IntegrityError:
            pass
        db.execute("ROLLBACK TO probe")
    assert sorted(columns) == sorted(name for name, value in row.items() if isinstance(value, str))
    assert accepted == ["clean row"]


@pytest.mark.parametrize(
    "statement",
    [
        "UPDATE attempts SET driver = 'agy', vendor = 'google' WHERE attempt_id = 1",
        "UPDATE attempts SET driver = 'claude', vendor = 'anthropic' WHERE attempt_id = 2",
        "UPDATE attempts SET verdict = 'FAIL' WHERE attempt_id = 1",
        "UPDATE attempts SET head_sha = NULL WHERE attempt_id = 2",
        "UPDATE attempts SET status = 'running' WHERE attempt_id = 2",
        "UPDATE runs SET builder_vendor = 'google', verifier_vendor = 'anthropic'",
        "UPDATE runs SET run_id = 'run0009'",
        "DELETE FROM runs",
    ],
)
def test_sqlite_itself_refuses_a_bad_update(ledger: SqliteRunStore, statement: str) -> None:
    db = seeded(ledger)
    with pytest.raises(sqlite3.IntegrityError):
        db.execute(statement)
    assert snapshot(ledger) != ()


@pytest.mark.parametrize(
    "tamper",
    [
        "PRAGMA user_version = 0",
        "PRAGMA user_version = 2",
        "PRAGMA user_version = 3",
        "PRAGMA user_version = 5",
        "PRAGMA user_version = -1",
        "DROP INDEX idx_one_verdict_per_sha",
        "DROP TRIGGER trg_attempt_vendor_update",
        "CREATE TABLE extra (x INTEGER) STRICT",
    ],
)
def test_a_ledger_with_another_schema_fails_closed(ledger: SqliteRunStore, tamper: str) -> None:
    ledger.create_run(make_run())
    db = raw(ledger)
    db.execute(tamper)
    schema = db.execute("SELECT name, sql FROM sqlite_schema ORDER BY name").fetchall()
    version = db.execute("PRAGMA user_version").fetchone()
    db.close()
    before = ledger.path.read_bytes()
    with pytest.raises(StoreError, match="schema"):
        ledger.get_run("run0001")
    with pytest.raises(StoreError, match="schema"):
        ledger.create_run(make_run("run0002"))
    assert ledger.path.read_bytes() == before
    db = raw(ledger)
    assert db.execute("SELECT name, sql FROM sqlite_schema ORDER BY name").fetchall() == schema
    assert db.execute("PRAGMA user_version").fetchone() == version


def test_a_foreign_database_is_left_alone(ledger: SqliteRunStore) -> None:
    ledger.home.mkdir(parents=True)
    db = sqlite3.connect(ledger.path)
    db.execute("CREATE TABLE notes (body TEXT)")
    db.execute("INSERT INTO notes VALUES ('mine')")
    db.commit()
    db.close()
    before = ledger.path.read_bytes()
    with pytest.raises(StoreError, match="has schema version 0"):
        ledger.list_runs()
    with pytest.raises(StoreError, match="has schema version 0"):
        ledger.create_run(make_run())
    assert ledger.path.read_bytes() == before
    db = sqlite3.connect(ledger.path)
    assert db.execute("SELECT name FROM sqlite_schema").fetchall() == [("notes",)]
    assert db.execute("PRAGMA user_version").fetchone() == (0,)


def test_a_file_that_is_not_a_database_fails_closed(ledger: SqliteRunStore, tmp_path: Path) -> None:
    ledger.home.mkdir(parents=True)
    ledger.path.write_text("not sqlite at all, just text that is long enough to have a header\n")
    before = ledger.path.read_bytes()
    with pytest.raises(StoreError, match="file is not a database"):
        ledger.list_runs()
    with pytest.raises(StoreError, match="file is not a database"):
        ledger.create_run(make_run())
    assert ledger.path.read_bytes() == before
    assert sorted(path.name for path in ledger.home.iterdir()) == ["ledger.db"]
    blocked = SqliteRunStore(tmp_path / "file-not-dir")
    (tmp_path / "file-not-dir").write_text("x")
    with pytest.raises(StoreError, match="cannot open ledger"):
        blocked.create_run(make_run())


@pytest.mark.parametrize("suffix", ["", "-wal", "-shm", "-journal"])
def test_ledger_symlinks_fail_closed(ledger: SqliteRunStore, tmp_path: Path, suffix: str) -> None:
    outside = tmp_path / "outside"
    outside.mkdir()
    ledger.home.mkdir(parents=True)
    (ledger.home / f"ledger.db{suffix}").symlink_to(outside / "target")
    with pytest.raises(StoreError, match="is a symlink"):
        ledger.create_run(make_run())
    with pytest.raises(StoreError, match="is a symlink"):
        ledger.list_runs()
    assert list(outside.iterdir()) == []


@pytest.mark.parametrize("suffix", ["", "-wal", "-shm", "-journal"])
def test_ledger_paths_that_are_not_files_fail_closed(ledger: SqliteRunStore, suffix: str) -> None:
    (ledger.home / f"ledger.db{suffix}").mkdir(parents=True)
    with pytest.raises(StoreError, match="is not a regular file"):
        ledger.create_run(make_run())
    with pytest.raises(StoreError, match="is not a regular file"):
        ledger.list_runs()


def test_a_writer_that_loses_the_creation_race_keeps_the_winners_runs(
    ledger: SqliteRunStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    ledger.create_run(make_run())
    checks = iter([False])
    monkeypatch.setattr(SqliteRunStore, "_ledger_exists", lambda _: next(checks, True))
    ledger.create_run(make_run("run0002"))
    assert sorted(run.run_id for run in ledger.list_runs()) == ["run0001", "run0002"]
    assert sorted(path.name for path in ledger.home.iterdir()) == ["ledger.db"]


def test_a_ledger_that_vanishes_before_the_open_is_not_recreated(
    ledger: SqliteRunStore, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(SqliteRunStore, "_ledger_exists", lambda _: True)
    ledger.home.mkdir()
    with pytest.raises(StoreError, match="cannot open ledger"):
        ledger.get_run("run0001")
    with pytest.raises(StoreError, match="cannot open ledger"):
        ledger.list_runs()
    assert list(ledger.home.iterdir()) == []


@pytest.mark.parametrize("name", ["runs", "run_dir", "pr-draft.json"])
def test_ledger_pr_draft_symlinks_fail_closed(
    ledger: SqliteRunStore, tmp_path: Path, name: str
) -> None:
    outside = tmp_path / "outside"
    outside.mkdir()
    ledger.create_run(make_run())
    if name == "runs":
        ledger.runs_dir.symlink_to(outside, target_is_directory=True)
    elif name == "run_dir":
        ledger.runs_dir.mkdir()
        (ledger.runs_dir / "run0001").symlink_to(outside, target_is_directory=True)
    else:
        (ledger.runs_dir / "run0001").mkdir(parents=True)
        (ledger.runs_dir / "run0001" / name).symlink_to(outside / name)
    with pytest.raises(StoreError, match="is a symlink"):
        ledger.save_pr_draft("run0001", "title", "body")
    with pytest.raises(StoreError, match="is a symlink"):
        ledger.load_pr_draft("run0001")
    assert list(outside.iterdir()) == []


HOLD_LOCK = """
import sys
from pathlib import Path
from factory.store import acquire_repo_lock
with acquire_repo_lock(Path(sys.argv[1]), sys.argv[2]):
    print("locked", flush=True)
    sys.stdin.read()
"""


def _hold(home: Path, repo_id: str = "widgets") -> subprocess.Popen[str]:
    child = python(HOLD_LOCK, str(home), repo_id)
    assert child.stdout is not None
    assert child.stdout.readline() == "locked\n"
    return child


def _try_lock(home: Path, repo_id: str = "widgets") -> str:
    outcome = ["still waiting"]

    def attempt() -> None:
        try:
            with acquire_repo_lock(home, repo_id):
                outcome[0] = "acquired"
        except RepoLockedError:
            outcome[0] = "locked"

    worker = threading.Thread(target=attempt, daemon=True)
    worker.start()
    worker.join(timeout=1)
    return outcome[0]


def test_a_repo_lock_held_by_another_process_fails_fast_until_released(tmp_path: Path) -> None:
    home = tmp_path / "home"
    child = _hold(home)
    assert _try_lock(home) == "locked"
    assert _try_lock(home, "gadgets") == "acquired"
    assert child.stdin is not None
    child.stdin.close()
    assert child.wait(timeout=10) == 0
    assert _try_lock(home) == "acquired"


def test_a_repo_lock_dies_with_its_holder(tmp_path: Path) -> None:
    home = tmp_path / "home"
    child = _hold(home)
    assert RepoLock(home, "widgets").is_busy()
    child.kill()
    child.wait(timeout=10)
    assert not RepoLock(home, "widgets").is_busy()
    assert _try_lock(home) == "acquired"


def test_asking_whether_a_repo_is_busy_leaves_no_trace(tmp_path: Path) -> None:
    home = tmp_path / "home"
    lock = RepoLock(home, "widgets")
    assert not lock.is_busy()
    assert not home.exists()
    with lock:
        assert RepoLock(home, "widgets").is_busy()
        assert not RepoLock(home, "gadgets").is_busy()
        assert _try_lock(home) == "locked"
    assert not lock.is_busy()
    assert _try_lock(home) == "acquired"
    lock.path.unlink()
    lock.path.symlink_to(tmp_path / "elsewhere")
    with pytest.raises(StoreError, match="cannot open repo lock"):
        lock.is_busy()


def test_a_repo_lock_is_exclusive_in_one_process_and_freed_on_error(tmp_path: Path) -> None:
    home = tmp_path / "home"
    with pytest.raises(ValueError, match="boom"), acquire_repo_lock(home, "widgets"):
        assert _try_lock(home) == "locked"
        raise ValueError("boom")
    assert _try_lock(home) == "acquired"
    path = home / "locks" / "widgets.lock"
    assert stat.S_IMODE(path.stat().st_mode) == 0o600
    assert stat.S_IMODE(path.parent.stat().st_mode) == 0o700


def test_a_repo_lock_object_tracks_its_hold_and_makes_its_file_private(tmp_path: Path) -> None:
    home = tmp_path / "home"
    path = home / "locks" / "widgets.lock"
    path.parent.mkdir(parents=True)
    path.touch()
    path.chmod(0o644)
    lock = RepoLock(home, "widgets")

    def state() -> tuple[bool, str]:
        return lock.is_held, _try_lock(home)

    assert lock.path == path
    assert state() == (False, "acquired")
    assert lock.acquire() is lock
    assert stat.S_IMODE(path.stat().st_mode) == 0o600
    assert state() == (True, "locked")
    with pytest.raises(StoreError, match="already held"):
        lock.acquire()
    lock.release()
    lock.release()
    assert state() == (False, "acquired")
    with lock as entered:
        assert entered is lock
        assert state() == (True, "locked")
    assert state() == (False, "acquired")
    with acquire_repo_lock(home, "widgets") as lock:
        assert state() == (True, "locked")
    assert state() == (False, "acquired")


@pytest.mark.parametrize("repo_id", ["", "..", "../escape", "a/b", ".hidden", "Widgets", "a b"])
def test_a_repo_lock_refuses_unsafe_repo_ids(tmp_path: Path, repo_id: str) -> None:
    with pytest.raises(StoreError, match="repo id"), acquire_repo_lock(tmp_path / "home", repo_id):
        pass
    assert not (tmp_path / "home").exists()


@pytest.mark.parametrize("name", ["locks", "widgets.lock"])
def test_a_repo_lock_refuses_symlinks(tmp_path: Path, name: str) -> None:
    home, outside = tmp_path / "home", tmp_path / "outside"
    outside.mkdir()
    if name == "locks":
        home.mkdir()
        (home / "locks").symlink_to(outside, target_is_directory=True)
    else:
        (home / "locks").mkdir(parents=True)
        (home / "locks" / name).symlink_to(outside / name)
    with pytest.raises(StoreError, match="is a symlink"), acquire_repo_lock(home, "widgets"):
        pass
    assert list(outside.iterdir()) == []


@pytest.mark.parametrize("link", ["runs/run9999", "runs/run9999/status.json"])
def test_a_dangling_run_symlink_fails_closed(tmp_path: Path, link: str) -> None:
    home = tmp_path / "home"
    path = home / link
    path.parent.mkdir(parents=True)
    path.symlink_to(tmp_path / "nonexistent")
    with pytest.raises(StoreError, match="is a symlink"):
        JsonRunStore(home).list_runs()
    with pytest.raises(StoreError, match="is a symlink"):
        import_json_runs(home, SqliteRunStore(home))
    assert sorted(entry.name for entry in home.iterdir()) == ["runs"]
    assert not (tmp_path / "nonexistent").exists()


def _m1_home(tmp_path: Path) -> tuple[Path, JsonRunStore]:
    home = tmp_path / "home"
    m1 = JsonRunStore(home)
    m1.create_run(make_run("run0001", "2026-12-17T09:00:00.000000+00:00"))
    m1.record_attempt(make_attempt("run0001"))
    m1.record_attempt(make_attempt("run0001", "verifier"))
    m1.record_event("run0001", "transition", from_state=S.INTAKE, to_state=S.BASELINE_CHECKING)
    m1.record_event("run0001", "gate_result", head_sha=SHA_B, detail={"gate": "tier3"})
    m1.save_pr_draft("run0001", "fix: parser", "## Why\n\nBecause.\n")
    m1.create_run(replace(make_run("run0002"), pending_action="push", state=S.VERIFIED))
    return home, m1


def _ledger_view(store: Store) -> list[tuple[object, ...]]:
    return [snapshot(store, run.run_id) for run in store.list_runs()]


def _files(root: Path) -> dict[Path, bytes]:
    return {path: path.read_bytes() for path in sorted(root.rglob("*")) if path.is_file()}


def test_import_json_runs_copies_each_m1_run_exactly_once(tmp_path: Path) -> None:
    home, m1 = _m1_home(tmp_path)
    before = _files(home / "runs")
    ledger = SqliteRunStore(home)
    assert import_json_runs(home, ledger) == 2
    imported = _ledger_view(ledger)
    assert imported == _ledger_view(m1)
    assert import_json_runs(home, ledger) == 0
    assert _ledger_view(ledger) == imported
    assert _files(home / "runs") == before
    assert ledger.load_pr_draft("run0001") == ("fix: parser", "## Why\n\nBecause.\n")
    assert ledger.has_passing_verdict("run0001", SHA_B)
    assert ledger.record_attempt(make_attempt("run0001")).attempt_id == 3
    ledger.record_event("run0001", "gate_result")
    assert [e["event_id"] for e in ledger.get_events("run0001")] == [1, 2, 3]


def test_import_json_runs_fails_closed_on_a_corrupt_status_file(tmp_path: Path) -> None:
    home, _ = _m1_home(tmp_path)
    (home / "runs" / "run0002" / "status.json").write_text("{not json")
    ledger = SqliteRunStore(home)
    with pytest.raises(StoreError, match="corrupt JSON"):
        import_json_runs(home, ledger)
    assert ledger.list_runs() == ()


def test_import_json_runs_keeps_runs_the_ledger_already_has(tmp_path: Path) -> None:
    home, m1 = _m1_home(tmp_path)
    ledger = SqliteRunStore(home)
    owned = replace(make_run("run0001"), work_item_id="ledger-owned")
    ledger.create_run(owned)
    assert import_json_runs(home, ledger) == 1
    assert snapshot(ledger) == (owned, (), ())
    m1.create_run(make_run("run0003"))
    assert import_json_runs(home, ledger) == 1
    assert [run.run_id for run in ledger.list_runs()] == ["run0003", "run0002", "run0001"]


def test_import_json_runs_on_empty_home_does_not_create_ledger(tmp_path: Path) -> None:
    home = tmp_path / "empty-home"
    ledger = SqliteRunStore(home)
    assert import_json_runs(home, ledger) == 0
    assert not ledger.path.exists()
    assert not home.exists()


def test_ledger_opens_cleanly_after_analyze_and_optimize(ledger: SqliteRunStore) -> None:
    ledger.create_run(make_run("run0001"))
    ledger.record_attempt(make_attempt("run0001"))
    db = raw(ledger)
    db.execute("ANALYZE")
    db.execute("PRAGMA optimize")
    assert db.execute("SELECT count(*) FROM sqlite_stat1").fetchone()[0] >= 1
    db.close()
    assert ledger.get_run("run0001").run_id == "run0001"
    assert ledger.list_runs()[0].run_id == "run0001"
    assert ledger.check_health() == ("wal", 1)


def test_check_health_verifies_empty_home_without_creating_ledger(tmp_path: Path) -> None:
    home = tmp_path / "fresh-home"
    home.mkdir()
    ledger = SqliteRunStore(home)
    assert ledger.check_health() == ("wal", 1)
    assert list(home.iterdir()) == []


RELEASED_SCHEMAS = {
    1: "31814ae2691febd4240584fe1eae11086ce728a3b17bf8a5c13710de06cc6234",
    2: "c7b4047159938398582ba5e3cf757ce2b4e598a5519ee6822d8462e9f9e8674a",
    3: "cd18044736823af7ef5d26e61b61549b4b1ed414d9a66914f738f8ecb59e7418",
}
OLD_VERSIONS = pytest.mark.parametrize("version", RELEASED_SCHEMAS)


@OLD_VERSIONS
def test_a_released_schema_never_changes(version: int) -> None:
    from factory.store import _SCHEMAS

    text = "\n".join(_SCHEMAS[version])
    assert hashlib.sha256(text.encode()).hexdigest() == RELEASED_SCHEMAS[version]


SEEN = AttemptLiveness(pid=4242, heartbeat_at=T1, last_activity="Read src/app.txt")


def _create_old_ledger(
    ledger: SqliteRunStore, version: int
) -> tuple[RunRecord, list[AttemptRecord]]:
    from factory.store import _SCHEMAS

    ledger.home.mkdir(parents=True, exist_ok=True)
    run = make_run("run0001")
    attempts = [
        replace(make_attempt("run0001", "builder"), attempt_id=1),
        replace(make_attempt("run0001", "verifier"), attempt_id=2),
    ]
    db = sqlite3.connect(ledger.path, isolation_level=None)
    try:
        db.execute("PRAGMA journal_mode = WAL")
        for statement in _SCHEMAS[version]:
            db.execute(statement)
        db.execute(f"PRAGMA user_version = {version}")
        row = {**asdict(run), "state": str(run.state)}
        del row["allow_same_vendor_verifier"]
        _insert(db, "runs", row)
        for attempt in attempts:
            _insert(db, "attempts", asdict(attempt) | (asdict(SEEN) if version == 3 else {}))
        _insert(db, "events", _sql_event(1))
    finally:
        db.close()
    return run, attempts


@OLD_VERSIONS
def test_sqlite_migration_preserves_rows_and_matches_a_fresh_schema(
    ledger: SqliteRunStore, version: int
) -> None:
    from factory.store import _expected_schema, _schema

    run, attempts = _create_old_ledger(ledger, version)
    assert ledger.get_run("run0001") == run
    assert list(ledger.get_attempts("run0001")) == attempts
    assert len(ledger.get_events("run0001")) == 1
    assert run.allow_same_vendor_verifier is False
    blank = AttemptLiveness(pid=None, heartbeat_at=None, last_activity=None)
    kept = SEEN if version == 3 else blank
    assert ledger.get_liveness("run0001") == {1: kept, 2: kept}
    db = raw(ledger)
    try:
        assert db.execute("PRAGMA user_version").fetchone() == (4,)
        assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
        assert db.execute("PRAGMA foreign_key_check").fetchall() == []
        assert _schema(db) == _expected_schema()
        _insert(
            db,
            "attempts",
            {**_sql_attempt(3), "role": "builder", "driver": "agy", "vendor": "anthropic"},
        )
        _insert(
            db,
            "attempts",
            {**_sql_attempt(4), "role": "verifier", "driver": "agy", "vendor": "google"},
        )
        with pytest.raises(sqlite3.IntegrityError):
            _insert(
                db,
                "attempts",
                {**_sql_attempt(5), "role": "verifier", "driver": "claude", "vendor": "google"},
            )
        with pytest.raises(sqlite3.IntegrityError):
            _insert(
                db,
                "attempts",
                {**_sql_attempt(6), "role": "builder", "driver": "agy", "vendor": "google"},
            )
        same = {**_sql_run("run0002"), "verifier_vendor": "anthropic"}
        with pytest.raises(sqlite3.IntegrityError):
            _insert(db, "runs", same)
        _insert(db, "runs", {**same, "allow_same_vendor_verifier": 1})
    finally:
        db.close()


@OLD_VERSIONS
def test_sqlite_migration_refuses_a_tampered_schema(
    ledger: SqliteRunStore, version: int
) -> None:
    _create_old_ledger(ledger, version)
    db = raw(ledger)
    db.execute("DROP TRIGGER trg_attempt_vendor")
    db.close()
    before = ledger.path.read_bytes()
    with pytest.raises(StoreError, match=f"version {version} schema"):
        ledger.get_run("run0001")
    assert ledger.path.read_bytes() == before
    db = raw(ledger)
    try:
        assert db.execute("PRAGMA user_version").fetchone() == (version,)
    finally:
        db.close()


@OLD_VERSIONS
def test_sqlite_migration_is_safe_under_concurrent_open(
    ledger: SqliteRunStore, version: int
) -> None:
    run, attempts = _create_old_ledger(ledger, version)
    before = content(ledger.path)
    script = (
        "import sys; from pathlib import Path; "
        "from factory.store import SqliteRunStore; "
        "s = SqliteRunStore(Path(sys.argv[1])); "
        "print(s.get_run('run0001').run_id, len(s.get_attempts('run0001')))"
    )
    procs = [python(script, str(ledger.home)) for _ in range(4)]
    results = [proc.communicate(timeout=30) for proc in procs]
    assert [proc.returncode for proc in procs] == [0] * 4, results
    assert [out.strip() for out, _ in results] == [f"{run.run_id} {len(attempts)}"] * 4
    assert raw(ledger).execute("PRAGMA user_version").fetchone() == (4,)
    assert copies(ledger) == {f"ledger.db.v{version}-backup": before}
    assert "".join(err for _, err in results).count("upgraded ledger") == 1


@OLD_VERSIONS
def test_sqlite_migration_refuses_orphan_foreign_key(
    ledger: SqliteRunStore, version: int
) -> None:
    _create_old_ledger(ledger, version)
    db = raw(ledger)
    db.execute("PRAGMA foreign_keys = OFF")
    _insert(db, "attempts", {**_sql_attempt(9), "run_id": "missing"})
    db.close()
    with pytest.raises(StoreError, match="foreign key check"):
        ledger.get_run("run0001")
    db = raw(ledger)
    try:
        assert db.execute("PRAGMA user_version").fetchone() == (version,)
    finally:
        db.close()


@OLD_VERSIONS
def test_sqlite_migration_keeps_rowids(ledger: SqliteRunStore, version: int) -> None:
    _create_old_ledger(ledger, version)
    db = raw(ledger)
    db.execute("UPDATE attempts SET rowid = 70 WHERE attempt_id = 1")
    db.execute("UPDATE runs SET rowid = 50")
    db.close()
    ledger.get_run("run0001")
    db = raw(ledger)
    rows = db.execute("SELECT rowid, attempt_id FROM attempts ORDER BY rowid").fetchall()
    assert rows == [(2, 2), (70, 1)]
    assert db.execute("SELECT rowid, run_id FROM runs").fetchall() == [(50, "run0001")]


Content = tuple[int, tuple[str, ...]]


def content(path: Path, how: str = "mode=ro") -> Content:
    db = sqlite3.connect(f"{path.as_uri()}?{how}", uri=True)
    try:
        (version,) = db.execute("PRAGMA user_version").fetchone()
        return version, tuple(db.iterdump())
    finally:
        db.close()


def copies(ledger: SqliteRunStore) -> dict[str, Content]:
    return {path.name: content(path, "immutable=1") for path in ledger.home.glob("ledger.db.v*")}


@OLD_VERSIONS
def test_an_upgrade_first_keeps_a_private_copy_of_the_old_ledger(
    ledger: SqliteRunStore, version: int
) -> None:
    _create_old_ledger(ledger, version)
    writer = raw(ledger)
    writer.execute("UPDATE runs SET fix_rounds_used = 2")
    assert ledger.path.with_name("ledger.db-wal").stat().st_size > 0
    before = content(ledger.path)
    assert before[0] == version

    ledger.list_runs()
    writer.close()
    assert content(ledger.path)[0] == 4
    copy = ledger.home / f"ledger.db.v{version}-backup"
    assert stat.S_IMODE(copy.stat().st_mode) == 0o600
    assert copies(ledger) == {copy.name: before}


def test_an_upgrade_never_overwrites_a_copy(ledger: SqliteRunStore) -> None:
    _create_old_ledger(ledger, 3)
    first = content(ledger.path)
    ledger.list_runs()
    copy = ledger.home / "ledger.db.v3-backup"
    kept = copy.read_bytes()

    ledger.path.write_bytes(kept)
    ledger.list_runs()
    assert copies(ledger) == {copy.name: first}

    ledger.path.write_bytes(kept)
    db = raw(ledger)
    db.execute("UPDATE runs SET fix_rounds_used = 2")
    db.close()
    second = content(ledger.path)
    ledger.list_runs()
    assert copies(ledger) == {copy.name: first, f"{copy.name}-2": second}
    assert copy.read_bytes() == kept


def test_an_upgrade_does_not_start_when_the_copy_fails(ledger: SqliteRunStore) -> None:
    _create_old_ledger(ledger, 3)
    before = _files(ledger.home)
    script = (
        "import resource, sys; from pathlib import Path; "
        "from factory.store import SqliteRunStore; "
        "resource.setrlimit(resource.RLIMIT_FSIZE, (40000, 40000)); "
        "SqliteRunStore(Path(sys.argv[1])).list_runs()"
    )
    _, err = python(script, str(ledger.home)).communicate(timeout=30)
    assert "StoreError: cannot copy ledger" in err
    assert _files(ledger.home) == before


DIE_AT_STEP = """
import os, signal, sqlite3, sys
from pathlib import Path
from factory.store import SqliteRunStore

left = int(sys.argv[2])

def step(name):
    global left
    left -= 1
    if left == 0:
        print(name, flush=True)
        os.kill(os.getpid(), signal.SIGKILL)

class Connection(sqlite3.Connection):
    def execute(self, sql, *args):
        step(sql.split("(")[0].strip())
        return super().execute(sql, *args)

    def backup(self, target):
        super().backup(target, pages=4, progress=lambda *_: step("copying"))

connect = sqlite3.connect
sqlite3.connect = lambda *args, **kwargs: connect(*args, factory=Connection, **kwargs)
sys.addaudithook(
    lambda event, args: step(event) if event in ("open", "os.link", "os.remove") else None
)
SqliteRunStore(Path(sys.argv[1])).list_runs()
"""


@pytest.mark.parametrize("version", [2, 3])
def test_a_kill_at_any_step_of_an_upgrade_leaves_a_ledger_the_next_command_recovers(
    tmp_path: Path, version: int
) -> None:
    killed_at: list[str] = []
    for step in itertools.count(1):
        ledger = SqliteRunStore(tmp_path / str(step))
        _create_old_ledger(ledger, version)
        before = content(ledger.path)
        child = python(DIE_AT_STEP, str(ledger.home), str(step))
        out, err = child.communicate(timeout=30)
        kept = {f"ledger.db.v{version}-backup": before}
        if child.returncode == 0:
            break
        assert child.returncode == -signal.SIGKILL, err
        killed_at.append(out.strip())
        if content(ledger.path) != before:
            assert content(ledger.path)[0] == 4
            assert copies(ledger) == kept
        assert copies(ledger) in ({}, kept)

        assert len(ledger.list_runs()) == 1
        assert content(ledger.path)[0] == 4
        assert copies(ledger) == kept
        assert list(ledger.home.glob(".*")) == []
    assert {"copying", "os.link", "DROP TABLE runs", "COMMIT"} <= set(killed_at)


def test_a_beat_shows_the_last_sign_of_life_of_a_running_attempt(ledger: SqliteRunStore) -> None:
    ledger.create_run(make_run())
    ledger.record_attempt(make_attempt())
    attempt = ledger.start_attempt(running(make_attempt()))
    before = snapshot(ledger)
    ledger.beat_attempt("run0001", 2, WorkerBeat(pid=4242, last_activity=None))
    first = ledger.get_liveness("run0001")[2]
    ledger.beat_attempt("run0001", 2, WorkerBeat(pid=4242, last_activity="Read src/app.txt"))
    seen = ledger.get_liveness("run0001")
    assert (first.pid, first.last_activity) == (4242, None)
    assert (seen[2].pid, seen[2].last_activity) == (4242, "Read src/app.txt")
    assert first.heartbeat_at is not None and seen[2].heartbeat_at is not None
    assert attempt.started_at < first.heartbeat_at < seen[2].heartbeat_at
    assert seen[1] == AttemptLiveness(pid=None, heartbeat_at=None, last_activity=None)
    assert snapshot(ledger) == before


def test_a_finished_attempt_keeps_its_last_beat_and_takes_no_more(ledger: SqliteRunStore) -> None:
    ledger.create_run(make_run())
    ledger.start_attempt(running(make_attempt()))
    ledger.beat_attempt("run0001", 1, WorkerBeat(pid=4242, last_activity="Edit src/app.txt"))
    last = ledger.get_liveness("run0001")
    ledger.finish_attempt(
        "run0001",
        1,
        head_sha=SHA_B,
        status="done",
        verdict=None,
        cost_usd=0.1,
        duration_s=1.0,
        finished_at=T1,
    )
    ledger.beat_attempt("run0001", 1, WorkerBeat(pid=9, last_activity="Read late.txt"))
    assert ledger.get_liveness("run0001") == last
    assert last[1].pid == 4242


def test_a_beat_the_ledger_cannot_take_is_a_store_error(ledger: SqliteRunStore) -> None:
    beat = WorkerBeat(pid=4242, last_activity=None)
    with pytest.raises(StoreError, match="no run"):
        ledger.beat_attempt("run0001", 1, beat)
    ledger.create_run(make_run())
    ledger.start_attempt(running(make_attempt()))
    with pytest.raises(StoreError):
        ledger.beat_attempt("run0001", 1, replace(beat, last_activity="x" * 201))


@JSON_ONLY
def test_the_json_store_takes_beats_but_holds_no_liveness(store: JsonRunStore) -> None:
    store.create_run(make_run())
    store.start_attempt(running(make_attempt()))
    before = status_path(store).read_bytes()
    store.beat_attempt("run0001", 1, WorkerBeat(pid=4242, last_activity=None))
    assert store.get_liveness("run0001") == {}
    assert status_path(store).read_bytes() == before


def read_only(ledger: SqliteRunStore) -> SqliteRunStore:
    return SqliteRunStore(ledger.home, read_only=True)


def test_a_read_only_store_reads_the_ledger_and_leaves_its_bytes_alone(
    ledger: SqliteRunStore,
) -> None:
    seeded(ledger).close()
    before = ledger.path.read_bytes()
    reader = read_only(ledger)
    assert reader.list_runs() == ledger.list_runs()
    assert snapshot(reader) == snapshot(ledger)
    assert set(reader.get_liveness("run0001")) == {1, 2}
    assert ledger.path.read_bytes() == before

    writer = raw(ledger)
    writer.execute("UPDATE runs SET fix_rounds_used = 2")
    assert reader.get_run("run0001").fix_rounds_used == 2
    writer.close()


def test_a_read_only_store_shows_a_missing_ledger_as_no_runs(ledger: SqliteRunStore) -> None:
    reader = read_only(ledger)
    assert reader.list_runs() == ()
    assert (reader.last_event_cursor(), reader.events_since(0, 10)) == (0, ())
    with pytest.raises(StoreError, match="read-only"):
        reader.create_run(make_run())
    assert not ledger.home.exists()


def test_a_read_only_store_refuses_every_write(ledger: SqliteRunStore) -> None:
    seeded(ledger).close()
    ledger.save_pr_draft("run0001", "Title", "Body")
    before = _files(ledger.home / "runs"), ledger.path.read_bytes()
    reader = read_only(ledger)
    writes: list[Callable[[], object]] = [
        lambda: reader.create_run(make_run("run0002")),
        lambda: reader.update_run(make_run()),
        lambda: reader.transition_run("run0001", S.BASELINE_CHECKING),
        lambda: reader.record_attempt(make_attempt()),
        lambda: reader.beat_attempt("run0001", 1, WorkerBeat(pid=1, last_activity=None)),
        lambda: reader.record_event("run0001", "gate_result"),
        lambda: reader.save_pr_draft("run0001", "Other", "Body"),
    ]
    for write in writes:
        with pytest.raises(StoreError, match="read-only"):
            write()
    assert (_files(ledger.home / "runs"), ledger.path.read_bytes()) == before


@OLD_VERSIONS
def test_a_read_only_store_names_the_command_that_upgrades_an_old_ledger(
    ledger: SqliteRunStore, version: int
) -> None:
    _create_old_ledger(ledger, version)
    before = ledger.path.read_bytes()
    with pytest.raises(StoreError, match=f"schema version {version}.*hstack status"):
        read_only(ledger).list_runs()
    assert ledger.path.read_bytes() == before
    assert copies(ledger) == {}
    ledger.list_runs()
    assert len(read_only(ledger).list_runs()) == 1


def test_events_since_follows_every_run_in_insert_order(ledger: SqliteRunStore) -> None:
    ledger.create_run(make_run("run0001"))
    ledger.create_run(make_run("run0002"))
    ledger.record_event("run0002", "gate_result", head_sha=SHA_A, detail={"passed": True})
    ledger.record_event("run0001", "override")
    ledger.record_event("run0002", "gate_result")

    first = ledger.events_since(0, 2)
    assert [(event["run_id"], event["event_id"]) for _, event in first] == [
        ("run0002", 1),
        ("run0001", 1),
    ]
    assert first[0][1] == ledger.get_events("run0002")[0]
    rest = ledger.events_since(first[-1][0], 2)
    assert [(event["run_id"], event["event_id"]) for _, event in rest] == [("run0002", 2)]
    assert ledger.last_event_cursor() == rest[-1][0]
    assert ledger.events_since(ledger.last_event_cursor(), 2) == ()
