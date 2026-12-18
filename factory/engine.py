import re
import tempfile
import uuid
from collections.abc import Callable, Mapping
from dataclasses import asdict, dataclass, replace
from pathlib import Path
from types import MappingProxyType

from factory.clone import (
    CloneError,
    commit_worker_changes,
    cp_mirror_path,
    create_tier1_checkout,
    create_worker_clone,
    diff_commits,
    ensure_base_deps_cache,
    fetch_base_sha,
)
from factory.config import default_hstack_home, load_spec_and_repo, resolve_repo_config
from factory.drivers import (
    BuilderDriver,
    BuilderRequest,
    DriverError,
    VerifierDriver,
    VerifierRequest,
    make_builder_driver,
    make_verifier_driver,
    redact_secrets,
)
from factory.gates import run_diff_gate, run_tier1
from factory.safe_output import SafeOutputError, check_publishable, publish_run
from factory.store import JsonRunStore, RunStore, check_run_id, utc_now
from factory.types import (
    DRIVER_VENDOR,
    AttemptRecord,
    AttemptRole,
    BuilderResult,
    PublishResult,
    RepoConfig,
    RunRecord,
    RunState,
    Tier1Result,
    VerdictValue,
    VerifierFinding,
    VerifierResult,
    WorkItemSpec,
    can_transition,
)

_WHY_MAX_LINES = 8
_FINDINGS_MAX = 8
_BACKTICKS = re.compile(r"`+")
_CO_AUTHORED = re.compile(r"\s*co-authored-by\s*:", re.IGNORECASE)


class EngineError(RuntimeError):
    pass


def build_builder_brief(spec: WorkItemSpec, *, feedback: str | None = None) -> str:
    allowed = ", ".join(f"`{path}`" for path in spec.allowed_protected_paths) or "none"
    lines = [
        f"# {spec.title}",
        "",
        f"Work item `{spec.work_item_id}` in repo `{spec.repo_id}`, based on `{spec.base_branch}`.",
        "",
        "## Spec",
        "",
        spec.body.strip(),
        "",
        "## Rules",
        "",
        "- You have no shell. Use only Read, Edit, Write, Glob and Grep inside this checkout.",
        "- Do not commit, push or touch `.git/`. The Control Plane commits your edits.",
        "- Do not change lockfiles, protected paths, existing files under `tests/` or "
        "`package.json` scripts. The Diff Gate rejects such a diff before any check runs.",
        f"- Protected paths this work item may change: {allowed}.",
        "- New test files are welcome. Leave only the edits the spec needs.",
    ]
    if feedback:
        lines += [
            "",
            "## Fix round",
            "",
            "Your previous commit failed the check below. Fix the cause and keep the rest.",
            "",
            feedback.strip(),
        ]
    return "\n".join(lines) + "\n"


def build_verifier_brief(
    spec: WorkItemSpec, diff_text: str, tier1_summary: str, head_sha: str
) -> str:
    lines = [
        f"# Tier-3 review of commit {head_sha}",
        "",
        "You are the cross-vendor reviewer. Judge whether the diff below, at this commit only, "
        "meets the spec. Do not run commands, edit files or call tools.",
        "",
        'Answer with JSON only: {"verdict": "PASS" or "FAIL", "findings": [{"severity": '
        '"blocking" or "non-blocking", "path": "<file>", "line": <integer or null>, '
        '"message": "<what is wrong>"}]}.',
        "Return FAIL with at least one blocking finding when the diff misses the spec, breaks "
        "behavior, weakens a test or opens a security hole. A PASS has no blocking finding.",
        "",
        f"## Spec: {spec.title}",
        "",
        spec.body.strip(),
        "",
        "## Tier 1 summary",
        "",
        _fenced(tier1_summary.strip(), "text"),
        "",
        f"## Diff at {head_sha}",
        "",
        _fenced(diff_text.rstrip("\n"), "diff"),
    ]
    return "\n".join(lines) + "\n"


def build_pr_draft(
    spec: WorkItemSpec, run: RunRecord, tier1_summary: str, verifier_result: VerifierResult
) -> tuple[str, str]:
    head = _require_head(run)
    findings = [_finding_line(finding) for finding in verifier_result.findings]
    if len(findings) > _FINDINGS_MAX:
        findings[_FINDINGS_MAX:] = [f"  - and {len(findings) - _FINDINGS_MAX} more"]
    rounds = run.fix_rounds_used
    tier1_head = (_clean(tier1_summary).strip().splitlines() or ["Tier 1 not recorded"])[0]
    lines = [
        "## Why",
        "",
        *_why(_clean(spec.body)),
        "",
        "## What changed",
        "",
        f"hStack run `{run.run_id}` committed `{head}` on `{run.branch_name}` from "
        f"`{run.base_sha}` after {rounds} fix {'round' if rounds == 1 else 'rounds'}.",
        "",
        "## Scope",
        "",
        f"Work item `{spec.work_item_id}` in `{spec.repo_id}`, against `{run.base_branch}`.",
        "",
        "## Verification",
        "",
        f"- {tier1_head}, run in a sandboxed depth-1 checkout of `{head}`.",
        f"- Tier 3 cross-vendor review ({run.verifier_vendor}): "
        f"{verifier_result.verdict} at `{head}`, {len(verifier_result.findings)} findings.",
        *findings,
    ]
    return _title(spec), "\n".join(lines) + "\n"


def run_work_item(
    spec_path: Path,
    *,
    hstack_home: Path | None = None,
    store: RunStore | None = None,
    builder_driver: BuilderDriver | None = None,
    verifier_driver: VerifierDriver | None = None,
    run_id: str | None = None,
) -> RunRecord:
    home = (hstack_home or default_hstack_home()).expanduser().resolve()
    runs = store or JsonRunStore(home)
    spec, repo = load_spec_and_repo(spec_path, home)
    builder, verifier = _drivers(repo, builder_driver, verifier_driver)
    new_id = check_run_id(run_id or uuid.uuid4().hex)
    cp_mirror, base_sha = fetch_base_sha(repo, spec.base_branch, hstack_home=home)
    now = utc_now()
    record = RunRecord(
        run_id=new_id,
        work_item_id=spec.work_item_id,
        repo_id=spec.repo_id,
        spec_path=str(spec.spec_path.resolve()),
        spec_sha256=spec.spec_sha256,
        base_branch=spec.base_branch,
        base_sha=base_sha,
        branch_name=f"hstack/{spec.work_item_id}-{new_id[:8]}",
        clone_path=str(home / "work" / new_id),
        head_sha=None,
        builder_vendor=repo.drivers.builder_vendor,
        verifier_vendor=repo.drivers.verifier_vendor,
        state=RunState.INTAKE,
        block_reason=None,
        pending_action=None,
        fix_rounds_used=0,
        override_sha=None,
        pr_number=None,
        pr_url=None,
        created_at=now,
        updated_at=now,
    )
    runs.create_run(record)
    ctx = _Run(runs, spec, repo, home, cp_mirror, builder, verifier, record)
    while (step := _STEPS.get(ctx.record.state)) is not None:
        ctx.record = step(ctx)
    return ctx.record


def publish_verified_run(
    run_id: str,
    expected_sha: str,
    *,
    hstack_home: Path | None = None,
    store: RunStore | None = None,
    gh_bin: str = "gh",
) -> PublishResult:
    home = (hstack_home or default_hstack_home()).expanduser().resolve()
    runs = store or JsonRunStore(home)
    run = runs.get_run(run_id)
    check_publishable(run, expected_sha)
    repo = resolve_repo_config(run.repo_id, home)
    title, body = runs.load_pr_draft(run_id)
    try:
        result = publish_run(
            run, repo, cp_mirror_path(run.repo_id, home), expected_sha, title, body, gh_bin=gh_bin
        )
    except SafeOutputError as exc:
        runs.record_event(
            run_id,
            "safe_output_failed",
            head_sha=expected_sha,
            detail={"error": redact_secrets(str(exc))},
        )
        raise
    runs.record_event(
        run_id,
        "safe_output_done",
        head_sha=result.head_sha,
        detail={
            "pr_number": result.pr_number,
            "pr_url": result.pr_url,
            "branch_name": result.branch_name,
        },
    )
    _transition(
        runs,
        replace(run, pr_number=result.pr_number, pr_url=result.pr_url),
        RunState.PR_OPENED,
        detail={"pr_number": result.pr_number, "pr_url": result.pr_url},
    )
    return result


@dataclass(slots=True)
class _Run:
    store: RunStore
    spec: WorkItemSpec
    repo: RepoConfig
    home: Path
    cp_mirror: Path
    builder: BuilderDriver
    verifier: VerifierDriver
    record: RunRecord
    deps_dir: Path | None = None
    feedback: str | None = None
    tier1_summary: str = ""


def _transition(
    store: RunStore,
    run: RunRecord,
    to_state: RunState,
    *,
    reason: str | None = None,
    detail: Mapping[str, object] | None = None,
) -> RunRecord:
    if not can_transition(run.state, to_state):
        raise EngineError(f"run {run.run_id}: illegal transition {run.state} -> {to_state}")
    moved = replace(run, state=to_state, block_reason=reason, updated_at=utc_now())
    store.update_run(moved)
    event_detail = dict(detail or {})
    if reason:
        event_detail["reason"] = reason
    store.record_event(
        run.run_id,
        "transition",
        head_sha=moved.head_sha,
        from_state=run.state,
        to_state=to_state,
        detail=event_detail,
    )
    return moved


def _drivers(
    repo: RepoConfig, builder: BuilderDriver | None, verifier: VerifierDriver | None
) -> tuple[BuilderDriver, VerifierDriver]:
    config = repo.drivers
    try:
        default_builder = make_builder_driver(
            config.builder_driver, toolchain_path=repo.toolchain_path
        )
        default_verifier = make_verifier_driver(
            config.verifier_driver, toolchain_path=repo.toolchain_path
        )
    except DriverError as exc:
        raise EngineError(str(exc)) from exc
    chosen_builder = builder or default_builder
    chosen_verifier = verifier or default_verifier
    for role, driver, name, vendor in (
        ("builder", chosen_builder, config.builder_driver, config.builder_vendor),
        ("verifier", chosen_verifier, config.verifier_driver, config.verifier_vendor),
    ):
        if (driver.driver_name, driver.vendor) != (name, vendor):
            raise EngineError(
                f"{role} driver is {driver.driver_name} ({driver.vendor}) but the repo config "
                f"names {name} ({vendor})"
            )
    return chosen_builder, chosen_verifier


def _begin(ctx: _Run) -> RunRecord:
    return _transition(ctx.store, ctx.record, RunState.BASELINE_CHECKING)


def _check_baseline(ctx: _Run) -> RunRecord:
    run, repo = ctx.record, ctx.repo
    try:
        ctx.deps_dir = ensure_base_deps_cache(
            ctx.cp_mirror,
            run.base_sha,
            repo.setup,
            repo.toolchain_path,
            timeout_s=repo.budgets.max_worker_timeout_s,
        )
    except (CloneError, OSError) as exc:
        failure = redact_secrets(str(exc))
        _gate_event(ctx, "baseline_setup", run.base_sha, False, failure)
        return _transition(
            ctx.store, run, RunState.BLOCKED_BASELINE, reason=f"[setup] failed on base: {failure}"
        )
    tier1 = _tier1(ctx, run.base_sha)
    _gate_event(ctx, "baseline_tier1", run.base_sha, tier1.passed, tier1.summary)
    if not tier1.passed:
        return _transition(
            ctx.store, run, RunState.BLOCKED_BASELINE, reason=f"Tier 1 is red on {run.base_sha}"
        )
    create_worker_clone(
        ctx.cp_mirror,
        run.base_sha,
        Path(run.clone_path),
        run.branch_name,
        toolchain_path=repo.toolchain_path,
    )
    return _transition(ctx.store, run, RunState.EXECUTING)


def _build(ctx: _Run) -> RunRecord:
    run, repo, drivers = ctx.record, ctx.repo, ctx.repo.drivers
    started = utc_now()
    result = ctx.builder.run_builder(
        BuilderRequest(
            brief=build_builder_brief(ctx.spec, feedback=ctx.feedback),
            cwd=Path(run.clone_path),
            model=drivers.builder_model,
            effort=drivers.builder_effort,
            max_turns=repo.budgets.max_builder_turns,
            max_budget_usd=repo.budgets.max_builder_budget_usd,
            timeout_s=repo.budgets.max_worker_timeout_s,
            artifact_dir=_artifact_dir(ctx, "builder"),
        )
    )
    detail = {"status": result.status, "denials": list(result.denials)}
    stop = _builder_stop(result)
    head_sha: str | None = None
    try:
        if stop is None:
            head_sha = commit_worker_changes(
                Path(run.clone_path),
                ctx.cp_mirror,
                run.base_sha,
                run.branch_name,
                f"{_title(ctx.spec)}\n\nhStack run {run.run_id}, work item "
                f"{ctx.spec.work_item_id}, round {run.fix_rounds_used + 1}.",
                toolchain_path=repo.toolchain_path,
            )
    finally:
        _record_attempt(ctx, "builder", head_sha, None, result, started)
    if stop is not None:
        return _transition(
            ctx.store, run, stop, reason=f"builder {result.status}: {result.reason}", detail=detail
        )
    if head_sha is None:
        first = run.fix_rounds_used == 0
        return _transition(
            ctx.store,
            run,
            RunState.FAILED_WORKER if first else RunState.BLOCKED_CIRCUIT_BREAKER,
            reason="builder left no diff" if first else "fix round produced no new commit",
            detail=detail,
        )
    return _transition(
        ctx.store, replace(run, head_sha=head_sha), RunState.DIFF_GATE, detail=detail
    )


def _builder_stop(result: BuilderResult) -> RunState | None:
    if result.quota_exhausted or result.status == "blocked":
        return RunState.BLOCKED_BUILDER_QUOTA
    if result.budget_exceeded or result.status == "timeout":
        return RunState.BLOCKED_CIRCUIT_BREAKER
    return None if result.status == "done" else RunState.FAILED_WORKER


def _gate_diff(ctx: _Run) -> RunRecord:
    run, repo = ctx.record, ctx.repo
    head = _require_head(run)
    gate = run_diff_gate(
        ctx.cp_mirror,
        run.base_sha,
        head,
        repo.verification,
        repo.setup,
        ctx.spec.allowed_protected_paths,
    )
    violations = [asdict(violation) for violation in gate.violations]
    ctx.store.record_event(
        run.run_id,
        "gate_result",
        head_sha=head,
        detail={
            "gate": "diff_gate",
            "passed": gate.passed,
            "changed_files": list(gate.changed_files),
            "violations": violations,
        },
    )
    if not gate.passed:
        listed = "; ".join(f"{v.rule} {v.path or '(diff)'}: {v.detail}" for v in gate.violations)
        return _transition(ctx.store, run, RunState.BLOCKED_DIFF_GATE, reason=listed)
    return _transition(ctx.store, run, RunState.TIER1_CHECKING)


def _check_head(ctx: _Run) -> RunRecord:
    head = _require_head(ctx.record)
    tier1 = _tier1(ctx, head)
    _gate_event(ctx, "head_tier1", head, tier1.passed, tier1.summary)
    if tier1.passed:
        ctx.tier1_summary = tier1.summary
        return _transition(ctx.store, ctx.record, RunState.TIER3_REVIEWING)
    return _fix_round(
        ctx, f"Tier 1 failed on `{head}`.\n\n{_fenced(tier1.summary, 'text')}", "Tier 1 is red"
    )


def _review(ctx: _Run) -> RunRecord:
    run, repo, drivers = ctx.record, ctx.repo, ctx.repo.drivers
    head = _require_head(run)
    diff = diff_commits(ctx.cp_mirror, run.base_sha, head, toolchain_path=repo.toolchain_path)
    started = utc_now()
    result = ctx.verifier.run_verifier(
        VerifierRequest(
            brief=build_verifier_brief(ctx.spec, diff, ctx.tier1_summary, head),
            cwd=Path(run.clone_path),
            model=drivers.verifier_model,
            effort=drivers.verifier_effort,
            timeout_s=repo.budgets.max_worker_timeout_s,
            artifact_dir=_artifact_dir(ctx, "verifier"),
        )
    )
    blocking = any(finding.severity == "blocking" for finding in result.findings)
    if result.status == "done" and result.verdict == "PASS" and blocking:
        result = replace(
            result,
            status="failed",
            verdict=None,
            reason="verifier returned PASS alongside a blocking finding",
        )
    verdict = result.verdict if result.status == "done" else None
    reason = redact_secrets(result.reason)
    _record_attempt(ctx, "verifier", head, verdict, result, started)
    ctx.store.record_event(
        run.run_id,
        "gate_result",
        head_sha=head,
        detail={
            "gate": "tier3",
            "passed": verdict == "PASS",
            "status": result.status,
            "verdict": verdict,
            "reason": reason,
            "denials": list(result.denials),
            "findings": [
                asdict(
                    replace(
                        finding,
                        path=redact_secrets(finding.path),
                        message=redact_secrets(finding.message),
                    )
                )
                for finding in result.findings
            ],
        },
    )
    if verdict is None:
        return _transition(
            ctx.store,
            run,
            RunState.BLOCKED_VERIFIER_UNAVAILABLE,
            reason=f"verifier {result.status}: {reason}",
        )
    if verdict == "FAIL":
        listed = "\n".join(_finding_line(finding) for finding in result.findings)
        feedback = (
            f"The cross-vendor review returned FAIL on `{head}`.\n\n{listed or result.reason}"
        )
        return _fix_round(ctx, feedback, "Tier 3 review is FAIL")
    title, body = build_pr_draft(ctx.spec, run, ctx.tier1_summary, result)
    ctx.store.save_pr_draft(run.run_id, title, body)
    return _transition(ctx.store, run, RunState.VERIFIED, detail={"verdict": verdict})


def _fix_round(ctx: _Run, feedback: str, failure: str) -> RunRecord:
    run, limit = ctx.record, ctx.repo.budgets.max_fix_rounds
    if run.fix_rounds_used >= limit:
        return _transition(
            ctx.store,
            run,
            RunState.BLOCKED_CIRCUIT_BREAKER,
            reason=f"{failure} after {run.fix_rounds_used} of {limit} fix rounds",
        )
    ctx.feedback = feedback
    rounds = run.fix_rounds_used + 1
    return _transition(
        ctx.store,
        replace(run, fix_rounds_used=rounds),
        RunState.EXECUTING,
        detail={"fix_round": rounds, "failure": failure},
    )


_STEPS: Mapping[RunState, Callable[[_Run], RunRecord]] = MappingProxyType(
    {
        RunState.INTAKE: _begin,
        RunState.BASELINE_CHECKING: _check_baseline,
        RunState.EXECUTING: _build,
        RunState.DIFF_GATE: _gate_diff,
        RunState.TIER1_CHECKING: _check_head,
        RunState.TIER3_REVIEWING: _review,
    }
)


def _tier1(ctx: _Run, sha: str) -> Tier1Result:
    repo = ctx.repo
    with tempfile.TemporaryDirectory(prefix="hstack-tier1-") as scratch:
        checkout = create_tier1_checkout(
            ctx.cp_mirror,
            sha,
            Path(scratch) / "checkout",
            ctx.deps_dir,
            repo.setup.lockfiles,
            toolchain_path=repo.toolchain_path,
        )
        return run_tier1(
            checkout, repo.verification, repo.toolchain_path, repo.budgets.max_worker_timeout_s
        )


def _gate_event(ctx: _Run, gate: str, sha: str, passed: bool, summary: str) -> None:
    ctx.store.record_event(
        ctx.record.run_id,
        "gate_result",
        head_sha=sha,
        detail={"gate": gate, "passed": passed, "summary": summary},
    )


def _artifact_dir(ctx: _Run, role: AttemptRole) -> Path:
    done = sum(attempt.role == role for attempt in ctx.store.get_attempts(ctx.record.run_id))
    return ctx.home / "runs" / ctx.record.run_id / "attempts" / f"{role}-{done + 1}"


def _record_attempt(
    ctx: _Run,
    role: AttemptRole,
    head_sha: str | None,
    verdict: VerdictValue | None,
    result: BuilderResult | VerifierResult,
    started_at: str,
) -> None:
    drivers = ctx.repo.drivers
    builder = role == "builder"
    driver = drivers.builder_driver if builder else drivers.verifier_driver
    ctx.store.record_attempt(
        AttemptRecord(
            attempt_id=0,
            run_id=ctx.record.run_id,
            role=role,
            driver=driver,
            vendor=DRIVER_VENDOR[driver],
            model=drivers.builder_model if builder else drivers.verifier_model,
            effort=drivers.builder_effort if builder else drivers.verifier_effort,
            head_sha=head_sha,
            status=result.status,
            verdict=verdict,
            cost_usd=result.cost_usd if isinstance(result, BuilderResult) else None,
            duration_s=result.duration_s,
            artifact_dir=str(result.artifact_dir),
            started_at=started_at,
            finished_at=utc_now(),
        )
    )


def _require_head(run: RunRecord) -> str:
    if run.head_sha is None:
        raise EngineError(f"run {run.run_id} has no head_sha in {run.state}")
    return run.head_sha


def _why(body: str) -> list[str]:
    paragraph: list[str] = []
    for line in (line.rstrip() for line in body.strip().splitlines()):
        if line and not line.startswith("#"):
            paragraph.append(line)
        elif paragraph:
            break
    return paragraph[:_WHY_MAX_LINES] or ["See the work item spec."]


def _finding_line(finding: VerifierFinding) -> str:
    path = _one_line(finding.path)
    where = path if finding.line is None else f"{path}:{finding.line}"
    return f"  - [{_one_line(finding.severity)}] `{where}` {_one_line(finding.message)}"


def _clean(text: str) -> str:
    lines = redact_secrets(text.replace("\x00", "")).splitlines()
    return "\n".join(line for line in lines if not _CO_AUTHORED.match(line))


def _one_line(text: str) -> str:
    return " ".join(_clean(text).split())


def _title(spec: WorkItemSpec) -> str:
    return _one_line(spec.title) or spec.work_item_id


def _fenced(text: str, language: str) -> str:
    longest = max((len(run) for run in _BACKTICKS.findall(text)), default=0)
    fence = "`" * max(3, longest + 1)
    return f"{fence}{language}\n{text}\n{fence}"
