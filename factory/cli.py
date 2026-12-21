import argparse
import re
import shlex
import sys
from collections.abc import Sequence
from importlib.metadata import PackageNotFoundError, version
from pathlib import Path

from factory.clone import CloneError
from factory.config import SLUG, ConfigError, default_hstack_home
from factory.drivers import DriverError, redact_secrets
from factory.engine import (
    EngineError,
    merge_verified_run,
    open_store,
    override_verifier,
    publish_verified_run,
    resume_run,
    run_doctor,
    run_work_item,
)
from factory.ingest import IngestError, ingest_github_issue
from factory.safe_output import SHA, SafeOutputError
from factory.store import RunStore, StoreError, check_run_id
from factory.types import RunRecord, RunState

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
    RunState.BLOCKED_BASELINE: "Read the blocker. Fix the failing [setup] command, or make "
    'Tier 1 green on {base} (see "Fix a red base" in docs/FACTORY.md), then hstack run {spec}',
    RunState.BLOCKED_DIFF_GATE: "Read the blocker for each broken rule and path, and the "
    "builder attempts in {attempts}. Narrow the work item, or for a protected-path rule "
    "list an intended path in allowed_protected_paths, then hstack run {spec}",
    RunState.BLOCKED_CIRCUIT_BREAKER: "Read the blocker and the attempts in {attempts}. "
    "Split or clarify the work item, or raise [budgets] in the repo config if the builder ran "
    "out of budget or time, then hstack run {spec}",
    RunState.BLOCKED_PR_DRIFTED: "The PR head no longer matches head_sha, so hstack merge "
    "refuses it. Read the blocker and check the PR on GitHub. For more changes, write a "
    "new work item and hstack run it",
    RunState.FAILED_WORKER: "Read the blocker and the last builder attempt in {attempts}. "
    "Fix the cause, then hstack run {spec}",
    RunState.ABORTED: "Its PR was closed without merging. To try again, hstack run {spec}",
}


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


def _issue_number(value: str) -> int:
    if not _ISSUE_NUMBER.fullmatch(value):
        raise argparse.ArgumentTypeError(
            f"issue number must be a positive integer, got {value!r}"
        )
    return int(value)


def _reason(value: str) -> str:
    if not value.strip():
        raise argparse.ArgumentTypeError("override reason must not be empty")
    if any(ch in value for ch in "\r\n\x00"):
        raise argparse.ArgumentTypeError("override reason must be one line with no NUL byte")
    return value


def _run(args: argparse.Namespace, home: Path) -> int:
    run = run_work_item(args.spec, hstack_home=home)
    _show(open_store(home), run, home)
    return 0 if run.state is RunState.VERIFIED else 1


def _status(args: argparse.Namespace, home: Path) -> int:
    store = open_store(home)
    if args.run_id is not None:
        _show(store, store.get_run(args.run_id), home)
        return 0
    runs = store.list_runs()
    if not runs:
        print(f"no runs under {home}")
        return 0
    print(f"{'RUN':<32}  {'STATE':<28}  {'WORK ITEM':<24}  CREATED")
    for run in runs:
        print(f"{run.run_id:<32}  {run.state:<28}  {run.work_item_id:<24}  {run.created_at}")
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
    _show(open_store(home), run, home)
    return 0 if run.state in _RESUMED_OK_STATES else 1


def _override_verifier(args: argparse.Namespace, home: Path) -> int:
    run = override_verifier(args.run_id, args.sha, args.reason, hstack_home=home)
    _show(open_store(home), run, home)
    return 0 if run.state is RunState.VERIFIED else 1


def _merge(args: argparse.Namespace, home: Path) -> int:
    result = merge_verified_run(args.run_id, args.sha, hstack_home=home)
    print(f"merged PR #{result.pr_number} {result.pr_url} at {result.head_sha}")
    return 0


def _ingest_gh(args: argparse.Namespace, home: Path) -> int:
    spec_path = ingest_github_issue(
        args.repo_id, args.issue_number, refresh=args.refresh, hstack_home=home
    )
    print(spec_path)
    return 0


def _next_hint(run: RunRecord, attempts: Path) -> str | None:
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
        base=run.base_branch, spec=shlex.quote(run.spec_path), attempts=f"{attempts}/"
    )


def _show(store: RunStore, run: RunRecord, home: Path) -> None:
    rows = [
        ("run", run.run_id),
        ("state", str(run.state)),
        ("work item", f"{run.work_item_id} in {run.repo_id}"),
        ("base", f"{run.base_branch} @ {run.base_sha}"),
        ("branch", run.branch_name),
        ("head_sha", run.head_sha or "-"),
        ("fix rounds", str(run.fix_rounds_used)),
    ]
    if run.pending_action:
        rows.append(("pending", run.pending_action))
    if run.override_sha:
        rows.append(("override", run.override_sha))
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
    hint = _next_hint(run, home.resolve() / "runs" / run.run_id / "attempts")
    if hint:
        print(f"{'next':<11} {hint}")
