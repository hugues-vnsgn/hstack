import contextlib
import fcntl
import json
import math
import os
import re
import tempfile
import types
import typing
from collections.abc import Iterator, Mapping
from dataclasses import asdict, dataclass, fields, replace
from datetime import UTC, datetime
from enum import StrEnum
from pathlib import Path
from typing import Any, Literal, Protocol, get_args, get_origin, get_type_hints

from factory.types import DRIVER_VENDOR, AttemptRecord, EventKind, RunRecord, RunState

RUN_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}")
STATUS_FILE = "status.json"
PR_DRAFT_FILE = "pr-draft.json"
LOCK_FILE = ".lock"
FORMAT_VERSION = 1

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

    def record_attempt(self, attempt: AttemptRecord) -> AttemptRecord: ...

    def get_attempts(self, run_id: str) -> tuple[AttemptRecord, ...]: ...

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

    def save_pr_draft(self, run_id: str, title: str, body: str) -> Path: ...

    def load_pr_draft(self, run_id: str) -> tuple[str, str]: ...


@dataclass(frozen=True, slots=True)
class _Doc:
    run: RunRecord
    attempts: tuple[AttemptRecord, ...]
    events: tuple[dict[str, object], ...]


class JsonRunStore:
    def __init__(self, hstack_home: Path) -> None:
        self.runs_dir = hstack_home.expanduser() / "runs"

    def run_dir(self, run_id: str) -> Path:
        directory = self.runs_dir / check_run_id(run_id)
        _refuse_symlink(self.runs_dir)
        _refuse_symlink(directory)
        return directory

    def create_run(self, run: RunRecord) -> None:
        directory = self.run_dir(run.run_id)
        text = _encode(_Doc(run, (), ()))
        _decode(json.loads(text), run.run_id, f"new run {run.run_id}")
        try:
            directory.mkdir(parents=True, exist_ok=True)
            _write_atomic(self._file(run.run_id, STATUS_FILE), text, exclusive=True)
        except FileExistsError:
            raise StoreError(f"run {run.run_id} already exists") from None
        except OSError as exc:
            raise StoreError(f"cannot create run {run.run_id} in {directory}: {exc}") from exc

    def get_run(self, run_id: str) -> RunRecord:
        return self._load(run_id).run

    def list_runs(self) -> tuple[RunRecord, ...]:
        _refuse_symlink(self.runs_dir)
        try:
            if not self.runs_dir.is_dir():
                return ()
            names = [
                entry.name
                for entry in self.runs_dir.iterdir()
                if RUN_ID.fullmatch(entry.name) and (entry / STATUS_FILE).is_file()
            ]
        except OSError as exc:
            raise StoreError(f"cannot list runs in {self.runs_dir}: {exc}") from exc
        runs = [self._load(name).run for name in names]
        runs.sort(key=lambda run: (datetime.fromisoformat(run.created_at), run.run_id))
        return tuple(reversed(runs))

    def update_run(self, run: RunRecord) -> None:
        with self._locked(run.run_id):
            doc = self._load(run.run_id)
            self._save(replace(doc, run=run))

    def record_attempt(self, attempt: AttemptRecord) -> AttemptRecord:
        with self._locked(attempt.run_id):
            doc = self._load(attempt.run_id)
            numbered = replace(attempt, attempt_id=len(doc.attempts) + 1)
            self._save(replace(doc, attempts=(*doc.attempts, numbered)))
        return numbered

    def get_attempts(self, run_id: str) -> tuple[AttemptRecord, ...]:
        return self._load(run_id).attempts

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
        try:
            plain_detail = json.loads(json.dumps(dict(detail or {}), allow_nan=False))
        except (TypeError, ValueError) as exc:
            raise StoreError(f"event detail for run {run_id} is not JSON: {exc}") from exc
        with self._locked(run_id):
            doc = self._load(run_id)
            event: dict[str, object] = {
                "event_id": len(doc.events) + 1,
                "run_id": run_id,
                "kind": kind,
                "head_sha": head_sha,
                "from_state": None if from_state is None else str(from_state),
                "to_state": None if to_state is None else str(to_state),
                "detail": plain_detail,
                "created_at": utc_now(),
            }
            self._save(replace(doc, events=(*doc.events, event)))

    def get_events(self, run_id: str) -> tuple[dict[str, object], ...]:
        return self._load(run_id).events

    def save_pr_draft(self, run_id: str, title: str, body: str) -> Path:
        with self._locked(run_id):
            self._load(run_id)
            _check_draft(title, body, run_id)
            path = self._file(run_id, PR_DRAFT_FILE)
            _write_atomic(path, json.dumps({"title": title, "body": body}, indent=2) + "\n")
        return path

    def load_pr_draft(self, run_id: str) -> tuple[str, str]:
        self._load(run_id)
        path = self._file(run_id, PR_DRAFT_FILE)
        raw = _object(_read_json(path, f"PR draft for run {run_id}"), f"{path}")
        if set(raw) != _DRAFT_KEYS:
            raise StoreError(f"{path}: keys are {sorted(raw)}, expected title and body")
        title, body = raw["title"], raw["body"]
        if not isinstance(title, str) or not isinstance(body, str):
            raise StoreError(f"{path}: title and body must be strings")
        _check_draft(title, body, run_id)
        return title, body

    def _file(self, run_id: str, name: str) -> Path:
        path = self.run_dir(run_id) / name
        _refuse_symlink(path)
        return path

    @contextlib.contextmanager
    def _locked(self, run_id: str) -> Iterator[None]:
        path = self._file(run_id, LOCK_FILE)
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
        path = self._file(run_id, STATUS_FILE)
        return _decode(_read_json(path, f"run {run_id}"), run_id, str(path))

    def _save(self, doc: _Doc) -> None:
        text = _encode(doc)
        _decode(json.loads(text), doc.run.run_id, f"new status for run {doc.run.run_id}")
        _write_atomic(self._file(doc.run.run_id, STATUS_FILE), text)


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
    run = _run(raw["run"], f"{where}: run")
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
    try:
        return json.loads(text, object_pairs_hook=_unique_keys, parse_constant=_reject_constant)
    except ValueError as exc:
        raise StoreError(f"{path}: corrupt JSON: {exc}") from exc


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
    if run.builder_vendor == run.verifier_vendor:
        raise StoreError(f"{where}: builder and verifier share vendor {run.builder_vendor!r}")
    return run


def _attempt(raw: object, run: RunRecord, where: str) -> AttemptRecord:
    attempt = AttemptRecord(**_fields(AttemptRecord, raw, where))
    if DRIVER_VENDOR[attempt.driver] != attempt.vendor:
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
    _value(str | None, event["head_sha"], f"{where}.head_sha")
    _object(event["detail"], f"{where}.detail")
    _timestamp(event["created_at"], f"{where}.created_at")
    return dict(event)


def _check_draft(title: str, body: str, run_id: str) -> None:
    problem = pr_draft_problem(title, body)
    if problem is not None:
        raise StoreError(f"PR draft for run {run_id} {problem}")
