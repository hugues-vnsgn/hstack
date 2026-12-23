import abc
import contextlib
import fcntl
import filecmp
import itertools
import json
import logging
import math
import os
import re
import sqlite3
import stat
import tempfile
import types
import typing
from collections.abc import Callable, Iterable, Iterator, Mapping, Sequence
from dataclasses import asdict, dataclass, fields, replace
from datetime import UTC, datetime
from enum import StrEnum
from functools import cache
from pathlib import Path
from typing import Any, Literal, Protocol, Self, get_args, get_origin, get_type_hints

from factory.config import SLUG
from factory.types import (
    ACTIVITY_LIMIT,
    DRIVER_VENDORS,
    AttemptLiveness,
    AttemptRecord,
    AttemptRole,
    AttemptStatus,
    DriverName,
    EffortLevel,
    EventKind,
    PendingAction,
    RunRecord,
    RunState,
    Vendor,
    VerdictValue,
    WorkerBeat,
    can_transition,
    driver_supports_vendor,
)

RUN_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}")
STATUS_FILE = "status.json"
PR_DRAFT_FILE = "pr-draft.json"
LOCK_FILE = ".lock"
FORMAT_VERSION = 1
LEDGER_FILE = "ledger.db"
LOCKS_DIR = "locks"
SCHEMA_VERSION = 4
BUSY_TIMEOUT_MS = 5000

_LOG = logging.getLogger(__name__)

SafeOutputOutcome = Literal["safe_output_done", "safe_output_failed"]

_DOC_KEYS = frozenset({"format", "run", "attempts", "events"})
_EVENT_KEYS = frozenset(
    {"event_id", "run_id", "kind", "head_sha", "from_state", "to_state", "detail", "created_at"}
)
_EVENT_KINDS: frozenset[str] = frozenset(get_args(EventKind))
_TIMESTAMPS = frozenset({"created_at", "updated_at", "started_at", "finished_at"})
_REQUIRED_TEXT = frozenset(
    {
        "run_id",
        "work_item_id",
        "repo_id",
        "spec_path",
        "spec_sha256",
        "base_branch",
        "base_sha",
        "branch_name",
        "clone_path",
        "model",
        "artifact_dir",
        "started_at",
        "created_at",
        "updated_at",
    }
)
_OPTIONAL_SHAS = frozenset({"head_sha", "override_sha"})
_DRAFT_KEYS = frozenset({"title", "body"})


class StoreError(RuntimeError):
    pass


class TransitionError(StoreError):
    pass


class RepoLockedError(StoreError):
    pass


def utc_now() -> str:
    return datetime.now(UTC).isoformat(timespec="microseconds")


def check_run_id(run_id: str) -> str:
    if not RUN_ID.fullmatch(run_id):
        raise StoreError(
            f"run id {run_id!r} must be 1-64 letters, digits, '-' or '_', "
            "starting with a letter or digit"
        )
    return run_id


def pr_draft_problem(title: str, body: str) -> str | None:
    if not title.strip() or not body.strip():
        return "needs a non-empty title and body"
    if any(ch in title for ch in "\r\n\x00"):
        return "title must be one line with no NUL byte"
    if "\x00" in body:
        return "body must not contain a NUL byte"
    return None


class RunStore(Protocol):
    def create_run(self, run: RunRecord) -> None: ...

    def get_run(self, run_id: str) -> RunRecord: ...

    def list_runs(self) -> tuple[RunRecord, ...]: ...

    def update_run(self, run: RunRecord) -> None: ...

    def transition_run(
        self,
        run_id: str,
        to_state: RunState,
        *,
        expected_state: RunState | None = None,
        head_sha: str | types.EllipsisType | None = ...,
        block_reason: str | None = None,
        pending_action: PendingAction | types.EllipsisType | None = ...,
        fix_rounds_used: int | types.EllipsisType = ...,
        override_sha: str | types.EllipsisType | None = ...,
        pr_number: int | types.EllipsisType | None = ...,
        pr_url: str | types.EllipsisType | None = ...,
        detail: Mapping[str, object] | None = None,
    ) -> RunRecord: ...

    def record_attempt(self, attempt: AttemptRecord) -> AttemptRecord: ...

    def start_attempt(self, attempt: AttemptRecord) -> AttemptRecord: ...

    def finish_attempt(
        self,
        run_id: str,
        attempt_id: int,
        *,
        head_sha: str | None,
        status: AttemptStatus,
        verdict: VerdictValue | None,
        cost_usd: float | None,
        duration_s: float | None,
        finished_at: str,
    ) -> AttemptRecord: ...

    def beat_attempt(self, run_id: str, attempt_id: int, beat: WorkerBeat) -> None: ...

    def get_attempts(self, run_id: str) -> tuple[AttemptRecord, ...]: ...

    def get_liveness(self, run_id: str) -> Mapping[int, AttemptLiveness]: ...

    def has_passing_verdict(self, run_id: str, head_sha: str) -> bool: ...

    def record_event(
        self,
        run_id: str,
        kind: EventKind,
        *,
        head_sha: str | None = None,
        from_state: RunState | None = None,
        to_state: RunState | None = None,
        detail: Mapping[str, object] | None = None,
    ) -> None: ...

    def get_events(self, run_id: str) -> tuple[dict[str, object], ...]: ...

    def set_pending_action(
        self,
        run_id: str,
        action: PendingAction,
        *,
        head_sha: str | None = None,
        detail: Mapping[str, object] | None = None,
    ) -> RunRecord: ...

    def clear_pending_action(
        self,
        run_id: str,
        *,
        event_kind: SafeOutputOutcome,
        head_sha: str | None = None,
        detail: Mapping[str, object] | None = None,
        to_state: RunState | None = None,
        block_reason: str | None = None,
        pr_number: int | None = None,
        pr_url: str | None = None,
    ) -> RunRecord: ...

    def save_pr_draft(self, run_id: str, title: str, body: str) -> Path: ...

    def load_pr_draft(self, run_id: str) -> tuple[str, str]: ...


@dataclass(frozen=True, slots=True)
class _EventDraft:
    kind: EventKind
    head_sha: str | None
    from_state: RunState | None
    to_state: RunState | None
    detail: dict[str, object]

    def record(self, run_id: str, event_id: int, created_at: str) -> dict[str, object]:
        return {
            "event_id": event_id,
            "run_id": run_id,
            "kind": self.kind,
            "head_sha": self.head_sha,
            "from_state": None if self.from_state is None else str(self.from_state),
            "to_state": None if self.to_state is None else str(self.to_state),
            "detail": self.detail,
            "created_at": created_at,
        }


_Change = Callable[[RunRecord, str], tuple[RunRecord, tuple[_EventDraft, ...]]]


@dataclass(frozen=True, slots=True)
class _Doc:
    run: RunRecord
    attempts: tuple[AttemptRecord, ...]
    events: tuple[dict[str, object], ...]


class _StoreBase(abc.ABC):
    runs_dir: Path

    @abc.abstractmethod
    def get_run(self, run_id: str) -> RunRecord: ...

    @abc.abstractmethod
    def record_attempt(self, attempt: AttemptRecord) -> AttemptRecord: ...

    @abc.abstractmethod
    def _mutate(self, run_id: str, change: _Change) -> RunRecord: ...

    @abc.abstractmethod
    def _mutate_attempt(
        self, run_id: str, attempt_id: int, change: Callable[[AttemptRecord], AttemptRecord]
    ) -> AttemptRecord: ...

    def run_dir(self, run_id: str) -> Path:
        directory = self.runs_dir / check_run_id(run_id)
        _refuse_symlink(self.runs_dir)
        _refuse_symlink(directory)
        return directory

    def update_run(self, run: RunRecord) -> None:
        self._mutate(run.run_id, lambda _, __: (run, ()))

    def transition_run(
        self,
        run_id: str,
        to_state: RunState,
        *,
        expected_state: RunState | None = None,
        head_sha: str | types.EllipsisType | None = ...,
        block_reason: str | None = None,
        pending_action: PendingAction | types.EllipsisType | None = ...,
        fix_rounds_used: int | types.EllipsisType = ...,
        override_sha: str | types.EllipsisType | None = ...,
        pr_number: int | types.EllipsisType | None = ...,
        pr_url: str | types.EllipsisType | None = ...,
        detail: Mapping[str, object] | None = None,
    ) -> RunRecord:
        plain = _plain(run_id, detail)

        def change(run: RunRecord, now: str) -> tuple[RunRecord, tuple[_EventDraft, ...]]:
            if expected_state is not None and run.state != expected_state:
                raise TransitionError(f"run {run_id} is {run.state}, not {expected_state}")
            edited = replace(
                run,
                head_sha=_keep(head_sha, run.head_sha),
                pending_action=_keep(pending_action, run.pending_action),
                fix_rounds_used=_keep(fix_rounds_used, run.fix_rounds_used),
                override_sha=_keep(override_sha, run.override_sha),
                pr_number=_keep(pr_number, run.pr_number),
                pr_url=_keep(pr_url, run.pr_url),
            )
            moved, event = _transition(edited, to_state, block_reason, plain, now)
            return moved, (event,)

        return self._mutate(run_id, change)

    def start_attempt(self, attempt: AttemptRecord) -> AttemptRecord:
        outcome = (
            attempt.status,
            attempt.verdict,
            attempt.cost_usd,
            attempt.duration_s,
            attempt.finished_at,
        )
        if outcome != ("running", None, None, None, None):
            raise StoreError(
                f"run {attempt.run_id}: a started attempt must be running with no outcome yet"
            )
        return self.record_attempt(attempt)

    def finish_attempt(
        self,
        run_id: str,
        attempt_id: int,
        *,
        head_sha: str | None,
        status: AttemptStatus,
        verdict: VerdictValue | None,
        cost_usd: float | None,
        duration_s: float | None,
        finished_at: str,
    ) -> AttemptRecord:
        def finish(attempt: AttemptRecord) -> AttemptRecord:
            if attempt.status != "running":
                raise StoreError(
                    f"attempt {attempt_id} of run {run_id} already finished as {attempt.status}"
                )
            return replace(
                attempt,
                head_sha=head_sha,
                status=status,
                verdict=verdict,
                cost_usd=cost_usd,
                duration_s=duration_s,
                finished_at=finished_at,
            )

        return self._mutate_attempt(run_id, attempt_id, finish)

    def beat_attempt(self, run_id: str, attempt_id: int, beat: WorkerBeat) -> None:
        return

    def get_liveness(self, run_id: str) -> Mapping[int, AttemptLiveness]:
        return {}

    def record_event(
        self,
        run_id: str,
        kind: EventKind,
        *,
        head_sha: str | None = None,
        from_state: RunState | None = None,
        to_state: RunState | None = None,
        detail: Mapping[str, object] | None = None,
    ) -> None:
        event = _EventDraft(kind, head_sha, from_state, to_state, _plain(run_id, detail))
        self._mutate(run_id, lambda run, _: (run, (event,)))

    def set_pending_action(
        self,
        run_id: str,
        action: PendingAction,
        *,
        head_sha: str | None = None,
        detail: Mapping[str, object] | None = None,
    ) -> RunRecord:
        plain = _plain(run_id, detail)

        def change(run: RunRecord, now: str) -> tuple[RunRecord, tuple[_EventDraft, ...]]:
            if run.pending_action is not None:
                raise StoreError(f"run {run_id} still has pending action {run.pending_action}")
            intent = _EventDraft(
                "safe_output_intent", head_sha, None, None, {**plain, "action": action}
            )
            return replace(run, pending_action=action, updated_at=now), (intent,)

        return self._mutate(run_id, change)

    def clear_pending_action(
        self,
        run_id: str,
        *,
        event_kind: SafeOutputOutcome,
        head_sha: str | None = None,
        detail: Mapping[str, object] | None = None,
        to_state: RunState | None = None,
        block_reason: str | None = None,
        pr_number: int | None = None,
        pr_url: str | None = None,
    ) -> RunRecord:
        if to_state is None and block_reason is not None:
            raise StoreError(f"run {run_id}: a block_reason needs a to_state")
        plain = _plain(run_id, detail)

        def change(run: RunRecord, now: str) -> tuple[RunRecord, tuple[_EventDraft, ...]]:
            if run.pending_action is None:
                raise StoreError(f"run {run_id} has no pending action to clear")
            cleared = replace(
                run,
                pending_action=None,
                pr_number=run.pr_number if pr_number is None else pr_number,
                pr_url=run.pr_url if pr_url is None else pr_url,
                updated_at=now,
            )
            outcome = _EventDraft(
                event_kind, head_sha, None, None, {**plain, "action": run.pending_action}
            )
            if to_state is None:
                return cleared, (outcome,)
            moved, transition = _transition(cleared, to_state, block_reason, {}, now)
            return moved, (outcome, transition)

        return self._mutate(run_id, change)

    def save_pr_draft(self, run_id: str, title: str, body: str) -> Path:
        self.get_run(run_id)
        _check_draft(title, body, run_id)
        path = self._run_file(run_id, PR_DRAFT_FILE)
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
        except OSError as exc:
            raise StoreError(f"cannot write {path}: {exc}") from exc
        _write_atomic(path, json.dumps({"title": title, "body": body}, indent=2) + "\n")
        return path

    def load_pr_draft(self, run_id: str) -> tuple[str, str]:
        self.get_run(run_id)
        path = self._run_file(run_id, PR_DRAFT_FILE)
        raw = _object(_read_json(path, f"PR draft for run {run_id}"), f"{path}")
        if set(raw) != _DRAFT_KEYS:
            raise StoreError(f"{path}: keys are {sorted(raw)}, expected title and body")
        title, body = raw["title"], raw["body"]
        if not isinstance(title, str) or not isinstance(body, str):
            raise StoreError(f"{path}: title and body must be strings")
        _check_draft(title, body, run_id)
        return title, body

    def _run_file(self, run_id: str, name: str) -> Path:
        path = self.run_dir(run_id) / name
        _refuse_symlink(path)
        return path


class JsonRunStore(_StoreBase):
    def __init__(self, hstack_home: Path) -> None:
        self.runs_dir = hstack_home.expanduser() / "runs"

    def create_run(self, run: RunRecord) -> None:
        directory = self.run_dir(run.run_id)
        text = _encode(_Doc(run, (), ()))
        _decode(json.loads(text), run.run_id, f"new run {run.run_id}")
        try:
            directory.mkdir(parents=True, exist_ok=True)
            _write_atomic(self._run_file(run.run_id, STATUS_FILE), text, exclusive=True)
        except FileExistsError:
            raise StoreError(f"run {run.run_id} already exists") from None
        except OSError as exc:
            raise StoreError(f"cannot create run {run.run_id} in {directory}: {exc}") from exc

    def get_run(self, run_id: str) -> RunRecord:
        return self._load(run_id).run

    def list_runs(self) -> tuple[RunRecord, ...]:
        return _newest_first(doc.run for doc in self._docs())

    def record_attempt(self, attempt: AttemptRecord) -> AttemptRecord:
        with self._locked(attempt.run_id):
            doc = self._load(attempt.run_id)
            numbered = replace(attempt, attempt_id=len(doc.attempts) + 1)
            self._save(replace(doc, attempts=(*doc.attempts, numbered)))
        return numbered

    def get_attempts(self, run_id: str) -> tuple[AttemptRecord, ...]:
        return self._load(run_id).attempts

    def has_passing_verdict(self, run_id: str, head_sha: str) -> bool:
        return any(
            (attempt.role, attempt.status, attempt.verdict, attempt.head_sha)
            == ("verifier", "done", "PASS", head_sha)
            for attempt in self.get_attempts(run_id)
        )

    def get_events(self, run_id: str) -> tuple[dict[str, object], ...]:
        return self._load(run_id).events

    def _mutate(self, run_id: str, change: _Change) -> RunRecord:
        with self._locked(run_id):
            doc = self._load(run_id)
            now = utc_now()
            run, drafts = change(doc.run, now)
            events = tuple(
                draft.record(run_id, len(doc.events) + number, now)
                for number, draft in enumerate(drafts, 1)
            )
            self._save(_Doc(run, doc.attempts, (*doc.events, *events)))
        return run

    def _mutate_attempt(
        self, run_id: str, attempt_id: int, change: Callable[[AttemptRecord], AttemptRecord]
    ) -> AttemptRecord:
        with self._locked(run_id):
            doc = self._load(run_id)
            if not 1 <= attempt_id <= len(doc.attempts):
                raise StoreError(f"run {run_id} has no attempt {attempt_id}")
            index = attempt_id - 1
            attempt = change(doc.attempts[index])
            attempts = (*doc.attempts[:index], attempt, *doc.attempts[index + 1 :])
            self._save(replace(doc, attempts=attempts))
        return attempt

    def _docs(self) -> tuple[_Doc, ...]:
        _refuse_symlink(self.runs_dir)
        try:
            if not self.runs_dir.is_dir():
                return ()
            names = []
            for entry in self.runs_dir.iterdir():
                if RUN_ID.fullmatch(entry.name):
                    _refuse_symlink(entry)
                    _refuse_symlink(entry / STATUS_FILE)
                    if (entry / STATUS_FILE).is_file():
                        names.append(entry.name)
        except OSError as exc:
            raise StoreError(f"cannot list runs in {self.runs_dir}: {exc}") from exc
        return tuple(self._load(name) for name in names)

    @contextlib.contextmanager
    def _locked(self, run_id: str) -> Iterator[None]:
        path = self._run_file(run_id, LOCK_FILE)
        try:
            fd = os.open(path, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600)
        except FileNotFoundError:
            raise StoreError(f"no run {run_id} at {path.parent}") from None
        except OSError as exc:
            raise StoreError(f"cannot lock run {run_id} at {path}: {exc}") from exc
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            yield
        finally:
            os.close(fd)

    def _load(self, run_id: str) -> _Doc:
        path = self._run_file(run_id, STATUS_FILE)
        return _decode(_read_json(path, f"run {run_id}"), run_id, str(path))

    def _save(self, doc: _Doc) -> None:
        text = _encode(doc)
        _decode(json.loads(text), doc.run.run_id, f"new status for run {doc.run.run_id}")
        _write_atomic(self._run_file(doc.run.run_id, STATUS_FILE), text)


def _sql_in(values: Iterable[str]) -> str:
    return ", ".join(f"'{value}'" for value in values)


def _no_nul(column: str) -> str:
    return f"instr({column}, char(0)) = 0"


def _filled(column: str) -> str:
    return f"(trim({column}, char(9, 10, 11, 12, 13, 32)) != '' AND {_no_nul(column)})"


def _vendor_trigger(name: str, event: str) -> str:
    return f"""CREATE TRIGGER {name} BEFORE {event} ON attempts BEGIN
    SELECT RAISE(ABORT, 'attempt vendor must match run role vendor')
    FROM runs WHERE run_id = NEW.run_id
      AND ((NEW.role = 'builder' AND NEW.vendor != builder_vendor)
        OR (NEW.role = 'verifier' AND NEW.vendor != verifier_vendor));
END"""


def _driver_vendor_check() -> str:
    clauses = []
    for driver, vendors in DRIVER_VENDORS.items():
        ordered = sorted(vendors)
        if len(ordered) == 1:
            clauses.append(f"(driver = '{driver}' AND vendor = '{ordered[0]}')")
        else:
            clauses.append(f"(driver = '{driver}' AND vendor IN ({_sql_in(ordered)}))")
    return " OR ".join(clauses)


_STATES = _sql_in(RunState)
_VENDORS = _sql_in(get_args(Vendor))
_V1_DRIVER_PAIRS = (
    "(driver = 'claude' AND vendor = 'anthropic') OR (driver = 'agy' AND vendor = 'google')"
)
_DRIVER_PAIRS = _driver_vendor_check()
_ATTEMPTS_INDEXES_AND_TRIGGERS = (
    "CREATE UNIQUE INDEX idx_attempts_run_id ON attempts (run_id, attempt_id)",
    "CREATE UNIQUE INDEX idx_one_verdict_per_sha ON attempts (run_id, head_sha)"
    " WHERE role = 'verifier' AND verdict IS NOT NULL",
    _vendor_trigger("trg_attempt_vendor", "INSERT"),
    _vendor_trigger("trg_attempt_vendor_update", "UPDATE"),
)


_LIVENESS_COLUMNS = f"""
    pid INTEGER CHECK (pid IS NULL OR pid >= 1),
    heartbeat_at TEXT CHECK (heartbeat_at IS NULL OR {_filled("heartbeat_at")}),
    last_activity TEXT CHECK (
        last_activity IS NULL
        OR (length(last_activity) <= {ACTIVITY_LIMIT} AND {_no_nul("last_activity")})
    ),"""


def _attempts_ddl(driver_check: str, liveness: str = "", *, table: str = "attempts") -> str:
    return f"""CREATE TABLE {table} (
    attempt_id INTEGER NOT NULL CHECK (attempt_id >= 1),
    run_id TEXT NOT NULL REFERENCES runs (run_id) ON DELETE RESTRICT,
    role TEXT NOT NULL CHECK (role IN ({_sql_in(get_args(AttemptRole))})),
    driver TEXT NOT NULL CHECK (driver IN ({_sql_in(get_args(DriverName))})),
    vendor TEXT NOT NULL CHECK (vendor IN ({_VENDORS})),
    model TEXT NOT NULL CHECK ({_filled("model")}),
    effort TEXT NOT NULL CHECK (effort IN ({_sql_in(get_args(EffortLevel))})),
    head_sha TEXT CHECK (head_sha IS NULL OR {_filled("head_sha")}),
    status TEXT NOT NULL CHECK (status IN ({_sql_in(get_args(AttemptStatus))})),
    verdict TEXT CHECK (
        verdict IS NULL
        OR (role = 'verifier' AND status = 'done'
            AND verdict IN ({_sql_in(get_args(VerdictValue))}) AND head_sha IS NOT NULL)
    ),
    cost_usd REAL CHECK (cost_usd IS NULL OR (cost_usd >= 0.0 AND cost_usd < 9e999)),
    duration_s REAL CHECK (duration_s IS NULL OR (duration_s >= 0.0 AND duration_s < 9e999)),
    artifact_dir TEXT NOT NULL CHECK ({_filled("artifact_dir")}),
    started_at TEXT NOT NULL CHECK ({_filled("started_at")}),
    finished_at TEXT CHECK (finished_at IS NULL OR {_filled("finished_at")}),{liveness}
    CHECK ({driver_check}),
    CHECK ((status = 'running') = (finished_at IS NULL))
) STRICT"""


_RUN_VENDOR_TRIGGER = """\
CREATE TRIGGER trg_run_vendor BEFORE UPDATE OF builder_vendor, verifier_vendor ON runs BEGIN
    SELECT RAISE(ABORT, 'run vendor must match its attempts')
    WHERE EXISTS (
        SELECT 1 FROM attempts WHERE run_id = NEW.run_id AND vendor != CASE role
            WHEN 'builder' THEN NEW.builder_vendor ELSE NEW.verifier_vendor END
    );
END"""


_RUNS_INDEX = "CREATE INDEX idx_runs_created_at ON runs (created_at DESC, run_id DESC)"
_CROSS_VENDOR_CHECK = "verifier_vendor != builder_vendor"
_VENDOR_OPT_IN_CHECK = """(
            verifier_vendor != builder_vendor OR allow_same_vendor_verifier = 1
        )"""
_VENDOR_OPT_IN_COLUMN = """,
    allow_same_vendor_verifier INTEGER NOT NULL DEFAULT 0
        CHECK (allow_same_vendor_verifier IN (0, 1))"""


def _runs_ddl(vendor_check: str, opt_in: str = "", *, table: str = "runs") -> str:
    return f"""CREATE TABLE {table} (
    run_id TEXT NOT NULL PRIMARY KEY CHECK (
        length(run_id) <= 64
        AND run_id GLOB '[A-Za-z0-9]*'
        AND run_id NOT GLOB '*[^A-Za-z0-9_-]*'
        AND {_no_nul("run_id")}
    ),
    work_item_id TEXT NOT NULL CHECK ({_filled("work_item_id")}),
    repo_id TEXT NOT NULL CHECK ({_filled("repo_id")}),
    spec_path TEXT NOT NULL CHECK ({_filled("spec_path")}),
    spec_sha256 TEXT NOT NULL CHECK ({_filled("spec_sha256")}),
    base_branch TEXT NOT NULL CHECK ({_filled("base_branch")}),
    base_sha TEXT NOT NULL CHECK ({_filled("base_sha")}),
    branch_name TEXT NOT NULL CHECK ({_filled("branch_name")}),
    clone_path TEXT NOT NULL CHECK ({_filled("clone_path")}),
    head_sha TEXT CHECK (head_sha IS NULL OR {_filled("head_sha")}),
    builder_vendor TEXT NOT NULL CHECK (builder_vendor IN ({_VENDORS})),
    verifier_vendor TEXT NOT NULL CHECK (
        verifier_vendor IN ({_VENDORS}) AND {vendor_check}
    ),
    state TEXT NOT NULL CHECK (state IN ({_STATES})),
    block_reason TEXT CHECK (block_reason IS NULL OR {_no_nul("block_reason")}),
    pending_action TEXT CHECK (pending_action IN ({_sql_in(get_args(PendingAction))})),
    fix_rounds_used INTEGER NOT NULL DEFAULT 0 CHECK (fix_rounds_used >= 0),
    override_sha TEXT CHECK (override_sha IS NULL OR {_filled("override_sha")}),
    pr_number INTEGER CHECK (pr_number IS NULL OR pr_number >= 1),
    pr_url TEXT CHECK (pr_url IS NULL OR {_no_nul("pr_url")}),
    created_at TEXT NOT NULL CHECK ({_filled("created_at")}),
    updated_at TEXT NOT NULL CHECK ({_filled("updated_at")}){opt_in}
) STRICT"""


def _build_schema(runs_ddl: str, attempts_ddl: str) -> tuple[str, ...]:
    return (
        runs_ddl,
        attempts_ddl,
        f"""CREATE TABLE events (
    event_id INTEGER NOT NULL CHECK (event_id >= 1),
    run_id TEXT NOT NULL REFERENCES runs (run_id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ({_sql_in(sorted(_EVENT_KINDS))})),
    head_sha TEXT CHECK (head_sha IS NULL OR {_filled("head_sha")}),
    from_state TEXT CHECK (from_state IN ({_STATES})),
    to_state TEXT CHECK (to_state IN ({_STATES})),
    detail_json TEXT NOT NULL CHECK (
        json_valid(detail_json) AND json_type(detail_json) = 'object' AND {_no_nul("detail_json")}
    ),
    created_at TEXT NOT NULL CHECK ({_filled("created_at")})
) STRICT""",
        _RUNS_INDEX,
        _ATTEMPTS_INDEXES_AND_TRIGGERS[0],
        _ATTEMPTS_INDEXES_AND_TRIGGERS[1],
        "CREATE UNIQUE INDEX idx_events_run_id ON events (run_id, event_id)",
        _ATTEMPTS_INDEXES_AND_TRIGGERS[2],
        _ATTEMPTS_INDEXES_AND_TRIGGERS[3],
        _RUN_VENDOR_TRIGGER,
    )


_SCHEMAS: Mapping[int, tuple[str, ...]] = {
    1: _build_schema(_runs_ddl(_CROSS_VENDOR_CHECK), _attempts_ddl(_V1_DRIVER_PAIRS)),
    2: _build_schema(_runs_ddl(_CROSS_VENDOR_CHECK), _attempts_ddl(_DRIVER_PAIRS)),
    3: _build_schema(
        _runs_ddl(_CROSS_VENDOR_CHECK), _attempts_ddl(_DRIVER_PAIRS, _LIVENESS_COLUMNS)
    ),
    SCHEMA_VERSION: _build_schema(
        _runs_ddl(_VENDOR_OPT_IN_CHECK, _VENDOR_OPT_IN_COLUMN),
        _attempts_ddl(_DRIVER_PAIRS, _LIVENESS_COLUMNS),
    ),
}
_RUN_FIELDS = tuple(field.name for field in fields(RunRecord))
_ATTEMPT_FIELDS = tuple(field.name for field in fields(AttemptRecord))
_EVENT_COLUMNS = (
    "event_id",
    "run_id",
    "kind",
    "head_sha",
    "from_state",
    "to_state",
    "detail_json",
    "created_at",
)
_SELECT_RUNS = f"SELECT {', '.join(_RUN_FIELDS)} FROM runs"
_SELECT_ATTEMPTS = f"SELECT {', '.join(_ATTEMPT_FIELDS)} FROM attempts"
_SELECT_EVENTS = f"SELECT {', '.join(_EVENT_COLUMNS)} FROM events"
_INSERT_RUN = (
    f"INSERT INTO runs ({', '.join(_RUN_FIELDS)}) VALUES ({', '.join('?' * len(_RUN_FIELDS))})"
    " ON CONFLICT (run_id) DO NOTHING"
)
_INSERT_ATTEMPT = (
    f"INSERT INTO attempts ({', '.join(_ATTEMPT_FIELDS)})"
    f" VALUES ({', '.join('?' * len(_ATTEMPT_FIELDS))})"
)
_INSERT_EVENT = (
    f"INSERT INTO events ({', '.join(_EVENT_COLUMNS)})"
    f" VALUES ({', '.join('?' * len(_EVENT_COLUMNS))})"
)
_UPDATE_RUN = (
    f"UPDATE runs SET {', '.join(f'{name} = ?' for name in _RUN_FIELDS[1:])} WHERE run_id = ?"
)
_UPDATE_ATTEMPT = (
    f"UPDATE attempts SET {', '.join(f'{name} = ?' for name in _ATTEMPT_FIELDS[2:])}"
    " WHERE run_id = ? AND attempt_id = ?"
)
_BEAT_ATTEMPT = (
    "UPDATE attempts SET pid = ?, heartbeat_at = ?, last_activity = ?"
    " WHERE run_id = ? AND attempt_id = ? AND status = 'running'"
)
_SELECT_LIVENESS = (
    "SELECT attempt_id, pid, heartbeat_at, last_activity FROM attempts"
    " WHERE run_id = ? ORDER BY attempt_id"
)
_LAST_ATTEMPT = "SELECT COALESCE(MAX(attempt_id), 0) FROM attempts WHERE run_id = ?"
_LAST_EVENT = "SELECT COALESCE(MAX(event_id), 0) FROM events WHERE run_id = ?"
_LAST_CURSOR = "SELECT COALESCE(MAX(rowid), 0) FROM events"
_EVENTS_SINCE = (
    f"SELECT rowid, {', '.join(_EVENT_COLUMNS)} FROM events"
    " WHERE rowid > ? ORDER BY rowid LIMIT ?"
)
_PASSING_VERDICT = (
    "SELECT EXISTS (SELECT 1 FROM attempts WHERE run_id = ? AND head_sha = ?"
    " AND role = 'verifier' AND status = 'done' AND verdict = 'PASS')"
)


class SqliteRunStore(_StoreBase):
    def __init__(self, hstack_home: Path, *, read_only: bool = False) -> None:
        self.read_only = read_only
        self.home = hstack_home.expanduser()
        self.path = self.home / LEDGER_FILE
        self.runs_dir = self.home / "runs"

    def create_run(self, run: RunRecord) -> None:
        check_run_id(run.run_id)
        checked = _checked_run(run)
        self._ensure_ledger()
        with self._write() as db:
            if db.execute(_INSERT_RUN, _row(checked)).rowcount == 0:
                raise StoreError(f"run {run.run_id} already exists")

    def get_run(self, run_id: str) -> RunRecord:
        with self._open_run(run_id) as (_, run):
            return run

    def list_runs(self) -> tuple[RunRecord, ...]:
        if not self._ledger_exists():
            return ()
        with self._connect() as db:
            rows = db.execute(f"{_SELECT_RUNS} ORDER BY created_at DESC, run_id DESC").fetchall()
        return _newest_first(
            _run(dict(zip(_RUN_FIELDS, row, strict=True)), f"{self.path}: run {row[0]}")
            for row in rows
        )

    def record_attempt(self, attempt: AttemptRecord) -> AttemptRecord:
        with self._open_run(attempt.run_id, write=True) as (db, run):
            (last,) = db.execute(_LAST_ATTEMPT, (attempt.run_id,)).fetchone()
            numbered = _checked_attempt(replace(attempt, attempt_id=last + 1), run)
            db.execute(_INSERT_ATTEMPT, _row(numbered))
        return numbered

    def get_attempts(self, run_id: str) -> tuple[AttemptRecord, ...]:
        with self._open_run(run_id) as (db, run):
            rows = db.execute(
                f"{_SELECT_ATTEMPTS} WHERE run_id = ? ORDER BY attempt_id", (run_id,)
            ).fetchall()
        return tuple(self._attempt_row(row, run) for row in rows)

    def beat_attempt(self, run_id: str, attempt_id: int, beat: WorkerBeat) -> None:
        with self._open_run(run_id, write=True) as (db, _):
            db.execute(
                _BEAT_ATTEMPT, (beat.pid, utc_now(), beat.last_activity, run_id, attempt_id)
            )

    def get_liveness(self, run_id: str) -> Mapping[int, AttemptLiveness]:
        with self._open_run(run_id) as (db, _):
            rows = db.execute(_SELECT_LIVENESS, (run_id,)).fetchall()
        return {attempt_id: AttemptLiveness(*seen) for attempt_id, *seen in rows}

    def has_passing_verdict(self, run_id: str, head_sha: str) -> bool:
        with self._open_run(run_id) as (db, _):
            (found,) = db.execute(_PASSING_VERDICT, (run_id, head_sha)).fetchone()
        return bool(found)

    def get_events(self, run_id: str) -> tuple[dict[str, object], ...]:
        with self._open_run(run_id) as (db, _):
            rows = db.execute(
                f"{_SELECT_EVENTS} WHERE run_id = ? ORDER BY event_id", (run_id,)
            ).fetchall()
        return tuple(self._read_event(row, number, run_id) for number, row in enumerate(rows, 1))

    def last_event_cursor(self) -> int:
        if not self._ledger_exists():
            return 0
        with self._connect() as db:
            (cursor,) = db.execute(_LAST_CURSOR).fetchone()
        return int(cursor)

    def events_since(self, cursor: int, limit: int) -> tuple[tuple[int, dict[str, object]], ...]:
        if not self._ledger_exists():
            return ()
        with self._connect() as db:
            rows = db.execute(_EVENTS_SINCE, (cursor, limit)).fetchall()
        return tuple((rowid, self._read_event(row, row[0], row[1])) for rowid, *row in rows)

    def save_pr_draft(self, run_id: str, title: str, body: str) -> Path:
        self._refuse_read_only()
        return super().save_pr_draft(run_id, title, body)

    def _mutate(self, run_id: str, change: _Change) -> RunRecord:
        with self._open_run(run_id, write=True) as (db, before):
            now = utc_now()
            after, drafts = change(before, now)
            if after != before:
                db.execute(_UPDATE_RUN, (*_row(_checked_run(after))[1:], run_id))
            (last,) = db.execute(_LAST_EVENT, (run_id,)).fetchone()
            for number, draft in enumerate(drafts, last + 1):
                event = draft.record(run_id, number, now)
                where = f"new event {number} of run {run_id}"
                db.execute(_INSERT_EVENT, _event_row(_event(event, number, run_id, where)))
        return after

    def _mutate_attempt(
        self, run_id: str, attempt_id: int, change: Callable[[AttemptRecord], AttemptRecord]
    ) -> AttemptRecord:
        with self._open_run(run_id, write=True) as (db, run):
            row = db.execute(
                f"{_SELECT_ATTEMPTS} WHERE run_id = ? AND attempt_id = ?", (run_id, attempt_id)
            ).fetchone()
            if row is None:
                raise StoreError(f"run {run_id} has no attempt {attempt_id}")
            attempt = _checked_attempt(change(self._attempt_row(row, run)), run)
            db.execute(_UPDATE_ATTEMPT, (*_row(attempt)[2:], run_id, attempt_id))
        return attempt

    def check_health(self) -> tuple[str, int]:
        if self._ledger_exists():
            with self._connect() as db:
                (mode,) = db.execute("PRAGMA journal_mode").fetchone()
                (fk,) = db.execute("PRAGMA foreign_keys").fetchone()
            return str(mode), int(fk)
        probe_parent = self.home if self.home.is_dir() else None
        try:
            with tempfile.TemporaryDirectory(prefix=".ledger-check-", dir=probe_parent) as scratch:
                probe = SqliteRunStore(Path(scratch))
                probe._ensure_ledger()
                with probe._connect() as db:
                    (mode,) = db.execute("PRAGMA journal_mode").fetchone()
                    (fk,) = db.execute("PRAGMA foreign_keys").fetchone()
                return str(mode), int(fk)
        except OSError as exc:
            raise StoreError(f"cannot verify ledger under {self.home}: {exc}") from exc

    def _import(self, docs: Iterable[_Doc]) -> int:
        batch = tuple(docs)
        if not batch:
            return 0
        imported = 0
        self._ensure_ledger()
        with self._write() as db:
            for doc in batch:
                if db.execute(_INSERT_RUN, _row(doc.run)).rowcount == 0:
                    continue
                db.executemany(_INSERT_ATTEMPT, [_row(attempt) for attempt in doc.attempts])
                db.executemany(_INSERT_EVENT, [_event_row(event) for event in doc.events])
                imported += 1
        return imported

    @contextlib.contextmanager
    def _open_run(
        self, run_id: str, *, write: bool = False
    ) -> Iterator[tuple[sqlite3.Connection, RunRecord]]:
        check_run_id(run_id)
        if not self._ledger_exists():
            raise StoreError(f"no run {run_id} in {self.path}")
        with self._write() if write else self._connect() as db:
            row = db.execute(f"{_SELECT_RUNS} WHERE run_id = ?", (run_id,)).fetchone()
            if row is None:
                raise StoreError(f"no run {run_id} in {self.path}")
            yield db, _run(dict(zip(_RUN_FIELDS, row, strict=True)), f"{self.path}: run {run_id}")

    def _attempt_row(self, row: tuple[object, ...], run: RunRecord) -> AttemptRecord:
        where = f"{self.path}: attempt {row[0]} of run {run.run_id}"
        return _attempt(dict(zip(_ATTEMPT_FIELDS, row, strict=True)), run, where)

    def _read_event(self, row: Sequence[object], number: int, run_id: str) -> dict[str, object]:
        where = f"{self.path}: event {number} of run {run_id}"
        raw = dict(zip(_EVENT_COLUMNS, row, strict=True))
        raw["detail"] = _parse_json(str(raw.pop("detail_json")), where)
        return _event(raw, number, run_id, where)

    def _refuse_read_only(self) -> None:
        if self.read_only:
            raise StoreError(f"ledger {self.path} is open read-only")

    def _ledger_exists(self) -> bool:
        exists = _present(self.path)
        for sidecar in _sidecars(self.path):
            _present(sidecar)
        return exists

    def _ensure_ledger(self) -> None:
        self._refuse_read_only()
        if self._ledger_exists():
            return
        try:
            self.home.mkdir(parents=True, exist_ok=True)
            fd, name = tempfile.mkstemp(dir=self.home, prefix=f".{LEDGER_FILE}.", suffix=".tmp")
            os.close(fd)
        except OSError as exc:
            raise StoreError(f"cannot create ledger {self.path}: {exc}") from exc
        temporary = Path(name)
        try:
            with contextlib.closing(sqlite3.connect(temporary, isolation_level=None)) as db:
                db.execute("PRAGMA journal_mode = DELETE")
                with _immediate(db):
                    for statement in _SCHEMAS[SCHEMA_VERSION]:
                        db.execute(statement)
                    db.execute(f"PRAGMA user_version = {SCHEMA_VERSION}")
                db.execute("PRAGMA journal_mode = WAL")
            with contextlib.suppress(FileExistsError):
                os.link(temporary, self.path)
        except (OSError, sqlite3.Error) as exc:
            raise StoreError(f"cannot create ledger {self.path}: {exc}") from exc
        finally:
            _discard(temporary)

    @contextlib.contextmanager
    def _connect(self) -> Iterator[sqlite3.Connection]:
        try:
            db = sqlite3.connect(
                f"{self.path.absolute().as_uri()}?mode={'ro' if self.read_only else 'rw'}",
                timeout=BUSY_TIMEOUT_MS / 1000,
                isolation_level=None,
                uri=True,
            )
        except sqlite3.Error as exc:
            raise StoreError(f"cannot open ledger {self.path}: {exc}") from exc
        try:
            _prepare(db, self.path, read_only=self.read_only)
            yield db
        except (OSError, sqlite3.Error) as exc:
            raise StoreError(f"ledger {self.path}: {exc}") from exc
        finally:
            db.close()

    @contextlib.contextmanager
    def _write(self) -> Iterator[sqlite3.Connection]:
        self._refuse_read_only()
        with self._connect() as db, _immediate(db):
            yield db


def import_json_runs(hstack_home: Path, store: SqliteRunStore) -> int:
    return store._import(JsonRunStore(hstack_home)._docs())


class RepoLock:
    def __init__(self, hstack_home: Path, repo_id: str) -> None:
        if not SLUG.fullmatch(repo_id):
            raise StoreError(f"repo id {repo_id!r} must be a lowercase slug")
        self.repo_id = repo_id
        self.path = hstack_home.expanduser() / LOCKS_DIR / f"{repo_id}.lock"
        self._fd: int | None = None

    @property
    def is_held(self) -> bool:
        return self._fd is not None

    def is_busy(self) -> bool:
        _refuse_symlink(self.path.parent)
        try:
            fd = os.open(self.path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
        except FileNotFoundError:
            return False
        except OSError as exc:
            raise StoreError(f"cannot open repo lock {self.path}: {exc}") from exc
        try:
            fcntl.flock(fd, fcntl.LOCK_SH | fcntl.LOCK_NB)
        except BlockingIOError:
            return True
        except OSError as exc:
            raise StoreError(f"cannot query repo lock {self.path}: {exc}") from exc
        finally:
            os.close(fd)
        return False

    def acquire(self) -> Self:
        if self._fd is not None:
            raise StoreError(f"repo lock {self.path} is already held")
        locks = self.path.parent
        _refuse_symlink(locks)
        try:
            locks.mkdir(mode=0o700, parents=True, exist_ok=True)
            _refuse_symlink(self.path)
            fd = os.open(self.path, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600)
        except OSError as exc:
            raise StoreError(f"cannot open repo lock {self.path}: {exc}") from exc
        try:
            os.fchmod(fd, 0o600)
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as exc:
            os.close(fd)
            if isinstance(exc, BlockingIOError):
                raise RepoLockedError(
                    f"repo {self.repo_id} is locked by another run: {self.path}"
                ) from None
            raise StoreError(f"cannot lock {self.path}: {exc}") from exc
        self._fd = fd
        return self

    def release(self) -> None:
        fd, self._fd = self._fd, None
        if fd is not None:
            try:
                fcntl.flock(fd, fcntl.LOCK_UN)
            finally:
                os.close(fd)

    def __enter__(self) -> Self:
        return self.acquire()

    def __exit__(self, *exc: object) -> None:
        self.release()


@contextlib.contextmanager
def acquire_repo_lock(hstack_home: Path, repo_id: str) -> Iterator[RepoLock]:
    with RepoLock(hstack_home, repo_id) as lock:
        yield lock


def _sidecars(path: Path) -> tuple[Path, ...]:
    return tuple(path.with_name(path.name + suffix) for suffix in ("-wal", "-shm", "-journal"))


def _discard(path: Path) -> None:
    for leftover in (path, *_sidecars(path)):
        leftover.unlink(missing_ok=True)


def _present(path: Path) -> bool:
    try:
        mode = path.lstat().st_mode
    except FileNotFoundError:
        return False
    except OSError as exc:
        raise StoreError(f"cannot open ledger {path}: {exc}") from exc
    if stat.S_ISLNK(mode):
        raise StoreError(f"{path} is a symlink; refusing to follow it")
    if not stat.S_ISREG(mode):
        raise StoreError(f"{path} is not a regular file")
    return True


def _rebuild(
    db: sqlite3.Connection, table: str, ddl: Callable[[str], str], columns: Sequence[str]
) -> None:
    kept = ", ".join(columns)
    copy = f"{table}_copy"
    for source, target in ((table, copy), (copy, table)):
        db.execute(ddl(target))
        db.execute(
            f"INSERT INTO {target} (rowid, {kept})"
            f" SELECT rowid, {kept} FROM {source} ORDER BY rowid"
        )
        db.execute(f"DROP TABLE {source}")


def _keep_copy(ledger: Path, version: int) -> Path:
    """Copy a ledger whose write lock the caller holds, and return the copy's path."""
    name = f"{ledger.name}.v{version}-backup"
    temporary = ledger.with_name(f".{name}.tmp")
    try:
        _discard(temporary)
        os.close(os.open(temporary, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600))
        with (
            contextlib.closing(
                sqlite3.connect(f"{ledger.absolute().as_uri()}?mode=ro", uri=True)
            ) as source,
            contextlib.closing(sqlite3.connect(temporary)) as target,
        ):
            source.backup(target)
        for number in itertools.count(1):
            copy = ledger.with_name(name if number == 1 else f"{name}-{number}")
            with contextlib.suppress(FileExistsError):
                os.link(temporary, copy)
                break
            if _present(copy) and filecmp.cmp(temporary, copy, shallow=False):
                break
        folder = os.open(ledger.parent, os.O_RDONLY)
        try:
            os.fsync(folder)
        finally:
            os.close(folder)
    except (OSError, sqlite3.Error) as exc:
        raise StoreError(f"cannot copy ledger {ledger}, so it was not upgraded: {exc}") from exc
    finally:
        _discard(temporary)
    return copy


def _migrate(db: sqlite3.Connection, path: Path) -> None:
    db.execute("PRAGMA foreign_keys = OFF")
    try:
        db.execute("PRAGMA legacy_alter_table = OFF")
        with _immediate(db):
            (version,) = db.execute("PRAGMA user_version").fetchone()
            if version == SCHEMA_VERSION:
                return
            if version not in _SCHEMAS:
                raise StoreError(
                    f"ledger {path} has schema version {version}; this hStack reads version "
                    f"{SCHEMA_VERSION} only"
                )
            if _schema(db) != _expected_schema(version):
                raise StoreError(f"ledger {path} does not hold the version {version} schema")
            copy = _keep_copy(path, version)
            _rebuild(
                db,
                "runs",
                lambda table: _runs_ddl(_VENDOR_OPT_IN_CHECK, _VENDOR_OPT_IN_COLUMN, table=table),
                [name for name in _RUN_FIELDS if name != "allow_same_vendor_verifier"],
            )
            db.execute(_RUNS_INDEX)
            db.execute(_RUN_VENDOR_TRIGGER)
            if version < 3:
                _rebuild(
                    db,
                    "attempts",
                    lambda table: _attempts_ddl(_DRIVER_PAIRS, _LIVENESS_COLUMNS, table=table),
                    _ATTEMPT_FIELDS,
                )
                for statement in _ATTEMPTS_INDEXES_AND_TRIGGERS:
                    db.execute(statement)
            if db.execute("PRAGMA foreign_key_check").fetchall():
                raise StoreError(f"ledger {path} failed foreign key check after migration")
            db.execute(f"PRAGMA user_version = {SCHEMA_VERSION}")
    finally:
        db.execute("PRAGMA foreign_keys = ON")
    _LOG.warning(
        "upgraded ledger %s from schema version %s to %s; the old ledger is kept at %s",
        path,
        version,
        SCHEMA_VERSION,
        copy,
    )


def _prepare(db: sqlite3.Connection, path: Path, *, read_only: bool) -> None:
    db.execute("PRAGMA foreign_keys = ON")
    db.execute(f"PRAGMA busy_timeout = {BUSY_TIMEOUT_MS}")
    (version,) = db.execute("PRAGMA user_version").fetchone()
    if version in _SCHEMAS and version != SCHEMA_VERSION:
        if read_only:
            raise StoreError(
                f"ledger {path} has schema version {version}, and a read-only view needs "
                f"version {SCHEMA_VERSION}; run hstack status once to upgrade it"
            )
        _migrate(db, path)
        (version,) = db.execute("PRAGMA user_version").fetchone()
    if version != SCHEMA_VERSION:
        raise StoreError(
            f"ledger {path} has schema version {version}; this hStack reads version "
            f"{SCHEMA_VERSION} only"
        )
    if _schema(db) != _expected_schema():
        raise StoreError(f"ledger {path} does not hold the version {SCHEMA_VERSION} schema")
    if read_only:
        return
    (mode,) = db.execute("PRAGMA journal_mode = WAL").fetchone()
    if mode != "wal":
        raise StoreError(f"ledger {path} cannot use WAL journaling, got {mode!r}")
    db.execute("PRAGMA synchronous = FULL")


@contextlib.contextmanager
def _immediate(db: sqlite3.Connection) -> Iterator[None]:
    db.execute("BEGIN IMMEDIATE")
    try:
        yield
    except BaseException:
        if db.in_transaction:
            db.execute("ROLLBACK")
        raise
    db.execute("COMMIT")


def _schema(db: sqlite3.Connection) -> frozenset[tuple[object, ...]]:
    return frozenset(
        db.execute(
            "SELECT type, name, tbl_name, sql FROM sqlite_schema "
            "WHERE name NOT LIKE 'sqlite_stat%'"
        ).fetchall()
    )


@cache
def _expected_schema(version: int = SCHEMA_VERSION) -> frozenset[tuple[object, ...]]:
    db = sqlite3.connect(":memory:")
    try:
        for statement in _SCHEMAS[version]:
            db.execute(statement)
        return _schema(db)
    finally:
        db.close()


def _row(record: RunRecord | AttemptRecord) -> tuple[object, ...]:
    values = asdict(record).values()
    return tuple(str(value) if isinstance(value, StrEnum) else value for value in values)


def _event_row(event: Mapping[str, object]) -> tuple[object, ...]:
    detail = json.dumps(event["detail"], allow_nan=False)
    return tuple(detail if name == "detail_json" else event[name] for name in _EVENT_COLUMNS)


def _checked_run(run: RunRecord) -> RunRecord:
    return _run(asdict(run), f"run {run.run_id}")


def _checked_attempt(attempt: AttemptRecord, run: RunRecord) -> AttemptRecord:
    return _attempt(asdict(attempt), run, f"attempt {attempt.attempt_id} of run {run.run_id}")


def _newest_first(runs: Iterable[RunRecord]) -> tuple[RunRecord, ...]:
    return tuple(
        sorted(
            runs,
            key=lambda run: (datetime.fromisoformat(run.created_at), run.run_id),
            reverse=True,
        )
    )


def _keep[T](value: T | types.EllipsisType, current: T) -> T:
    return current if isinstance(value, types.EllipsisType) else value


def _transition(
    run: RunRecord,
    to_state: RunState,
    block_reason: str | None,
    detail: dict[str, object],
    now: str,
) -> tuple[RunRecord, _EventDraft]:
    if not can_transition(run.state, to_state):
        raise TransitionError(f"run {run.run_id}: illegal transition {run.state} -> {to_state}")
    moved = replace(run, state=to_state, block_reason=block_reason, updated_at=now)
    event_detail = {**detail, "reason": block_reason} if block_reason else detail
    return moved, _EventDraft("transition", moved.head_sha, run.state, to_state, event_detail)


def _plain(run_id: str, detail: Mapping[str, object] | None) -> dict[str, object]:
    try:
        plain: dict[str, object] = json.loads(json.dumps(dict(detail or {}), allow_nan=False))
    except (TypeError, ValueError) as exc:
        raise StoreError(f"event detail for run {run_id} is not JSON: {exc}") from exc
    return plain


def _refuse_symlink(path: Path) -> None:
    if path.is_symlink():
        raise StoreError(f"{path} is a symlink; refusing to follow it")


def _decode(raw_doc: object, run_id: str, where: str) -> _Doc:
    raw = _object(raw_doc, where)
    if (
        set(raw) != _DOC_KEYS
        or type(raw["format"]) is not int
        or raw["format"] != FORMAT_VERSION
    ):
        raise StoreError(f"{where}: not a format {FORMAT_VERSION} hStack status file")
    before_opt_in = {"allow_same_vendor_verifier": False}
    run = _run(before_opt_in | _object(raw["run"], f"{where}: run"), f"{where}: run")
    if run.run_id != run_id:
        raise StoreError(f"{where}: holds run {run.run_id!r}, not {run_id!r}")
    attempts = tuple(
        _attempt(item, run, f"{where}: attempts[{index}]")
        for index, item in enumerate(_array(raw["attempts"], f"{where}: attempts"))
    )
    judged: set[str | None] = set()
    for number, attempt in enumerate(attempts, 1):
        if attempt.attempt_id != number or attempt.run_id != run_id:
            raise StoreError(f"{where}: attempt {number} is not attempt {number} of run {run_id}")
        if attempt.verdict is not None:
            if attempt.head_sha in judged:
                raise StoreError(
                    f"{where}: attempt {number} is a second verdict on {attempt.head_sha}"
                )
            judged.add(attempt.head_sha)
    events = tuple(
        _event(item, index + 1, run_id, f"{where}: events[{index}]")
        for index, item in enumerate(_array(raw["events"], f"{where}: events"))
    )
    return _Doc(run, attempts, events)


def _encode(doc: _Doc) -> str:
    payload = {
        "format": FORMAT_VERSION,
        "run": asdict(doc.run),
        "attempts": [asdict(attempt) for attempt in doc.attempts],
        "events": list(doc.events),
    }
    try:
        return json.dumps(payload, indent=2, allow_nan=False) + "\n"
    except ValueError as exc:
        raise StoreError(f"run {doc.run.run_id} does not encode as JSON: {exc}") from exc


def _write_atomic(path: Path, text: str, *, exclusive: bool = False) -> None:
    try:
        fd, temporary = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}.", suffix=".tmp")
    except OSError as exc:
        raise StoreError(f"cannot write {path}: {exc}") from exc
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            stream.write(text)
            stream.flush()
            os.fsync(stream.fileno())
        if exclusive:
            os.link(temporary, path)
        else:
            os.replace(temporary, path)
    except FileExistsError:
        raise
    except OSError as exc:
        raise StoreError(f"cannot write {path}: {exc}") from exc
    finally:
        with contextlib.suppress(FileNotFoundError):
            os.unlink(temporary)


def _reject_constant(name: str) -> object:
    raise ValueError(f"{name} is not valid JSON")


def _unique_keys(pairs: list[tuple[str, object]]) -> dict[str, object]:
    out: dict[str, object] = {}
    for key, value in pairs:
        if key in out:
            raise ValueError(f"duplicate key {key!r}")
        out[key] = value
    return out


def _read_json(path: Path, what: str) -> object:
    try:
        text = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        raise StoreError(f"no {what} at {path}") from None
    except (OSError, UnicodeDecodeError) as exc:
        raise StoreError(f"cannot read {what} at {path}: {exc}") from exc
    return _parse_json(text, str(path))


def _parse_json(text: str, where: str) -> object:
    try:
        return json.loads(text, object_pairs_hook=_unique_keys, parse_constant=_reject_constant)
    except ValueError as exc:
        raise StoreError(f"{where}: corrupt JSON: {exc}") from exc


def _object(value: object, where: str) -> dict[str, object]:
    if not isinstance(value, dict):
        raise StoreError(f"{where} must be a JSON object")
    return value


def _array(value: object, where: str) -> list[object]:
    if not isinstance(value, list):
        raise StoreError(f"{where} must be a JSON array")
    return value


def _value(hint: object, value: object, where: str) -> object:
    origin = get_origin(hint)
    if origin in (typing.Union, types.UnionType):
        if value is None and types.NoneType in get_args(hint):
            return None
        (inner,) = (arg for arg in get_args(hint) if arg is not types.NoneType)
        return _value(inner, value, where)
    if origin is Literal:
        if not isinstance(value, str) or value not in get_args(hint):
            raise StoreError(f"{where} must be one of {list(get_args(hint))}, got {value!r}")
        return value
    if isinstance(hint, type) and issubclass(hint, StrEnum) and isinstance(value, str):
        try:
            return hint(value)
        except ValueError:
            raise StoreError(f"{where} must be a {hint.__name__}, got {value!r}") from None
    if hint is str and isinstance(value, str):
        if "\x00" in value:
            raise StoreError(f"{where} must not contain a NUL byte")
        return value
    if hint is bool and isinstance(value, int) and value in (0, 1):
        return bool(value)
    if hint is int and isinstance(value, int) and not isinstance(value, bool):
        return value
    if hint is float and isinstance(value, int | float) and not isinstance(value, bool):
        return float(value)
    raise StoreError(f"{where} must be {getattr(hint, '__name__', hint)}, got {value!r}")


def _fields(cls: type[RunRecord] | type[AttemptRecord], raw: object, where: str) -> dict[str, Any]:
    data = _object(raw, where)
    names = [field.name for field in fields(cls)]
    if set(data) != set(names):
        missing = sorted(set(names) - set(data))
        unknown = sorted(set(data) - set(names))
        raise StoreError(f"{where}: missing keys {missing}, unknown keys {unknown}")
    hints = get_type_hints(cls)
    values: dict[str, Any] = {
        name: _value(hints[name], data[name], f"{where}.{name}") for name in names
    }
    for name in (_REQUIRED_TEXT | _OPTIONAL_SHAS) & values.keys():
        if values[name] is not None and not values[name].strip():
            raise StoreError(f"{where}.{name} must not be empty")
    for name in _TIMESTAMPS & values.keys():
        if values[name] is not None:
            _timestamp(values[name], f"{where}.{name}")
    return values


def _timestamp(value: object, where: str) -> None:
    try:
        parsed = datetime.fromisoformat(value) if isinstance(value, str) else None
    except ValueError:
        parsed = None
    if parsed is None or parsed.tzinfo is None:
        raise StoreError(f"{where} must be an ISO-8601 timestamp with a UTC offset, got {value!r}")


def _run(raw: object, where: str) -> RunRecord:
    run = RunRecord(**_fields(RunRecord, raw, where))
    check_run_id(run.run_id)
    if run.fix_rounds_used < 0:
        raise StoreError(f"{where}.fix_rounds_used must be >= 0")
    if run.pr_number is not None and run.pr_number < 1:
        raise StoreError(f"{where}.pr_number must be >= 1, got {run.pr_number}")
    if run.review == "same-vendor" and not run.allow_same_vendor_verifier:
        raise StoreError(
            f"{where}: builder and verifier share vendor {run.builder_vendor!r} "
            "without allow_same_vendor_verifier"
        )
    return run


def _attempt(raw: object, run: RunRecord, where: str) -> AttemptRecord:
    attempt = AttemptRecord(**_fields(AttemptRecord, raw, where))
    if not driver_supports_vendor(attempt.driver, attempt.vendor):
        raise StoreError(f"{where}: driver {attempt.driver} cannot run vendor {attempt.vendor}")
    role_vendor = run.builder_vendor if attempt.role == "builder" else run.verifier_vendor
    if attempt.vendor != role_vendor:
        raise StoreError(
            f"{where}: {attempt.role} vendor {attempt.vendor} is not the run's {role_vendor}"
        )
    if attempt.verdict is not None and (
        attempt.role != "verifier" or attempt.status != "done" or attempt.head_sha is None
    ):
        raise StoreError(f"{where}: only a done verifier attempt on a head_sha has a verdict")
    if (attempt.status == "running") != (attempt.finished_at is None):
        raise StoreError(f"{where}: an attempt is running exactly when it has no finished_at")
    for name, number in (("cost_usd", attempt.cost_usd), ("duration_s", attempt.duration_s)):
        if number is not None and not 0 <= number < math.inf:
            raise StoreError(f"{where}.{name} must be a finite number >= 0, got {number!r}")
    return attempt


def _event(raw: object, expected_id: int, run_id: str, where: str) -> dict[str, object]:
    event = _object(raw, where)
    if set(event) != _EVENT_KEYS:
        raise StoreError(f"{where}: keys are {sorted(event)}, expected {sorted(_EVENT_KEYS)}")
    if type(event["event_id"]) is not int or event["event_id"] != expected_id:
        raise StoreError(f"{where}: event_id must be {expected_id}, got {event['event_id']!r}")
    if event["run_id"] != run_id:
        raise StoreError(f"{where}: belongs to run {event['run_id']!r}, not {run_id!r}")
    if event["kind"] not in _EVENT_KINDS:
        raise StoreError(f"{where}: unknown event kind {event['kind']!r}")
    for key in ("from_state", "to_state"):
        _value(RunState | None, event[key], f"{where}.{key}")
    head_sha = _value(str | None, event["head_sha"], f"{where}.head_sha")
    if isinstance(head_sha, str) and not head_sha.strip():
        raise StoreError(f"{where}.head_sha must not be empty")
    _object(event["detail"], f"{where}.detail")
    _timestamp(event["created_at"], f"{where}.created_at")
    return dict(event)


def _check_draft(title: str, body: str, run_id: str) -> None:
    problem = pr_draft_problem(title, body)
    if problem is not None:
        raise StoreError(f"PR draft for run {run_id} {problem}")
