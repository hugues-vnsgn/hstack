import argparse
import contextlib
import json
import logging
import re
import signal
import sys
import time
from collections.abc import Callable, Iterator, Sequence
from datetime import UTC, datetime
from importlib.metadata import PackageNotFoundError, version
from pathlib import Path

from factory.board import Board, board, pid_alive, run_detail
from factory.clone import CloneError
from factory.config import SLUG, ConfigError, default_hstack_home
from factory.drivers import DriverError, redact_secrets
from factory.engine import (
    EngineError,
    check_holdout,
    check_reason,
    close_run,
    merge_verified_run,
    open_store,
    override_verifier,
    publish_verified_run,
    resume_run,
    run_doctor,
    run_work_item,
)
from factory.ingest import IngestError, ingest_github_issue
from factory.mcp import serve
from factory.safe_output import SHA, SafeOutputError
from factory.store import SqliteRunStore, StoreError, check_run_id
from factory.types import RunState

_ERRORS = (
    ConfigError,
    CloneError,
    DriverError,
    EngineError,
    IngestError,
    SafeOutputError,
    StoreError,
    ValueError,
    OSError,
)
_ISSUE_NUMBER = re.compile(r"[1-9][0-9]{0,9}")
_HOME_HELP = "hStack home directory (default: $HSTACK_HOME or ~/.hstack)"
_RESUMED_OK_STATES = frozenset({RunState.VERIFIED, RunState.PR_OPENED, RunState.MERGED})
_WATCH_S = 2


def main(argv: Sequence[str] | None = None) -> int:
    parser = _parser()
    try:
        args = parser.parse_args(argv)
        if getattr(args, "watch", False) and args.run_id is not None:
            parser.error("status --watch shows every active run and takes no run id")
    except SystemExit as exc:
        return exc.code if isinstance(exc.code, int) else 2
    home: Path = (args.home or default_hstack_home()).expanduser()
    notices = logging.StreamHandler()
    notices.setFormatter(logging.Formatter("hstack: %(message)s"))
    logging.getLogger("factory").addHandler(notices)
    try:
        with _stop_signals():
            code: int = args.command(args, home)
    except _ERRORS as exc:
        print(f"hstack: {redact_secrets(str(exc))}", file=sys.stderr)
        return 1
    finally:
        logging.getLogger("factory").removeHandler(notices)
    return code


@contextlib.contextmanager
def _stop_signals() -> Iterator[None]:
    """Let SIGTERM and SIGHUP end a command as Ctrl-C does, so that its cleanup runs.

    Only the first signal counts. A closed terminal can send SIGHUP twice, and the second one
    would end the process in the middle of the cleanup.
    """
    signals = (signal.SIGTERM, signal.SIGHUP)
    taken = [signum for signum in signals if signal.getsignal(signum) is signal.SIG_DFL]

    def handle_all(handler: Callable[[int, object], None] | signal.Handlers) -> None:
        for signum in taken:
            signal.signal(signum, handler)

    def stop(signum: int, _: object) -> None:
        handle_all(signal.SIG_IGN)
        raise SystemExit(128 + signum)

    handle_all(stop)
    try:
        yield
    finally:
        handle_all(signal.SIG_DFL)


def _parser() -> argparse.ArgumentParser:
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--home", type=Path, default=argparse.SUPPRESS, help=_HOME_HELP)
    parser = argparse.ArgumentParser(prog="hstack", description="hStack Control Plane.")
    parser.add_argument("--home", type=Path, default=None, help=_HOME_HELP)
    parser.add_argument("--version", action="version", version=f"%(prog)s {_version()}")
    commands = parser.add_subparsers(required=True, metavar="command")

    run = commands.add_parser(
        "run", parents=[common], help="run a work item locally until VERIFIED or blocked"
    )
    run.add_argument("spec", type=Path, help="path to the work item spec (.md)")
    run.set_defaults(command=_run)

    status = commands.add_parser("status", parents=[common], help="show runs, or one run")
    status.add_argument("run_id", nargs="?", type=_run_id, help="run to show in detail")
    view = status.add_mutually_exclusive_group()
    view.add_argument("--json", action="store_true", help="print the board, or one run, as JSON")
    view.add_argument("--watch", action="store_true", help="redraw the active runs until Ctrl-C")
    status.set_defaults(command=_status)

    publish = commands.add_parser(
        "publish", parents=[common], help="push a VERIFIED run and open its pull request"
    )
    publish.add_argument("run_id", type=_run_id)
    publish.add_argument("--sha", required=True, type=_sha, help="the run's verified head_sha")
    publish.set_defaults(command=_publish)

    doctor = commands.add_parser(
        "doctor",
        parents=[common],
        help="check CLIs, quotas, forge auth, sandbox and ledger",
    )
    doctor.add_argument("--repo", default=None, type=_repo_id, help="check only one repo config")
    doctor.set_defaults(command=_doctor)

    resume = commands.add_parser(
        "resume",
        parents=[common],
        help="reconcile Safe Outputs or resume a blocked/crashed run",
    )
    resume.add_argument("run_id", type=_run_id)
    resume.set_defaults(command=_resume)

    override = commands.add_parser(
        "override-verifier",
        parents=[common],
        help="owner only: override BLOCKED_VERIFIER_UNAVAILABLE with a human reason",
    )
    override.add_argument("run_id", type=_run_id)
    override.add_argument("--sha", required=True, type=_sha, help="the run's current head_sha")
    override.add_argument(
        "--reason", required=True, type=_reason, help="single-line human override reason"
    )
    override.set_defaults(command=_override_verifier)

    merge = commands.add_parser(
        "merge",
        parents=[common],
        help="check CI and squash-merge a PR_OPENED run at head_sha",
    )
    merge.add_argument("run_id", type=_run_id)
    merge.add_argument("--sha", required=True, type=_sha, help="the PR's verified head_sha")
    merge.set_defaults(command=_merge)

    close = commands.add_parser(
        "close",
        parents=[common],
        help="end a run that will not be published, on the owner's go-ahead",
    )
    close.add_argument("run_id", type=_run_id)
    close.add_argument(
        "--reason", required=True, type=_reason, help="single-line reason for closing the run"
    )
    close.set_defaults(command=_close)

    ingest = commands.add_parser(
        "ingest",
        parents=[common],
        help="turn an external work item into a local spec",
    )
    ingest_sources = ingest.add_subparsers(required=True, metavar="source")
    ingest_gh = ingest_sources.add_parser(
        "gh",
        parents=[common],
        help="ingest one GitHub issue into a local work item spec",
    )
    ingest_gh.add_argument("repo_id", type=_repo_id, help="configured repo id")
    ingest_gh.add_argument("issue_number", type=_issue_number, help="GitHub issue number")
    ingest_gh.add_argument(
        "--refresh",
        action="store_true",
        help="overwrite an existing spec whose contents changed",
    )
    ingest_gh.set_defaults(command=_ingest_gh)

    mcp = commands.add_parser(
        "mcp",
        parents=[common],
        help="serve the read-only factory board to a chat over stdio MCP",
    )
    mcp.set_defaults(command=_mcp)

    check_holdout_set = commands.add_parser(
        "check-holdout",
        parents=[common],
        help="run a holdout set on the base, alone and with each reference patch",
    )
    check_holdout_set.add_argument("repo_id", type=_repo_id, help="configured repo id")
    check_holdout_set.add_argument("name", type=_set_name, help="name of the holdout set")
    check_holdout_set.add_argument(
        "--base-branch", default=None, help="branch to check on (default: the one of the repo)"
    )
    check_holdout_set.set_defaults(command=_check_holdout)

    return parser


def _version() -> str:
    try:
        return version("hstack-factory")
    except PackageNotFoundError:
        return "unknown (not installed)"


def _run_id(value: str) -> str:
    try:
        return check_run_id(value)
    except StoreError as exc:
        raise argparse.ArgumentTypeError(str(exc)) from None


def _sha(value: str) -> str:
    if not SHA.fullmatch(value):
        raise argparse.ArgumentTypeError(f"{value!r} is not a full lowercase hex commit sha")
    return value


def _repo_id(value: str) -> str:
    if not SLUG.fullmatch(value):
        raise argparse.ArgumentTypeError(f"repo id must be a lowercase slug, got {value!r}")
    return value


def _set_name(value: str) -> str:
    if not SLUG.fullmatch(value):
        raise argparse.ArgumentTypeError(f"set name must be a lowercase slug, got {value!r}")
    return value


def _issue_number(value: str) -> int:
    if not _ISSUE_NUMBER.fullmatch(value):
        raise argparse.ArgumentTypeError(
            f"issue number must be a positive integer, got {value!r}"
        )
    return int(value)


def _reason(value: str) -> str:
    try:
        return check_reason(value)
    except EngineError as exc:
        raise argparse.ArgumentTypeError(str(exc)) from None


def _run(args: argparse.Namespace, home: Path) -> int:
    run = run_work_item(args.spec, hstack_home=home)
    _show(home, run.run_id)
    return 0 if run.state is RunState.VERIFIED else 1


def _status(args: argparse.Namespace, home: Path) -> int:
    if args.watch:
        _watch(home)
        return 0
    if args.json:
        reader, now = SqliteRunStore(home.resolve(), read_only=True), datetime.now(UTC)
        shown = (
            board(reader, now, pid_alive)
            if args.run_id is None
            else run_detail(reader, args.run_id, now, pid_alive)
        )
        print(json.dumps(shown, indent=2))
        return 0
    store = open_store(home)
    if args.run_id is not None:
        _show(home, args.run_id)
        return 0
    runs = store.list_runs()
    if not runs:
        print(f"no runs under {home}")
        return 0
    print(f"{'RUN':<32}  {'STATE':<28}  {'REVIEW':<12}  {'WORK ITEM':<24}  CREATED")
    for run in runs:
        print(
            f"{run.run_id:<32}  {run.state:<28}  {run.review:<12}  {run.work_item_id:<24}  "
            f"{run.created_at}"
        )
    return 0


def _publish(args: argparse.Namespace, home: Path) -> int:
    result = publish_verified_run(args.run_id, args.sha, hstack_home=home)
    print(f"opened PR #{result.pr_number} {result.pr_url} at {result.head_sha}")
    return 0


def _doctor(args: argparse.Namespace, home: Path) -> int:
    report = run_doctor(args.repo, hstack_home=home)
    for check in report.checks:
        status = "PASS" if check.passed else "FAIL"
        print(f"{status}  {check.name:<28}  {redact_secrets(check.detail)}")
    print(f"doctor: {'PASS' if report.passed else 'FAIL'}")
    return 0 if report.passed else 1


def _resume(args: argparse.Namespace, home: Path) -> int:
    run = resume_run(args.run_id, hstack_home=home)
    _show(home, run.run_id)
    return 0 if run.state in _RESUMED_OK_STATES else 1


def _override_verifier(args: argparse.Namespace, home: Path) -> int:
    run = override_verifier(args.run_id, args.sha, args.reason, hstack_home=home)
    _show(home, run.run_id)
    return 0 if run.state is RunState.VERIFIED else 1


def _merge(args: argparse.Namespace, home: Path) -> int:
    result = merge_verified_run(args.run_id, args.sha, hstack_home=home)
    print(f"merged PR #{result.pr_number} {result.pr_url} at {result.head_sha}")
    return 0


def _close(args: argparse.Namespace, home: Path) -> int:
    run = close_run(args.run_id, args.reason, hstack_home=home)
    _show(home, run.run_id)
    return 0


def _ingest_gh(args: argparse.Namespace, home: Path) -> int:
    spec_path = ingest_github_issue(
        args.repo_id, args.issue_number, refresh=args.refresh, hstack_home=home
    )
    print(spec_path)
    return 0


def _mcp(args: argparse.Namespace, home: Path) -> int:
    store = SqliteRunStore(home.resolve(), read_only=True)
    with contextlib.suppress(KeyboardInterrupt):
        serve(store, _version(), sys.stdin.buffer, sys.stdout)
    return 0


def _check_holdout(args: argparse.Namespace, home: Path) -> int:
    check = check_holdout(args.repo_id, args.name, base_branch=args.base_branch, hstack_home=home)
    print("\n".join(check.lines))
    return 0 if check.passed else 1


def _show(home: Path, run_id: str) -> None:
    store = SqliteRunStore(home.resolve())
    run = run_detail(store, run_id, datetime.now(UTC), pid_alive)
    same_vendor = run["review"] == "same-vendor"
    advice = ", so a PASS is advice only: no second vendor checks this run"
    rows = [
        ("run", run["run_id"]),
        ("state", run["state"]),
        ("review", f"{run['review']}{advice if same_vendor else ''}"),
        ("work item", f"{run['work_item_id']} in {run['repo_id']}"),
        ("base", f"{run['base_branch']} @ {run['base_sha']}"),
        ("branch", run["branch_name"]),
        ("head_sha", run["head_sha"] or "-"),
        ("fix rounds", str(run["fix_rounds_used"])),
    ]
    if run["pending_action"]:
        rows.append(("pending", run["pending_action"]))
    if run["override_sha"]:
        rows.append(("override", run["override_sha"]))
    if run["block_reason"]:
        rows.append(("blocker", run["block_reason"]))
    if (fault := _formatter_fault(store, run_id)) is not None:
        rows.append(("formatter", fault))
    if (unfinished := _unfinished_work(store, run_id)) is not None:
        rows.append(("unfinished", unfinished))
    for name in _unproven_holdouts(store, run_id):
        rows.append(("holdout", f"{name} is not proven, because it has no reference patch"))
    if run["pr_url"]:
        rows.append(("pr", run["pr_url"]))
    for label, value in rows:
        print(f"{label:<11} {_printable(value)}")
    if run["attempts"]:
        print("attempts")
    for attempt in run["attempts"]:
        verdict = f" {attempt['verdict']}" if attempt["verdict"] else ""
        if same_vendor and attempt["verdict"] == "PASS":
            verdict += " (same-vendor, advice only)"
        line = (
            f"  {attempt['attempt_id']:>2} {attempt['role']:<8} {attempt['model']} "
            f"{attempt['effort']} {attempt['status']}{verdict} at {attempt['head_sha']}"
        )
        print(_printable(line))
    if run["state"] == RunState.VERIFIED and run["head_sha"]:
        print(f"{'pr draft':<11} {_printable(run['pr_draft_title'] or '(missing)')}")
    if run["next"]:
        print(f"{'next':<11} {_printable(run['next'])}")


def _formatter_fault(store: SqliteRunStore, run_id: str) -> str | None:
    for event in reversed(store.get_events(run_id)):
        detail = event["detail"]
        if isinstance(detail, dict) and detail.get("gate") == "format":
            fault = str(detail["summary"]).partition("\n")[0]
            return None if detail["passed"] else redact_secrets(fault)
    return None


def _unfinished_work(store: SqliteRunStore, run_id: str) -> str | None:
    for event in reversed(store.get_events(run_id)):
        detail = event["detail"]
        if isinstance(detail, dict) and detail.get("gate") == "unfinished_work":
            return redact_secrets(str(detail["summary"]))
    return None


def _unproven_holdouts(store: SqliteRunStore, run_id: str) -> list[str]:
    for event in store.get_events(run_id):
        detail = event["detail"]
        if event["to_state"] == RunState.BASELINE_CHECKING and isinstance(detail, dict):
            # An older hStack knew no reference patch, so its runs do not have the second key.
            referenced = detail.get("holdouts_with_reference", [])
            return [name for name in detail.get("holdouts", {}) if name not in referenced]
    return []


def _watch(home: Path) -> None:
    store = SqliteRunStore(home.resolve(), read_only=True)
    clear = "\x1b[H\x1b[2J" if sys.stdout.isatty() else ""
    with contextlib.suppress(KeyboardInterrupt):
        while True:
            frame = _board_table(board(store, datetime.now(UTC), pid_alive))
            print(f"{clear}{frame}", flush=True)
            time.sleep(_WATCH_S)


def _board_table(shown: Board) -> str:
    rows = [
        ("RUN", "STATE", "REVIEW", "WORK ITEM", "BUSY", "LIVE", "ATTEMPT", "AGE", "LAST ACTIVITY")
    ]
    for run in shown["runs"]:
        attempt = run["attempt"]
        busy = "yes" if run["repo_busy"] else "no"
        live = number = age = activity = "-"
        if attempt is not None:
            number = f"{attempt['attempt_id']} {attempt['role']}"
            live = attempt["liveness"] or "-"
            age = "-" if attempt["age_s"] is None else f"{attempt['age_s']:.0f}s"
            activity = _printable(attempt["last_activity"] or "-")
        rows.append(
            (
                run["run_id"],
                run["state"],
                run["review"],
                run["work_item_id"],
                busy,
                live,
                number,
                age,
                activity,
            )
        )
    widths = [max(map(len, column)) for column in zip(*rows, strict=True)]
    lines = [
        "  ".join(cell.ljust(width) for cell, width in zip(row, widths, strict=True)).rstrip()
        for row in rows
    ]
    return "\n".join([f"active runs at {shown['generated_at']} (Ctrl-C stops)", *lines])


def _printable(text: str) -> str:
    return "".join(filter(str.isprintable, " ".join(text.splitlines())))
