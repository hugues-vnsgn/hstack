import re
from collections.abc import Mapping
from dataclasses import dataclass, field
from enum import StrEnum
from pathlib import Path
from types import MappingProxyType
from typing import Literal, get_args

Vendor = Literal["anthropic", "google"]
DriverName = Literal["claude", "agy"]
EffortLevel = Literal["low", "medium", "high", "xhigh"]
AttemptRole = Literal["builder", "verifier"]
AttemptStatus = Literal["running", "done", "blocked", "denied", "failed", "timeout"]
VerdictValue = Literal["PASS", "FAIL"]
UNCHECKED_CONCERNS = ("secrets", "permissions", "money", "personal-data", "other")
ReviewKind = Literal["cross-vendor", "same-vendor"]
HoldoutOutcome = Literal["pass", "fail", "shadowed"]
HoldoutColor = Literal["red", "green"]
PendingAction = Literal["push", "pr_create", "pr_merge"]
PrState = Literal["OPEN", "CLOSED", "MERGED"]
SandboxAllow = Literal[
    "localhost",
    "tmpdir_unix_sockets",
    "private_tmp_write",
    "bin_ps_no_sandbox",
    "sqlite_jdbc_native_lib",
    "sysv_ipc",
]
EventKind = Literal[
    "transition",
    "gate_result",
    "override",
    "safe_output_intent",
    "safe_output_done",
    "safe_output_failed",
]

DRIVER_VENDORS: Mapping[DriverName, frozenset[Vendor]] = MappingProxyType(
    {
        "claude": frozenset({"anthropic"}),
        "agy": frozenset({"anthropic", "google"}),
    }
)
VALID_DRIVERS: frozenset[str] = frozenset(get_args(DriverName))
VALID_EFFORTS: frozenset[str] = frozenset(get_args(EffortLevel))
VALID_SANDBOX_ALLOW: frozenset[str] = frozenset(get_args(SandboxAllow))
ACTIVITY_LIMIT = 200

GITHUB_LOGIN = re.compile(r"[A-Za-z0-9][A-Za-z0-9-]{0,38}")
_ISSUE_URL = re.compile(
    rf"https://github\.com/(?P<owner>{GITHUB_LOGIN.pattern})/"
    r"(?P<repo>[A-Za-z0-9._-]{1,100})/issues/(?P<number>[1-9][0-9]*)"
)


def github_issue_reference(url: str) -> str:
    match = _ISSUE_URL.fullmatch(url)
    repo = match["repo"] if match else ""
    if not match or ".." in repo or repo.endswith(".") or repo.lower().endswith(".git"):
        raise ValueError(f"{url!r} is not a https://github.com/<owner>/<repo>/issues/<n> URL")
    return f"{match['owner']}/{repo}#{match['number']}"


def driver_supports_vendor(driver: DriverName, target_vendor: Vendor) -> bool:
    return target_vendor in DRIVER_VENDORS[driver]


def vendor(model: str) -> Vendor:
    if any(ch.isspace() for ch in model):
        raise ValueError(f"model {model!r} must not contain whitespace")
    if model.startswith("claude-") and len(model) > len("claude-"):
        return "anthropic"
    if model.startswith("gemini-") and len(model) > len("gemini-"):
        return "google"
    raise ValueError(f"unknown model vendor for {model!r}: expected claude-* or gemini-*")


def review_kind(builder_vendor: Vendor, verifier_vendor: Vendor) -> ReviewKind:
    return "same-vendor" if builder_vendor == verifier_vendor else "cross-vendor"


class RunState(StrEnum):
    INTAKE = "INTAKE"
    BASELINE_CHECKING = "BASELINE_CHECKING"
    EXECUTING = "EXECUTING"
    DIFF_GATE = "DIFF_GATE"
    TIER1_CHECKING = "TIER1_CHECKING"
    TIER3_REVIEWING = "TIER3_REVIEWING"
    VERIFIED = "VERIFIED"
    PR_OPENED = "PR_OPENED"
    MERGED = "MERGED"
    BLOCKED_BASELINE = "BLOCKED_BASELINE"
    BLOCKED_BUILDER_QUOTA = "BLOCKED_BUILDER_QUOTA"
    BLOCKED_DIFF_GATE = "BLOCKED_DIFF_GATE"
    BLOCKED_CIRCUIT_BREAKER = "BLOCKED_CIRCUIT_BREAKER"
    BLOCKED_VERIFIER_UNAVAILABLE = "BLOCKED_VERIFIER_UNAVAILABLE"
    BLOCKED_PR_DRIFTED = "BLOCKED_PR_DRIFTED"
    FAILED_WORKER = "FAILED_WORKER"
    ABORTED = "ABORTED"


_S = RunState
VALID_TRANSITIONS: Mapping[RunState, frozenset[RunState]] = MappingProxyType(
    {
        _S.INTAKE: frozenset({_S.BASELINE_CHECKING, _S.ABORTED}),
        _S.BASELINE_CHECKING: frozenset({_S.EXECUTING, _S.BLOCKED_BASELINE, _S.ABORTED}),
        _S.EXECUTING: frozenset(
            {
                _S.DIFF_GATE,
                _S.BLOCKED_BUILDER_QUOTA,
                _S.BLOCKED_CIRCUIT_BREAKER,
                _S.FAILED_WORKER,
                _S.ABORTED,
            }
        ),
        _S.DIFF_GATE: frozenset({_S.TIER1_CHECKING, _S.BLOCKED_DIFF_GATE, _S.ABORTED}),
        _S.TIER1_CHECKING: frozenset(
            {
                _S.TIER3_REVIEWING,
                _S.EXECUTING,
                _S.BLOCKED_BASELINE,
                _S.BLOCKED_CIRCUIT_BREAKER,
                _S.ABORTED,
            }
        ),
        _S.TIER3_REVIEWING: frozenset(
            {
                _S.VERIFIED,
                _S.EXECUTING,
                _S.BLOCKED_CIRCUIT_BREAKER,
                _S.BLOCKED_VERIFIER_UNAVAILABLE,
                _S.ABORTED,
            }
        ),
        _S.VERIFIED: frozenset({_S.PR_OPENED, _S.ABORTED}),
        _S.PR_OPENED: frozenset({_S.BLOCKED_PR_DRIFTED, _S.MERGED, _S.ABORTED}),
        _S.MERGED: frozenset(),
        _S.BLOCKED_BASELINE: frozenset(),
        _S.BLOCKED_BUILDER_QUOTA: frozenset({_S.EXECUTING, _S.ABORTED}),
        _S.BLOCKED_DIFF_GATE: frozenset(),
        _S.BLOCKED_CIRCUIT_BREAKER: frozenset(),
        _S.BLOCKED_VERIFIER_UNAVAILABLE: frozenset(
            {_S.TIER3_REVIEWING, _S.VERIFIED, _S.ABORTED}
        ),
        _S.BLOCKED_PR_DRIFTED: frozenset(),
        _S.FAILED_WORKER: frozenset(),
        _S.ABORTED: frozenset(),
    }
)


def can_transition(from_state: RunState, to_state: RunState) -> bool:
    return to_state in VALID_TRANSITIONS[from_state]


@dataclass(frozen=True, slots=True)
class DriversConfig:
    builder_driver: DriverName
    builder_model: str
    builder_effort: EffortLevel
    verifier_driver: DriverName
    verifier_model: str
    verifier_effort: EffortLevel
    allow_same_vendor_verifier: bool = False
    read_only_dirs: tuple[Path, ...] = ()

    def __post_init__(self) -> None:
        if not driver_supports_vendor(self.builder_driver, vendor(self.builder_model)):
            raise ValueError(
                f"builder driver {self.builder_driver!r} cannot run model {self.builder_model!r}"
            )
        if not driver_supports_vendor(self.verifier_driver, vendor(self.verifier_model)):
            raise ValueError(
                f"verifier driver {self.verifier_driver!r} cannot run model "
                f"{self.verifier_model!r}"
            )
        if self.review == "same-vendor" and not self.allow_same_vendor_verifier:
            raise ValueError(
                f"builder and verifier share vendor {self.builder_vendor!r}; verification must "
                "be cross-vendor unless allow_same_vendor_verifier = true, which makes a "
                "verifier PASS advice only"
            )
        if self.read_only_dirs and "claude" not in (self.builder_driver, self.verifier_driver):
            raise ValueError("read_only_dirs needs a claude builder or verifier, not only agy")

    def read_only_dirs_for(self, driver: DriverName) -> tuple[Path, ...]:
        return self.read_only_dirs if driver == "claude" else ()

    @property
    def builder_vendor(self) -> Vendor:
        return vendor(self.builder_model)

    @property
    def verifier_vendor(self) -> Vendor:
        return vendor(self.verifier_model)

    @property
    def review(self) -> ReviewKind:
        return review_kind(self.builder_vendor, self.verifier_vendor)


@dataclass(frozen=True, slots=True)
class BudgetsConfig:
    max_fix_rounds: int
    max_builder_turns: int
    max_builder_budget_usd: float
    max_worker_timeout_s: int

    def __post_init__(self) -> None:
        values = (
            self.max_fix_rounds,
            self.max_builder_turns,
            self.max_builder_budget_usd,
            self.max_worker_timeout_s,
        )
        if any(isinstance(value, bool) for value in values):
            raise ValueError("budgets must be numbers, not bool")
        if self.max_fix_rounds < 0:
            raise ValueError("max_fix_rounds must be >= 0")
        if self.max_builder_turns <= 0:
            raise ValueError("max_builder_turns must be > 0")
        if not 0 < self.max_builder_budget_usd < float("inf"):
            raise ValueError("max_builder_budget_usd must be a finite number > 0")
        if self.max_worker_timeout_s <= 0:
            raise ValueError("max_worker_timeout_s must be > 0")


@dataclass(frozen=True, slots=True)
class SetupConfig:
    deps_cache_dir: Path
    lockfiles: tuple[str, ...]
    install_commands: tuple[tuple[str, ...], ...]
    cache_dirs: tuple[str, ...] = ()
    env: tuple[tuple[str, str], ...] = ()


@dataclass(frozen=True, slots=True)
class VerificationConfig:
    tier1_commands: tuple[tuple[str, ...], ...]
    protected_paths: tuple[str, ...]
    protected_existing_paths: tuple[str, ...]
    protected_package_json_keys: tuple[str, ...]
    sandbox_allow: tuple[SandboxAllow, ...]
    format_commands: tuple[tuple[str, ...], ...] = ()


@dataclass(frozen=True, slots=True)
class RepoConfig:
    repo_id: str
    repo_path: Path
    default_base_branch: str
    forge_account: str
    toolchain_path: Path
    drivers: DriversConfig
    budgets: BudgetsConfig
    setup: SetupConfig
    verification: VerificationConfig
    trusted_authors: tuple[str, ...]


@dataclass(frozen=True, slots=True)
class WorkItemSpec:
    work_item_id: str
    repo_id: str
    title: str
    base_branch: str
    allowed_protected_paths: tuple[str, ...]
    body: str
    spec_path: Path
    spec_sha256: str
    source: str | None = None
    allowed_failing_base_commands: tuple[tuple[str, ...], ...] = ()
    holdouts: tuple[str, ...] = ()

    def __post_init__(self) -> None:
        if self.source is not None:
            github_issue_reference(self.source)


@dataclass(frozen=True, slots=True)
class HoldoutSet:
    name: str
    sha256: str
    files: tuple[tuple[str, bytes], ...] = field(repr=False)
    commands: tuple[tuple[str, ...], ...] = field(repr=False)
    references: tuple[tuple[str, bytes], ...] = field(default=(), repr=False)


@dataclass(frozen=True, slots=True)
class HoldoutCheck:
    """How a holdout set ran on the base, alone and with each reference patch."""

    base: HoldoutColor
    references: tuple[tuple[str, HoldoutColor], ...]

    @property
    def passed(self) -> bool:
        colors = {color for _, color in self.references}
        return self.base == "red" and colors == {"green"}

    @property
    def lines(self) -> tuple[str, ...]:
        shown = self.references or (("reference", "none"),)
        return (f"base: {self.base}", *(f"{name}: {result}" for name, result in shown))


@dataclass(frozen=True, slots=True)
class GitHubIssue:
    number: int
    title: str
    body: str
    author_login: str
    state: str
    html_url: str
    updated_at: str
    is_pull_request: bool


@dataclass(frozen=True, slots=True)
class DiffViolation:
    path: str
    status: str
    rule: str
    detail: str


@dataclass(frozen=True, slots=True)
class DiffGateResult:
    passed: bool
    changed_files: tuple[str, ...]
    violations: tuple[DiffViolation, ...]


@dataclass(frozen=True, slots=True)
class CommandResult:
    command: tuple[str, ...]
    exit_code: int | None
    stdout: str
    stderr: str
    duration_s: float
    timed_out: bool


@dataclass(frozen=True, slots=True)
class AllowedBaseFailure:
    command: str
    output_tail: str


@dataclass(frozen=True, slots=True)
class Tier1Result:
    passed: bool
    command_results: tuple[CommandResult, ...]
    rerun_files: tuple[str, ...]
    summary: str
    allowed_failures: tuple[AllowedBaseFailure, ...] = ()
    commands: tuple[str, ...] = ()
    failed_commands: tuple[str, ...] = ()


@dataclass(frozen=True, slots=True)
class BuilderResult:
    status: AttemptStatus
    reason: str
    cost_usd: float | None
    turns: int | None
    duration_s: float
    denials: tuple[str, ...]
    session_id: str | None
    budget_exceeded: bool
    quota_exhausted: bool
    artifact_dir: Path
    login_refused: bool = False


@dataclass(frozen=True, slots=True)
class VerifierFinding:
    severity: str
    path: str
    message: str
    line: int | None = None


@dataclass(frozen=True, slots=True)
class UncheckedRule:
    rule: str
    reason: str
    concerns: str


@dataclass(frozen=True, slots=True)
class VerifierResult:
    status: AttemptStatus
    verdict: VerdictValue | None
    findings: tuple[VerifierFinding, ...]
    reason: str
    duration_s: float
    denials: tuple[str, ...]
    session_id: str | None
    artifact_dir: Path
    cost_usd: float | None = None
    login_refused: bool = False
    unchecked: tuple[UncheckedRule, ...] = ()


@dataclass(frozen=True, slots=True)
class AttemptRecord:
    attempt_id: int
    run_id: str
    role: AttemptRole
    driver: DriverName
    vendor: Vendor
    model: str
    effort: EffortLevel
    head_sha: str | None
    status: AttemptStatus
    verdict: VerdictValue | None
    cost_usd: float | None
    duration_s: float | None
    artifact_dir: str
    started_at: str
    finished_at: str | None


@dataclass(frozen=True, slots=True)
class WorkerBeat:
    pid: int
    last_activity: str | None


@dataclass(frozen=True, slots=True)
class AttemptLiveness:
    pid: int | None
    heartbeat_at: str | None
    last_activity: str | None


@dataclass(frozen=True, slots=True)
class RunRecord:
    run_id: str
    work_item_id: str
    repo_id: str
    spec_path: str
    spec_sha256: str
    base_branch: str
    base_sha: str
    branch_name: str
    clone_path: str
    head_sha: str | None
    builder_vendor: Vendor
    verifier_vendor: Vendor
    state: RunState
    block_reason: str | None
    pending_action: PendingAction | None
    fix_rounds_used: int
    override_sha: str | None
    pr_number: int | None
    pr_url: str | None
    created_at: str
    updated_at: str
    allow_same_vendor_verifier: bool = False

    @property
    def review(self) -> ReviewKind:
        return review_kind(self.builder_vendor, self.verifier_vendor)


@dataclass(frozen=True, slots=True)
class PublishResult:
    pr_number: int
    pr_url: str
    head_sha: str
    branch_name: str


@dataclass(frozen=True, slots=True)
class MergeResult:
    pr_number: int
    pr_url: str
    head_sha: str
    branch_name: str


@dataclass(frozen=True, slots=True)
class PrInfo:
    number: int
    url: str
    state: PrState
    head_ref_oid: str


@dataclass(frozen=True, slots=True)
class DoctorCheck:
    name: str
    passed: bool
    detail: str


@dataclass(frozen=True, slots=True)
class DoctorReport:
    passed: bool
    checks: tuple[DoctorCheck, ...]
