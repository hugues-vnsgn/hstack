from dataclasses import FrozenInstanceError
from pathlib import Path

import pytest

from factory.types import (
    DRIVER_VENDORS,
    VALID_SANDBOX_ALLOW,
    VALID_TRANSITIONS,
    BudgetsConfig,
    DoctorCheck,
    DoctorReport,
    DriverName,
    DriversConfig,
    GitHubIssue,
    IngestResult,
    IntakeConfig,
    MergeResult,
    PrInfo,
    RepoConfig,
    RunState,
    SetupConfig,
    VerificationConfig,
    WorkItemSpec,
    can_transition,
    driver_supports_vendor,
    parse_github_issue_url,
    vendor,
)

S = RunState

RFC_EDGES = {
    (S.INTAKE, S.BASELINE_CHECKING),
    (S.BASELINE_CHECKING, S.EXECUTING),
    (S.BASELINE_CHECKING, S.BLOCKED_BASELINE),
    (S.EXECUTING, S.DIFF_GATE),
    (S.EXECUTING, S.BLOCKED_BUILDER_QUOTA),
    (S.EXECUTING, S.BLOCKED_CIRCUIT_BREAKER),
    (S.EXECUTING, S.FAILED_WORKER),
    (S.BLOCKED_BUILDER_QUOTA, S.EXECUTING),
    (S.DIFF_GATE, S.TIER1_CHECKING),
    (S.DIFF_GATE, S.BLOCKED_DIFF_GATE),
    (S.TIER1_CHECKING, S.TIER3_REVIEWING),
    (S.TIER1_CHECKING, S.EXECUTING),
    (S.TIER1_CHECKING, S.BLOCKED_CIRCUIT_BREAKER),
    (S.TIER3_REVIEWING, S.VERIFIED),
    (S.TIER3_REVIEWING, S.EXECUTING),
    (S.TIER3_REVIEWING, S.BLOCKED_CIRCUIT_BREAKER),
    (S.TIER3_REVIEWING, S.BLOCKED_VERIFIER_UNAVAILABLE),
    (S.BLOCKED_VERIFIER_UNAVAILABLE, S.TIER3_REVIEWING),
    (S.BLOCKED_VERIFIER_UNAVAILABLE, S.VERIFIED),
    (S.VERIFIED, S.PR_OPENED),
    (S.PR_OPENED, S.BLOCKED_PR_DRIFTED),
    (S.PR_OPENED, S.MERGED),
    (S.PR_OPENED, S.ABORTED),
}


def drivers(
    builder: tuple[DriverName, str] = ("claude", "claude-opus-5-5"),
    verifier: tuple[DriverName, str] = ("agy", "gemini-4-neon"),
) -> DriversConfig:
    return DriversConfig(
        builder_driver=builder[0],
        builder_model=builder[1],
        builder_effort="high",
        verifier_driver=verifier[0],
        verifier_model=verifier[1],
        verifier_effort="high",
    )


@pytest.mark.parametrize(
    ("model", "expected"),
    [
        ("claude-opus-5-5", "anthropic"),
        ("claude-haiku-5-5", "anthropic"),
        ("gemini-4-neon", "google"),
        ("gemini-4-neon-high", "google"),
    ],
)
def test_vendor_derives_from_lowercase_prefix(model: str, expected: str) -> None:
    assert vendor(model) == expected


@pytest.mark.parametrize(
    "model",
    [
        "Claude-opus-5-5",
        "CLAUDE-opus",
        "Gemini-4-neon",
        "gpt-6",
        "opus",
        "claude",
        "claude-",
        "gemini-",
        " claude-opus-5-5",
        "claude-   ",
        "claude-opus ",
        "claude-opus\t5",
        "gemini-\n",
        "",
        "anthropic/claude-opus",
    ],
)
def test_vendor_rejects_anything_else(model: str) -> None:
    with pytest.raises(ValueError):
        vendor(model)


def test_driver_vendors_mapping() -> None:
    assert dict(DRIVER_VENDORS) == {
        "claude": frozenset({"anthropic"}),
        "agy": frozenset({"anthropic", "google"}),
    }
    assert driver_supports_vendor("claude", "anthropic") is True
    assert driver_supports_vendor("claude", "google") is False
    assert driver_supports_vendor("agy", "anthropic") is True
    assert driver_supports_vendor("agy", "google") is True


def test_sandbox_allow_inventory() -> None:
    assert {
        "localhost",
        "tmpdir_unix_sockets",
        "private_tmp_write",
        "bin_ps_no_sandbox",
    } == VALID_SANDBOX_ALLOW


def test_run_state_has_exactly_the_seventeen_rfc_states() -> None:
    assert [state.value for state in RunState] == [
        "INTAKE",
        "BASELINE_CHECKING",
        "EXECUTING",
        "DIFF_GATE",
        "TIER1_CHECKING",
        "TIER3_REVIEWING",
        "VERIFIED",
        "PR_OPENED",
        "MERGED",
        "BLOCKED_BASELINE",
        "BLOCKED_BUILDER_QUOTA",
        "BLOCKED_DIFF_GATE",
        "BLOCKED_CIRCUIT_BREAKER",
        "BLOCKED_VERIFIER_UNAVAILABLE",
        "BLOCKED_PR_DRIFTED",
        "FAILED_WORKER",
        "ABORTED",
    ]
    assert RunState("VERIFIED") is RunState.VERIFIED
    assert RunState.MERGED == "MERGED"


def test_transition_table_covers_every_state() -> None:
    assert set(VALID_TRANSITIONS) == set(RunState)


def test_transition_table_is_exactly_the_rfc_graph() -> None:
    edges = {(src, dst) for src, targets in VALID_TRANSITIONS.items() for dst in targets}
    assert edges == RFC_EDGES


def test_can_transition_matches_graph_for_every_pair() -> None:
    for src in RunState:
        for dst in RunState:
            assert can_transition(src, dst) == ((src, dst) in RFC_EDGES)


@pytest.mark.parametrize(
    ("src", "dst"),
    [
        (S.EXECUTING, S.VERIFIED),
        (S.INTAKE, S.MERGED),
        (S.INTAKE, S.EXECUTING),
        (S.DIFF_GATE, S.TIER3_REVIEWING),
        (S.TIER1_CHECKING, S.VERIFIED),
        (S.VERIFIED, S.MERGED),
        (S.BLOCKED_DIFF_GATE, S.TIER1_CHECKING),
        (S.MERGED, S.PR_OPENED),
        (S.ABORTED, S.INTAKE),
        (S.VERIFIED, S.VERIFIED),
    ],
)
def test_illegal_transitions_are_rejected(src: RunState, dst: RunState) -> None:
    assert not can_transition(src, dst)


@pytest.mark.parametrize(
    "terminal",
    [
        S.MERGED,
        S.ABORTED,
        S.FAILED_WORKER,
        S.BLOCKED_BASELINE,
        S.BLOCKED_DIFF_GATE,
        S.BLOCKED_CIRCUIT_BREAKER,
        S.BLOCKED_PR_DRIFTED,
    ],
)
def test_terminal_states_have_no_exit(terminal: RunState) -> None:
    assert VALID_TRANSITIONS[terminal] == frozenset()


def test_drivers_config_accepts_cross_vendor_pair() -> None:
    config = drivers()
    assert config.builder_vendor == "anthropic"
    assert config.verifier_vendor == "google"


def test_drivers_config_accepts_reversed_cross_vendor_pair() -> None:
    config = drivers(builder=("agy", "gemini-4-neon"), verifier=("claude", "claude-opus-5-5"))
    assert (config.builder_vendor, config.verifier_vendor) == ("google", "anthropic")


@pytest.mark.parametrize(
    ("builder", "verifier", "vendors"),
    [
        (("agy", "claude-opus-5-5"), ("agy", "gemini-4-neon"), ("anthropic", "google")),
        (("agy", "gemini-4-neon"), ("agy", "claude-opus-5-5"), ("google", "anthropic")),
    ],
)
def test_drivers_config_accepts_cross_vendor_agy_pairs(
    builder: tuple[DriverName, str],
    verifier: tuple[DriverName, str],
    vendors: tuple[str, str],
) -> None:
    config = drivers(builder=builder, verifier=verifier)
    assert (config.builder_vendor, config.verifier_vendor) == vendors


@pytest.mark.parametrize(
    ("builder", "verifier"),
    [
        (("claude", "claude-opus-5-5"), ("claude", "claude-sonnet-5-5")),
        (("agy", "gemini-4-neon"), ("agy", "gemini-4-carbon")),
        (("agy", "claude-opus-5-5"), ("agy", "claude-sonnet-5-5")),
        (("claude", "claude-opus-5-5"), ("agy", "claude-sonnet-5-5")),
        (("agy", "claude-opus-5-5"), ("claude", "claude-sonnet-5-5")),
    ],
)
def test_drivers_config_rejects_same_vendor(
    builder: tuple[DriverName, str], verifier: tuple[DriverName, str]
) -> None:
    with pytest.raises(ValueError, match="cross-vendor"):
        drivers(builder=builder, verifier=verifier)


@pytest.mark.parametrize(
    ("builder", "verifier"),
    [
        (("claude", "gemini-4-neon"), ("agy", "gemini-4-carbon")),
        (("claude", "gemini-4-neon"), ("agy", "claude-opus-5-5")),
        (("agy", "gemini-4-neon"), ("claude", "gemini-4-carbon")),
        (("claude", "Claude-opus-5-5"), ("agy", "gemini-4-neon")),
    ],
)
def test_drivers_config_rejects_driver_model_mismatch(
    builder: tuple[DriverName, str], verifier: tuple[DriverName, str]
) -> None:
    with pytest.raises(ValueError):
        drivers(builder=builder, verifier=verifier)


@pytest.mark.parametrize("field", ["builder_model", "verifier_model"])
def test_drivers_config_is_frozen(field: str) -> None:
    config = drivers()
    with pytest.raises(FrozenInstanceError):
        setattr(config, field, "claude-haiku-5-5")


@pytest.mark.parametrize(
    "budgets",
    [(True, 30, 5.0, 600), (2, False, 5.0, 600), (2, 30, True, 600), (2, 30, 5.0, True)],
)
def test_budgets_config_rejects_bools(budgets: tuple[int, int, float, int]) -> None:
    with pytest.raises(ValueError, match="bool"):
        BudgetsConfig(*budgets)


def test_budgets_config_accepts_zero_fix_rounds() -> None:
    assert BudgetsConfig(0, 1, 0.5, 1).max_fix_rounds == 0


@pytest.mark.parametrize(
    ("rounds", "turns", "budget", "timeout"),
    [
        (-1, 30, 5.0, 600),
        (2, 0, 5.0, 600),
        (2, 30, 0.0, 600),
        (2, 30, -1.0, 600),
        (2, 30, float("inf"), 600),
        (2, 30, float("nan"), 600),
        (2, 30, 5.0, 0),
    ],
)
def test_budgets_config_rejects_out_of_range(
    rounds: int, turns: int, budget: float, timeout: int
) -> None:
    with pytest.raises(ValueError):
        BudgetsConfig(rounds, turns, budget, timeout)


def test_m2_result_and_doctor_types_are_frozen() -> None:
    merged = MergeResult(42, "https://github.com/acme/widgets/pull/42", "a" * 40, "hstack/wi-1")
    info = PrInfo(42, "https://github.com/acme/widgets/pull/42", "OPEN", "a" * 40)
    check = DoctorCheck("claude", True, "2.1.348")
    report = DoctorReport(True, (check,))
    assert (merged.pr_number, info.state, report.passed, report.checks) == (
        42,
        "OPEN",
        True,
        (check,),
    )
    for item, attr, value in (
        (merged, "pr_number", 99),
        (info, "state", "MERGED"),
        (check, "passed", False),
        (report, "passed", False),
    ):
        with pytest.raises(FrozenInstanceError):
            setattr(item, attr, value)


@pytest.mark.parametrize(
    ("url", "expected"),
    [
        ("https://github.com/acme/widgets/issues/1", ("acme/widgets", 1)),
        ("https://github.com/Acme-Co/my.repo_v2/issues/420", ("Acme-Co/my.repo_v2", 420)),
        ("https://github.com/a/.github/issues/9", ("a/.github", 9)),
    ],
)
def test_parse_github_issue_url_accepts_canonical_issue_urls(
    url: str, expected: tuple[str, int]
) -> None:
    assert parse_github_issue_url(url) == expected


@pytest.mark.parametrize(
    "url",
    [
        "",
        "http://github.com/acme/widgets/issues/1",
        "https://GITHUB.COM/acme/widgets/issues/1",
        "https://gitlab.com/acme/widgets/issues/1",
        "https://github.com/acme/widgets/pull/1",
        "https://github.com/acme/widgets/issues/0",
        "https://github.com/acme/widgets/issues/01",
        "https://github.com/acme/widgets/issues/-1",
        "https://github.com/acme/widgets/issues/1/",
        "https://github.com/acme/widgets/issues/1#issuecomment-2",
        "https://github.com/acme/widgets/issues/1?foo=1",
        "https://github.com/-acme/widgets/issues/1",
        "https://github.com/acme/widgets.git/issues/1",
        "https://github.com/acme/a..b/issues/1",
        "https://github.com/acme/widgets./issues/1",
        "https://user:pass@github.com/acme/widgets/issues/1",
    ],
)
def test_parse_github_issue_url_rejects_everything_else(url: str) -> None:
    assert parse_github_issue_url(url) is None


def test_ingest_types_and_work_item_source_validation() -> None:
    issue = GitHubIssue(
        number=42,
        title="Fix bug",
        body="Details",
        author_login="octo",
        state="open",
        html_url="https://github.com/acme/widgets/issues/42",
        updated_at="2026-12-20T10:00:00Z",
        is_pull_request=False,
    )
    result = IngestResult(Path("/tmp/gh-42-fix-bug.md"), "gh-42-fix-bug", "written", issue)
    intake = IntakeConfig(("octo",))
    for item, attr, value in (
        (issue, "state", "closed"),
        (result, "status", "unchanged"),
        (intake, "trusted_authors", ()),
    ):
        with pytest.raises(FrozenInstanceError):
            setattr(item, attr, value)

    spec = WorkItemSpec(
        work_item_id="gh-42-fix-bug",
        repo_id="widgets",
        title="Fix bug",
        base_branch="main",
        allowed_protected_paths=(),
        body="Details",
        spec_path=Path("/tmp/spec.md"),
        spec_sha256="a" * 64,
        source="https://github.com/acme/widgets/issues/42",
    )
    assert spec.source == "https://github.com/acme/widgets/issues/42"
    with pytest.raises(ValueError, match=r"https://github\.com/"):
        WorkItemSpec(
            work_item_id="gh-42-fix-bug",
            repo_id="widgets",
            title="Fix bug",
            base_branch="main",
            allowed_protected_paths=(),
            body="Details",
            spec_path=Path("/tmp/spec.md"),
            spec_sha256="a" * 64,
            source="https://github.com/acme/widgets/pull/42",
        )

    cfg = RepoConfig(
        repo_id="widgets",
        repo_path=Path("/repo"),
        default_base_branch="main",
        forge_account="octo",
        toolchain_path=Path("/usr/bin"),
        drivers=drivers(),
        budgets=BudgetsConfig(2, 30, 5.0, 600),
        setup=SetupConfig(Path("/deps"), (), ()),
        verification=VerificationConfig((("true",),), (), (), (), ()),
    )
    assert cfg.trusted_authors == ("octo",)
    explicit_empty = RepoConfig(
        repo_id="widgets",
        repo_path=Path("/repo"),
        default_base_branch="main",
        forge_account="octo",
        toolchain_path=Path("/usr/bin"),
        drivers=drivers(),
        budgets=BudgetsConfig(2, 30, 5.0, 600),
        setup=SetupConfig(Path("/deps"), (), ()),
        verification=VerificationConfig((("true",),), (), (), (), ()),
        intake=IntakeConfig(()),
    )
    assert explicit_empty.trusted_authors == ()
