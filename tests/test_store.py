import fcntl
import json
import os
import stat
import threading
from collections.abc import Callable
from dataclasses import replace
from pathlib import Path
from typing import Any

import pytest

from factory.store import JsonRunStore, StoreError, check_run_id
from factory.types import AttemptRecord, RunRecord, RunState

SHA_A = "a" * 40
SHA_B = "b" * 40
T0 = "2026-12-18T10:00:00.000000+00:00"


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


@pytest.fixture
def store(tmp_path: Path) -> JsonRunStore:
    return JsonRunStore(tmp_path / "home")


def status_path(store: JsonRunStore, run_id: str = "run0001") -> Path:
    return store.runs_dir / run_id / "status.json"


def test_run_round_trips_every_field(store: JsonRunStore) -> None:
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
    assert status_path(store).parent == store.runs_dir / "run0001"


def test_status_file_is_private_json_and_leaves_no_temp_files(store: JsonRunStore) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt())
    store.record_event("run0001", "transition", from_state=RunState.INTAKE)
    path = status_path(store)
    assert stat.S_IMODE(path.stat().st_mode) == 0o600
    assert stat.S_IMODE((path.parent / ".lock").stat().st_mode) == 0o600
    assert json.loads(path.read_text())["run"]["state"] == "INTAKE"
    assert sorted(p.name for p in path.parent.iterdir()) == [".lock", "status.json"]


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


def test_attempt_ids_are_monotonic_per_run(store: JsonRunStore) -> None:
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


def test_attempt_for_a_missing_run_is_refused(store: JsonRunStore) -> None:
    with pytest.raises(StoreError, match="no run"):
        store.record_attempt(make_attempt("ghost"))


def test_events_log_in_order_with_detail(store: JsonRunStore) -> None:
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


def test_event_detail_must_be_json(store: JsonRunStore) -> None:
    store.create_run(make_run())
    with pytest.raises(StoreError, match="not JSON"):
        store.record_event("run0001", "gate_result", detail={"path": Path("/x")})
    assert store.get_events("run0001") == ()


def test_pr_draft_round_trips(store: JsonRunStore) -> None:
    store.create_run(make_run())
    path = store.save_pr_draft("run0001", "fix: parser", "## Why\n\nBecause.\n")
    assert path == store.runs_dir / "run0001" / "pr-draft.json"
    assert store.load_pr_draft("run0001") == ("fix: parser", "## Why\n\nBecause.\n")


@pytest.mark.parametrize(
    ("title", "body"), [("", "body"), ("title", "  \n"), ("two\nlines", "body")]
)
def test_pr_draft_rejects_bad_title_or_body(store: JsonRunStore, title: str, body: str) -> None:
    store.create_run(make_run())
    with pytest.raises(StoreError):
        store.save_pr_draft("run0001", title, body)
    with pytest.raises(StoreError, match="no PR draft"):
        store.load_pr_draft("run0001")


def test_pr_draft_needs_an_existing_run(store: JsonRunStore) -> None:
    with pytest.raises(StoreError, match="no run"):
        store.save_pr_draft("ghost", "title", "body")


def test_list_runs_is_newest_first_and_skips_junk(store: JsonRunStore) -> None:
    assert store.list_runs() == ()
    store.create_run(make_run("old", "2026-12-17T09:00:00.000000+00:00"))
    store.create_run(make_run("new", "2026-12-18T09:00:00.000000+00:00"))
    store.create_run(make_run("west", "2026-12-18T08:00:00.000000-03:00"))
    (store.runs_dir / ".DS_Store").write_text("junk")
    (store.runs_dir / "half-created").mkdir()
    assert [run.run_id for run in store.list_runs()] == ["west", "new", "old"]


def test_duplicate_run_is_rejected_and_the_first_survives(store: JsonRunStore) -> None:
    run = make_run()
    store.create_run(run)
    store.record_event("run0001", "transition")
    with pytest.raises(StoreError, match="already exists"):
        store.create_run(replace(run, work_item_id="other"))
    assert store.get_run("run0001") == run
    assert len(store.get_events("run0001")) == 1


def test_a_half_created_run_directory_can_still_be_created(store: JsonRunStore) -> None:
    (store.runs_dir / "run0001").mkdir(parents=True)
    store.create_run(make_run())
    assert store.get_run("run0001") == make_run()


def test_update_of_a_missing_run_is_refused(store: JsonRunStore) -> None:
    with pytest.raises(StoreError, match="no run"):
        store.update_run(make_run())
    assert not status_path(store).exists()


@pytest.mark.parametrize(
    "run_id",
    ["", "..", "../escape", "a/b", "a\\b", "a\x00b", ".hidden", "-flag", "a.b", "x" * 65, "é"],
)
def test_unsafe_run_ids_never_touch_the_filesystem(store: JsonRunStore, run_id: str) -> None:
    with pytest.raises(StoreError, match="run id"):
        check_run_id(run_id)
    with pytest.raises(StoreError, match="run id"):
        store.get_run(run_id)
    with pytest.raises(StoreError, match="run id"):
        store.create_run(make_run(run_id))
    with pytest.raises(StoreError, match="run id"):
        store.load_pr_draft(run_id)
    assert not store.runs_dir.exists()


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
        {"driver": "agy"},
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
    ],
)
def test_corrupt_attempts_fail_closed(store: JsonRunStore, change: dict[str, object]) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt())
    _rewrite(store, lambda doc: doc["attempts"][0].update(change))
    with pytest.raises(StoreError):
        store.get_attempts("run0001")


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
    ],
)
def test_corrupt_events_fail_closed(store: JsonRunStore, change: dict[str, object]) -> None:
    store.create_run(make_run())
    store.record_event("run0001", "transition")
    _rewrite(store, lambda doc: doc["events"][0].update(change))
    with pytest.raises(StoreError):
        store.get_events("run0001")


def test_missing_run_is_a_store_error(store: JsonRunStore) -> None:
    with pytest.raises(StoreError, match="no run"):
        store.get_run("ghost")


def test_a_second_verdict_on_one_head_is_refused_on_write_and_on_read(store: JsonRunStore) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt(role="verifier"))
    with pytest.raises(StoreError, match="second verdict"):
        store.record_attempt(replace(make_attempt(role="verifier"), verdict="FAIL"))
    store.record_attempt(replace(make_attempt(role="verifier"), head_sha=SHA_A, verdict="FAIL"))
    store.record_attempt(replace(make_attempt(role="verifier"), status="failed", verdict=None))
    assert [a.verdict for a in store.get_attempts("run0001")] == ["PASS", "FAIL", None]

    _rewrite(store, lambda doc: doc["attempts"][1].__setitem__("head_sha", SHA_B))
    with pytest.raises(StoreError, match="second verdict"):
        store.get_attempts("run0001")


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
    ],
)
def test_record_attempt_refuses_records_m2_would_reject(
    store: JsonRunStore, change: dict[str, Any]
) -> None:
    store.create_run(make_run())
    with pytest.raises(StoreError):
        store.record_attempt(replace(make_attempt(), **change))
    assert store.get_attempts("run0001") == ()


def test_verdicts_need_a_done_verifier_on_a_head(store: JsonRunStore) -> None:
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
    store: JsonRunStore, change: dict[str, Any]
) -> None:
    with pytest.raises(StoreError):
        store.create_run(replace(make_run(), **change))
    assert not store.runs_dir.exists()


def test_a_status_file_with_an_infinite_cost_fails_closed(store: JsonRunStore) -> None:
    store.create_run(make_run())
    store.record_attempt(make_attempt())
    text = status_path(store).read_text().replace('"cost_usd": 0.25', '"cost_usd": 1e999')
    status_path(store).write_text(text)
    with pytest.raises(StoreError, match="cost_usd"):
        store.get_attempts("run0001")


def test_hstack_home_expands_the_user_directory(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("HOME", str(tmp_path / "user"))
    monkeypatch.chdir(tmp_path)
    store = JsonRunStore(Path("~/hstack-home"))
    store.create_run(make_run())
    assert (tmp_path / "user" / "hstack-home" / "runs" / "run0001" / "status.json").is_file()
    assert not (tmp_path / "~").exists()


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


@pytest.mark.parametrize("name", ["runs", "run_dir", "status.json", "pr-draft.json", ".lock"])
def test_symlinks_in_the_store_fail_closed(store: JsonRunStore, tmp_path: Path, name: str) -> None:
    outside = tmp_path / "outside"
    outside.mkdir()
    _hijack(store, name, outside)
    with pytest.raises(StoreError, match="symlink"):
        if name == "pr-draft.json":
            store.save_pr_draft("run0001", "title", "body")
        elif name == "status.json":
            store.get_run("run0001")
        elif name == ".lock":
            store.update_run(make_run())
        else:
            store.create_run(make_run())
    with pytest.raises(StoreError, match="symlink"):
        if name == "pr-draft.json":
            store.load_pr_draft("run0001")
        elif name == "runs":
            store.list_runs()
        else:
            store.record_event("run0001", "transition")
    assert list(outside.iterdir()) == []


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


def test_concurrent_writers_lose_no_update(store: JsonRunStore) -> None:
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


@pytest.mark.parametrize("sha", ["", " ", "\n"])
def test_blank_shas_are_refused_on_write_and_read(store: JsonRunStore, sha: str) -> None:
    with pytest.raises(StoreError, match="head_sha"):
        store.create_run(replace(make_run(), head_sha=sha))
    with pytest.raises(StoreError, match="override_sha"):
        store.create_run(replace(make_run(), override_sha=sha))
    store.create_run(make_run())
    with pytest.raises(StoreError, match="head_sha"):
        store.update_run(replace(make_run(), head_sha=sha))
    for role in ("builder", "verifier"):
        with pytest.raises(StoreError, match="head_sha"):
            store.record_attempt(replace(make_attempt(role=role), head_sha=sha))
    assert store.get_run("run0001") == make_run()
    assert store.get_attempts("run0001") == ()
    store.record_attempt(make_attempt(role="verifier"))
    _rewrite(store, lambda doc: doc["attempts"][0].update(head_sha=sha))
    with pytest.raises(StoreError, match="head_sha"):
        store.get_attempts("run0001")


def test_a_pr_draft_needs_its_run_to_load(store: JsonRunStore) -> None:
    store.create_run(make_run())
    store.save_pr_draft("run0001", "title", "body")
    _rewrite(store, "{not json")
    with pytest.raises(StoreError, match="corrupt JSON"):
        store.load_pr_draft("run0001")
    status_path(store).unlink()
    with pytest.raises(StoreError, match="no run"):
        store.load_pr_draft("run0001")
