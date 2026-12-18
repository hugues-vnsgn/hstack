import argparse
import sys
from collections.abc import Sequence
from pathlib import Path

from factory.clone import CloneError
from factory.config import ConfigError, default_hstack_home
from factory.drivers import DriverError, redact_secrets
from factory.engine import EngineError, publish_verified_run, run_work_item
from factory.safe_output import SHA, SafeOutputError
from factory.store import JsonRunStore, StoreError, check_run_id
from factory.types import RunRecord, RunState

_ERRORS = (
    ConfigError,
    CloneError,
    DriverError,
    EngineError,
    SafeOutputError,
    StoreError,
    ValueError,
    OSError,
)
_HOME_HELP = "hStack home directory (default: $HSTACK_HOME or ~/.hstack)"


def main(argv: Sequence[str] | None = None) -> int:
    parser = _parser()
    try:
        args = parser.parse_args(argv)
    except SystemExit as exc:
        return exc.code if isinstance(exc.code, int) else 2
    home: Path = (args.home or default_hstack_home()).expanduser()
    try:
        code: int = args.command(args, home)
    except _ERRORS as exc:
        print(f"hstack: {redact_secrets(str(exc))}", file=sys.stderr)
        return 1
    return code


def _parser() -> argparse.ArgumentParser:
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--home", type=Path, default=argparse.SUPPRESS, help=_HOME_HELP)
    parser = argparse.ArgumentParser(
        prog="hstack", description="hStack Control Plane, Milestone 1 commands."
    )
    parser.add_argument("--home", type=Path, default=None, help=_HOME_HELP)
    commands = parser.add_subparsers(required=True, metavar="command")
    run = commands.add_parser(
        "run", parents=[common], help="run a work item locally until VERIFIED or blocked"
    )
    run.add_argument("spec", type=Path, help="path to the work item spec (.md)")
    run.set_defaults(command=_run)
    status = commands.add_parser("status", parents=[common], help="show runs, or one run")
    status.add_argument("run_id", nargs="?", type=_run_id, help="run to show in detail")
    status.set_defaults(command=_status)
    publish = commands.add_parser(
        "publish", parents=[common], help="push a VERIFIED run and open its pull request"
    )
    publish.add_argument("run_id", type=_run_id)
    publish.add_argument("--sha", required=True, type=_sha, help="the run's verified head_sha")
    publish.set_defaults(command=_publish)
    return parser


def _run_id(value: str) -> str:
    try:
        return check_run_id(value)
    except StoreError as exc:
        raise argparse.ArgumentTypeError(str(exc)) from None


def _sha(value: str) -> str:
    if not SHA.fullmatch(value):
        raise argparse.ArgumentTypeError(f"{value!r} is not a full lowercase hex commit sha")
    return value


def _run(args: argparse.Namespace, home: Path) -> int:
    run = run_work_item(args.spec, hstack_home=home)
    _show(JsonRunStore(home), run)
    return 0 if run.state is RunState.VERIFIED else 1


def _status(args: argparse.Namespace, home: Path) -> int:
    store = JsonRunStore(home)
    if args.run_id is not None:
        _show(store, store.get_run(args.run_id))
        return 0
    runs = store.list_runs()
    if not runs:
        print(f"no runs under {store.runs_dir}")
        return 0
    print(f"{'RUN':<32}  {'STATE':<28}  {'WORK ITEM':<24}  CREATED")
    for run in runs:
        print(f"{run.run_id:<32}  {run.state:<28}  {run.work_item_id:<24}  {run.created_at}")
    return 0


def _publish(args: argparse.Namespace, home: Path) -> int:
    result = publish_verified_run(args.run_id, args.sha, hstack_home=home)
    print(f"opened PR #{result.pr_number} {result.pr_url} at {result.head_sha}")
    return 0


def _show(store: JsonRunStore, run: RunRecord) -> None:
    rows = [
        ("run", run.run_id),
        ("state", str(run.state)),
        ("work item", f"{run.work_item_id} in {run.repo_id}"),
        ("base", f"{run.base_branch} @ {run.base_sha}"),
        ("branch", run.branch_name),
        ("head_sha", run.head_sha or "-"),
        ("fix rounds", str(run.fix_rounds_used)),
    ]
    if run.block_reason:
        rows.append(("blocker", run.block_reason))
    if run.pr_url:
        rows.append(("pr", run.pr_url))
    for label, value in rows:
        print(f"{label:<11} {value}")
    attempts = store.get_attempts(run.run_id)
    if attempts:
        print("attempts")
    for attempt in attempts:
        verdict = f" {attempt.verdict}" if attempt.verdict else ""
        print(
            f"  {attempt.attempt_id:>2} {attempt.role:<8} {attempt.model} {attempt.effort} "
            f"{attempt.status}{verdict} at {attempt.head_sha}"
        )
    if run.state is RunState.VERIFIED and run.head_sha:
        try:
            title, _ = store.load_pr_draft(run.run_id)
        except StoreError:
            title = "(missing)"
        print(f"{'pr draft':<11} {title}")
        print(f"{'next':<11} hstack publish {run.run_id} --sha {run.head_sha}")
