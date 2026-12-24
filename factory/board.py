import contextlib
import os
import shlex
from collections.abc import Callable, Mapping
from datetime import datetime
from typing import Any, Literal, TypedDict, cast

from factory.drivers import redact_secrets
from factory.store import RepoLock, SqliteRunStore, StoreError
from factory.types import (
    VALID_TRANSITIONS,
    AttemptLiveness,
    AttemptRecord,
    ReviewKind,
    RunRecord,
    RunState,
)

BEAT_FRESH_S = 30
EVENT_PAGE = 50

Liveness = Literal["live", "stale"]
PidCheck = Callable[[int], bool]

_IN_PROGRESS_STATES = frozenset(
    {
        RunState.INTAKE,
        RunState.BASELINE_CHECKING,
        RunState.EXECUTING,
        RunState.DIFF_GATE,
        RunState.TIER1_CHECKING,
        RunState.TIER3_REVIEWING,
    }
)
_FINAL_STEPS = {
    RunState.BLOCKED_BASELINE: "Read the blocker. Fix the failing [setup] command or holdout "
    'set, or make Tier 1 green on {base} (see "Fix a red base" in docs/FACTORY.md), then '
    "hstack run {spec}",
    RunState.BLOCKED_DIFF_GATE: "Read the blocker for each broken rule and path, and the "
    "builder attempts in {attempts}. Narrow the work item, or for a protected-path rule "
    "list an intended path in allowed_protected_paths, then hstack run {spec}",
    RunState.BLOCKED_CIRCUIT_BREAKER: "Read the blocker and the attempts in {attempts}. "
    "Split or clarify the work item, check the holdout set if it stayed red, or raise [budgets] "
    "in the repo config if the builder ran out of budget or time, then hstack run {spec}",
    RunState.BLOCKED_PR_DRIFTED: "The PR head no longer matches head_sha, so hstack merge "
    "refuses it. Read the blocker and check the PR on GitHub. For more changes, write a "
    "new work item and hstack run it",
    RunState.FAILED_WORKER: "Read the blocker and the last builder attempt in {attempts}. "
    "Fix the cause, then hstack run {spec}",
    RunState.ABORTED: "It ended without a merge, and the blocker names the cause. "
    "To try again, hstack run {spec}",
}


class AttemptView(TypedDict):
    attempt_id: int
    role: str
    driver: str
    model: str
    effort: str
    status: str
    liveness: Liveness | None
    last_activity: str | None
    heartbeat_at: str | None
    age_s: float | None


class AttemptDetail(AttemptView):
    verdict: str | None
    head_sha: str | None


class RunView(TypedDict):
    run_id: str
    repo_id: str
    work_item_id: str
    state: str
    review: ReviewKind
    pr_url: str | None
    repo_busy: bool
    next: str | None
    attempt: AttemptView | None


class Board(TypedDict):
    generated_at: str
    events_cursor: int
    runs: list[RunView]


class RunDetail(TypedDict):
    run_id: str
    state: str
    review: ReviewKind
    work_item_id: str
    repo_id: str
    base_branch: str
    base_sha: str
    branch_name: str
    head_sha: str | None
    fix_rounds_used: int
    pending_action: str | None
    override_sha: str | None
    block_reason: str | None
    pr_url: str | None
    attempts: list[AttemptDetail]
    pr_draft_title: str | None
    repo_busy: bool
    next: str | None


class EventPage(TypedDict):
    events_cursor: int
    events: list[dict[str, object]]


def pid_alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def board(store: SqliteRunStore, now: datetime, alive: PidCheck) -> Board:
    events_cursor = store.last_event_cursor()
    runs: list[RunView] = []
    for run in store.list_runs():
        if not VALID_TRANSITIONS[run.state]:
            continue
        attempts = store.get_attempts(run.run_id)
        seen = store.get_liveness(run.run_id)
        latest = _attempt_view(run, attempts[-1], seen, now, alive) if attempts else None
        busy = RepoLock(store.home, run.repo_id).is_busy()
        runs.append(
            {
                "run_id": run.run_id,
                "repo_id": run.repo_id,
                "work_item_id": run.work_item_id,
                "state": str(run.state),
                "review": run.review,
                "pr_url": run.pr_url,
                "repo_busy": busy,
                "next": _next_step(store, run, busy),
                "attempt": latest,
            }
        )
    return _redacted(
        Board(generated_at=now.isoformat(), events_cursor=events_cursor, runs=runs)
    )


def run_detail(store: SqliteRunStore, run_id: str, now: datetime, alive: PidCheck) -> RunDetail:
    run = store.get_run(run_id)
    records = store.get_attempts(run_id)
    seen = store.get_liveness(run_id)
    attempts: list[AttemptDetail] = [
        {
            **_attempt_view(run, attempt, seen, now, alive),
            "verdict": attempt.verdict,
            "head_sha": attempt.head_sha,
        }
        for attempt in records
    ]
    title = None
    if run.state is RunState.VERIFIED and run.head_sha:
        with contextlib.suppress(StoreError):
            title, _ = store.load_pr_draft(run_id)
    busy = RepoLock(store.home, run.repo_id).is_busy()
    return _redacted(
        RunDetail(
            run_id=run.run_id,
            state=str(run.state),
            review=run.review,
            work_item_id=run.work_item_id,
            repo_id=run.repo_id,
            base_branch=run.base_branch,
            base_sha=run.base_sha,
            branch_name=run.branch_name,
            head_sha=run.head_sha,
            fix_rounds_used=run.fix_rounds_used,
            pending_action=run.pending_action,
            override_sha=run.override_sha,
            block_reason=run.block_reason,
            pr_url=run.pr_url,
            attempts=attempts,
            pr_draft_title=title,
            repo_busy=busy,
            next=_next_step(store, run, busy),
        )
    )


def events_since(store: SqliteRunStore, cursor: int) -> EventPage:
    page = store.events_since(cursor, EVENT_PAGE)
    return _redacted(
        EventPage(
            events_cursor=page[-1][0] if page else cursor, events=[event for _, event in page]
        )
    )


def _attempt_view(
    run: RunRecord,
    attempt: AttemptRecord,
    seen: Mapping[int, AttemptLiveness],
    now: datetime,
    alive: PidCheck,
) -> AttemptView:
    beat = seen[attempt.attempt_id]
    liveness: Liveness | None = None
    age_s = None
    if attempt.status == "running":
        last_sign = datetime.fromisoformat(beat.heartbeat_at or attempt.started_at)
        age_s = max(0.0, (now - last_sign).total_seconds())
        fresh = age_s <= BEAT_FRESH_S
        liveness = "live" if fresh and (beat.pid is None or alive(beat.pid)) else "stale"
    return {
        "attempt_id": attempt.attempt_id,
        "role": attempt.role,
        "driver": attempt.driver,
        "model": attempt.model,
        "effort": attempt.effort,
        "status": attempt.status,
        "liveness": liveness,
        "last_activity": _inside_clone(beat.last_activity, run.clone_path),
        "heartbeat_at": beat.heartbeat_at,
        "age_s": None if age_s is None else round(age_s, 1),
    }


def _inside_clone(activity: str | None, clone_path: str) -> str | None:
    if activity is None:
        return None
    tool, space, path = activity.partition(" ")
    return f"{tool}{space}{path.removeprefix(f'{clone_path}/')}"


def _next_step(store: SqliteRunStore, run: RunRecord, busy: bool) -> str | None:
    if busy and VALID_TRANSITIONS[run.state]:
        return None
    return _next_hint(store, run)


def _next_hint(store: SqliteRunStore, run: RunRecord) -> str | None:
    if run.pending_action is not None:
        return f"hstack resume {run.run_id}"
    if run.state is RunState.VERIFIED and run.head_sha:
        return f"hstack publish {run.run_id} --sha {run.head_sha}"
    if run.state is RunState.PR_OPENED and run.head_sha:
        return f"hstack merge {run.run_id} --sha {run.head_sha}"
    if run.state is RunState.BLOCKED_BUILDER_QUOTA or run.state in _IN_PROGRESS_STATES:
        return f"hstack resume {run.run_id}"
    if run.state is RunState.BLOCKED_VERIFIER_UNAVAILABLE:
        if not run.head_sha:
            return f"hstack resume {run.run_id}"
        return (
            f"hstack resume {run.run_id} (owner only: hstack override-verifier "
            f'{run.run_id} --sha {run.head_sha} --reason "<text>")'
        )
    final_step = _FINAL_STEPS.get(run.state)
    if final_step is None:
        return None
    return "this run is final. " + final_step.format(
        base=run.base_branch,
        spec=shlex.quote(run.spec_path),
        attempts=f"{store.runs_dir / run.run_id / 'attempts'}/",
    )


def _redacted[T](value: T) -> T:
    clean: Any = value
    if isinstance(value, str):
        clean = redact_secrets(value)
    elif isinstance(value, dict):
        clean = {key: _redacted(item) for key, item in value.items()}
    elif isinstance(value, list):
        clean = [_redacted(item) for item in value]
    return cast(T, clean)
