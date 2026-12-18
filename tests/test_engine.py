import itertools
from dataclasses import replace
from pathlib import Path
from typing import Any

import pytest
from rig import (
    PR_URL,
    TOKEN,
    BuilderAction,
    Rig,
    StubBuilder,
    StubVerifier,
    built,
    edit,
    git,
    make_rig,
    review,
    write,
)

from factory.clone import CloneError
from factory.config import load_work_item_spec
from factory.drivers import BuilderRequest, VerifierRequest
from factory.engine import (
    EngineError,
    build_builder_brief,
    build_pr_draft,
    build_verifier_brief,
    publish_verified_run,
    run_work_item,
)
from factory.safe_output import SafeOutputError
from factory.store import JsonRunStore, SqliteRunStore, StoreError, TransitionError
from factory.types import (
    AttemptStatus,
    BuilderResult,
    RunRecord,
    RunState,
    VerifierFinding,
    VerifierResult,
    can_transition,
)

S = RunState
TO_REVIEW = [
    S.INTAKE,
    S.BASELINE_CHECKING,
    S.EXECUTING,
    S.DIFF_GATE,
    S.TIER1_CHECKING,
    S.TIER3_REVIEWING,
]
GOOD = ("src/app.txt", "hello world\n")
BAD = ("src/app.txt", "hello BROKEN world\n")
HALF = ("src/app.txt", "hello half world\n")
BLOCKING = VerifierFinding("blocking", "src/app.txt", "greets only half the world", 1)


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    return make_rig(tmp_path, monkeypatch)


def run(
    rig: Rig,
    builder: StubBuilder,
    verifier: StubVerifier | None = None,
    *,
    base_branch: str | None = "main",
    title: str = "Greet the whole world",
) -> RunRecord:
    return run_work_item(
        rig.spec(base_branch=base_branch, title=title),
        hstack_home=rig.home,
        builder_driver=builder,
        verifier_driver=verifier or StubVerifier([]),
    )


def path_of(rig: Rig, run_id: str) -> list[RunState]:
    events = [event for event in rig.store.get_events(run_id) if event["kind"] == "transition"]
    states = [S(str(events[0]["from_state"]))]
    for event in events:
        assert event["from_state"] == states[-1]
        states.append(S(str(event["to_state"])))
    assert all(can_transition(a, b) for a, b in itertools.pairwise(states))
    return states


def mirror_branches(rig: Rig) -> str:
    return git(rig.mirror, "for-each-ref", "--format=%(refname)", "refs/heads/")


def events_of(rig: Rig, run_id: str, kind: str, gate: str | None = None) -> list[dict[str, Any]]:
    found = []
    for event in rig.store.get_events(run_id):
        detail = event["detail"]
        assert isinstance(detail, dict)
        if event["kind"] == kind and (gate is None or detail.get("gate") == gate):
            found.append(event)
    return found


def test_happy_path_stops_at_verified_and_publishes_on_request(rig: Rig) -> None:
    builder = StubBuilder([edit(GOOD)])
    verifier = StubVerifier([review("PASS")])
    record = run(rig, builder, verifier)

    assert record.state is S.VERIFIED
    assert path_of(rig, record.run_id) == [*TO_REVIEW, S.VERIFIED]
    assert rig.store.get_run(record.run_id) == record
    assert record.branch_name == f"hstack/wi-1-{record.run_id[:8]}"
    assert record.head_sha == git(rig.mirror, "rev-parse", f"refs/heads/{record.branch_name}")
    assert git(rig.mirror, "rev-parse", f"{record.head_sha}^") == record.base_sha
    commit = git(rig.mirror, "show", "-s", "--format=%an <%ae>%n%B", str(record.head_sha))
    assert commit.startswith("hStack Control Plane <hstack-control-plane@local>\nGreet the whole")
    assert "co-authored-by" not in commit.lower()
    assert rig.setup_shas() == [record.base_sha]
    assert rig.tier1_shas() == [record.base_sha, record.head_sha]
    assert rig.forge.gh_calls() == []
    assert {token for token, _ in rig.forge.git_calls()} == {"unset"}
    assert list(rig.origin_branches()) == ["main"]

    builder_attempt, verifier_attempt = rig.store.get_attempts(record.run_id)
    assert (builder_attempt.role, builder_attempt.vendor, builder_attempt.status) == (
        "builder",
        "anthropic",
        "done",
    )
    assert builder_attempt.head_sha == record.head_sha
    assert (verifier_attempt.vendor, verifier_attempt.verdict) == ("google", "PASS")
    assert verifier_attempt.head_sha == record.head_sha
    (tier3,) = events_of(rig, record.run_id, "gate_result", "tier3")
    assert tier3["head_sha"] == record.head_sha
    assert tier3["detail"] == {
        "gate": "tier3",
        "passed": True,
        "status": "done",
        "verdict": "PASS",
        "reason": "stub verifier done",
        "denials": [],
        "findings": [],
    }
    attempts_dir = rig.home / "runs" / record.run_id / "attempts"
    (build_request,) = builder.requests
    assert build_request.cwd == Path(record.clone_path) == rig.home / "work" / record.run_id
    assert build_request.artifact_dir == attempts_dir / "builder-1"
    assert "You have no shell" in build_request.brief
    (review_request,) = verifier.requests
    assert review_request.artifact_dir == attempts_dir / "verifier-1"
    assert f"# Tier-3 review of commit {record.head_sha}" in review_request.brief
    assert "+hello world" in review_request.brief
    assert "Tier 1 PASS" in review_request.brief
    assert "The greeting in src/app.txt is too short." in review_request.brief

    title, body = rig.store.load_pr_draft(record.run_id)
    assert title == "Greet the whole world"
    headings = [line for line in body.splitlines() if line.startswith("## ")]
    assert headings == ["## Why", "## What changed", "## Scope", "## Verification"]
    assert len(body.splitlines()) <= 40
    assert str(record.head_sha) in body
    assert "co-authored-by" not in body.lower()

    result = publish_verified_run(record.run_id, str(record.head_sha), hstack_home=rig.home)

    assert (result.pr_number, result.pr_url, result.head_sha) == (42, PR_URL, record.head_sha)
    opened = rig.store.get_run(record.run_id)
    assert (opened.state, opened.pr_number, opened.pr_url) == (S.PR_OPENED, 42, PR_URL)
    assert path_of(rig, record.run_id) == [*TO_REVIEW, S.VERIFIED, S.PR_OPENED]
    (done,) = events_of(rig, record.run_id, "safe_output_done")
    assert done["head_sha"] == record.head_sha
    assert done["detail"] == {"pr_number": 42, "pr_url": PR_URL, "branch_name": record.branch_name}
    assert rig.store.get_events(record.run_id).index(done) == len(
        rig.store.get_events(record.run_id)
    ) - 2
    assert rig.origin_branches()[record.branch_name] == record.head_sha
    pr_call = rig.forge.gh_calls()[-1]
    assert pr_call["body"] == body
    assert f"--title={title}" in pr_call["argv"]


def test_spec_without_base_branch_uses_the_repo_default(rig: Rig) -> None:
    release = rig.push_upstream("VERSION", "2.0\n", "cut release")
    git(rig.origin, "update-ref", "refs/heads/release", release)
    git(rig.origin, "update-ref", "refs/heads/main", f"{release}^")
    rig.write_repo_config(default_base="release")
    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review()]), base_branch=None)
    assert (record.base_branch, record.base_sha) == ("release", release)
    assert record.state is S.VERIFIED


def test_red_baseline_blocks_before_the_builder_runs(rig: Rig) -> None:
    rig.push_upstream("src/app.txt", "BROKEN\n", "break main")
    builder = StubBuilder([])
    record = run(rig, builder)
    assert record.state is S.BLOCKED_BASELINE
    assert path_of(rig, record.run_id) == [S.INTAKE, S.BASELINE_CHECKING, S.BLOCKED_BASELINE]
    assert record.block_reason == f"Tier 1 is red on {record.base_sha}"
    assert builder.requests == []
    assert rig.tier1_shas() == [record.base_sha]
    assert not Path(record.clone_path).exists()


def test_failed_setup_on_base_blocks_the_baseline(rig: Rig) -> None:
    (rig.forge.toolchain / "sh").write_text("#!/bin/sh\nexit 7\n", encoding="utf-8")
    (rig.forge.toolchain / "sh").chmod(0o755)
    builder = StubBuilder([])
    record = run(rig, builder)
    assert record.state is S.BLOCKED_BASELINE
    assert record.block_reason is not None
    assert record.block_reason.startswith("[setup] failed on base")
    assert builder.requests == []


@pytest.mark.parametrize(
    ("action", "attempt_status", "state"),
    [
        (edit(GOOD, status="blocked", quota_exhausted=True), "blocked", S.BLOCKED_BUILDER_QUOTA),
        (
            edit(GOOD, ("src/app.txt.tmp.4242", "partial"), status="failed", budget_exceeded=True),
            "failed",
            S.BLOCKED_CIRCUIT_BREAKER,
        ),
        (edit(GOOD, status="timeout"), "timeout", S.BLOCKED_CIRCUIT_BREAKER),
        (edit(GOOD, status="failed"), "failed", S.FAILED_WORKER),
        (edit(GOOD, status="denied"), "denied", S.FAILED_WORKER),
    ],
)
def test_builder_stops_are_never_committed(
    rig: Rig, action: BuilderAction, attempt_status: AttemptStatus, state: RunState
) -> None:
    record = run(rig, StubBuilder([action]))
    assert record.state is state
    assert record.head_sha is None
    assert path_of(rig, record.run_id) == [*TO_REVIEW[:3], state]
    assert mirror_branches(rig) == ""
    assert git(Path(record.clone_path), "rev-parse", "HEAD") == record.base_sha
    assert rig.tier1_shas() == [record.base_sha]
    (attempt,) = rig.store.get_attempts(record.run_id)
    assert attempt.status == attempt_status
    assert attempt.head_sha is None


@pytest.mark.parametrize("action", [edit(), edit(("src/app.txt", "hello\n"))])
def test_builder_without_a_diff_is_a_failed_worker(rig: Rig, action: BuilderAction) -> None:
    record = run(rig, StubBuilder([action]))
    assert record.state is S.FAILED_WORKER
    assert record.block_reason == "builder left no diff"
    assert mirror_branches(rig) == ""
    (attempt,) = rig.store.get_attempts(record.run_id)
    assert (attempt.status, attempt.head_sha) == ("done", None)


def test_builder_attempt_is_recorded_when_the_commit_fails(rig: Rig) -> None:
    def wander(request: BuilderRequest) -> BuilderResult:
        git(request.cwd, "checkout", "-q", "-b", "elsewhere")
        write(request.cwd, *GOOD)
        return built(request)

    with pytest.raises(CloneError, match="is not on branch"):
        run(rig, StubBuilder([wander]))
    (record,) = rig.store.list_runs()
    assert record.state is S.EXECUTING
    (attempt,) = rig.store.get_attempts(record.run_id)
    assert (attempt.role, attempt.status, attempt.head_sha) == ("builder", "done", None)
    assert mirror_branches(rig) == ""


def test_logged_denials_still_commit_and_verify(rig: Rig) -> None:
    denials = ("Bash", "Write(.git/config)")
    record = run(rig, StubBuilder([edit(GOOD, denials=denials)]), StubVerifier([review()]))
    assert record.state is S.VERIFIED
    events = rig.store.get_events(record.run_id)
    into_gate = next(event for event in events if event["to_state"] == "DIFF_GATE")
    assert into_gate["detail"] == {"status": "done", "denials": list(denials)}
    assert into_gate["head_sha"] == record.head_sha


@pytest.mark.parametrize(
    ("change", "rule"),
    [
        (("package-lock.json", '{"lockfileVersion": 3, "evil": 1}\n'), "lockfile"),
        (("config/settings.yml", "level: 9\n"), "protected_path"),
        (("tests/existing.test.txt", "weakened\n"), "protected_existing_path"),
        (("tests/existing.test.txt", None), "protected_existing_path"),
        (
            ("package.json", '{"name": "widgets", "scripts": {"test": "true"}}\n'),
            "protected_package_json_key",
        ),
    ],
)
def test_diff_gate_blocks_before_tier1_touches_head(
    rig: Rig, change: tuple[str, str | None], rule: str
) -> None:
    verifier = StubVerifier([])
    record = run(rig, StubBuilder([edit(GOOD, change)]), verifier)
    assert record.state is S.BLOCKED_DIFF_GATE
    assert path_of(rig, record.run_id) == [*TO_REVIEW[:4], S.BLOCKED_DIFF_GATE]
    assert rig.tier1_shas() == [record.base_sha]
    assert verifier.requests == []
    gate = next(
        event["detail"]
        for event in rig.store.get_events(record.run_id)
        if event["kind"] == "gate_result" and event["head_sha"] == record.head_sha
    )
    assert isinstance(gate, dict)
    assert gate["passed"] is False
    assert rule in {violation["rule"] for violation in gate["violations"]}
    assert record.block_reason is not None
    assert rule in record.block_reason


def test_new_test_files_pass_the_diff_gate(rig: Rig) -> None:
    action = edit(GOOD, ("tests/greeting.test.txt", "new\n"))
    record = run(rig, StubBuilder([action]), StubVerifier([review()]))
    assert record.state is S.VERIFIED


def test_red_tier1_gets_a_fix_round_with_feedback(rig: Rig) -> None:
    builder = StubBuilder([edit(BAD), edit(GOOD)])
    record = run(rig, builder, StubVerifier([review()]))
    assert record.state is S.VERIFIED
    assert record.fix_rounds_used == 1
    assert path_of(rig, record.run_id) == [
        *TO_REVIEW[:5],
        S.EXECUTING,
        S.DIFF_GATE,
        S.TIER1_CHECKING,
        S.TIER3_REVIEWING,
        S.VERIFIED,
    ]
    first, second = builder.requests
    assert "## Fix round" not in first.brief
    assert "src/app.txt is BROKEN" in second.brief
    assert second.artifact_dir.name == "builder-2"
    first_head = git(rig.mirror, "rev-parse", f"{record.head_sha}^")
    assert rig.tier1_shas() == [record.base_sha, first_head, record.head_sha]
    builds = [a.head_sha for a in rig.store.get_attempts(record.run_id) if a.role == "builder"]
    assert builds == [first_head, record.head_sha]
    assert rig.setup_shas() == [record.base_sha]
    _, body = rig.store.load_pr_draft(record.run_id)
    assert "after 1 fix round." in body


@pytest.mark.parametrize("kind", [JsonRunStore, SqliteRunStore])
def test_a_fix_round_run_verifies_and_publishes_on_either_store(
    rig: Rig, kind: type[JsonRunStore | SqliteRunStore]
) -> None:
    store = kind(rig.home)
    record = run_work_item(
        rig.spec(base_branch="main", title="Greet the whole world"),
        hstack_home=rig.home,
        store=store,
        builder_driver=StubBuilder([edit(BAD), edit(GOOD)]),
        verifier_driver=StubVerifier([review("PASS")]),
    )
    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 1)
    assert store.get_run(record.run_id) == record
    states = [*TO_REVIEW[:5], S.EXECUTING, S.DIFF_GATE, S.TIER1_CHECKING, S.TIER3_REVIEWING]
    moves = [(e["from_state"], e["to_state"]) for e in store.get_events(record.run_id)]
    assert [move for move in moves if move != (None, None)] == list(
        itertools.pairwise([*states, S.VERIFIED])
    )
    assert store.has_passing_verdict(record.run_id, str(record.head_sha))
    assert (rig.home / "ledger.db").exists() is (kind is SqliteRunStore)
    assert any(rig.home.glob("runs/*/status.json")) is (kind is JsonRunStore)

    result = publish_verified_run(
        record.run_id, str(record.head_sha), hstack_home=rig.home, store=store
    )
    opened = store.get_run(record.run_id)
    assert (opened.state, opened.pr_number, opened.pr_url) == (S.PR_OPENED, 42, PR_URL)
    assert result.head_sha == opened.head_sha == record.head_sha
    last = store.get_events(record.run_id)[-1]
    assert (last["kind"], last["from_state"], last["to_state"]) == (
        "transition",
        "VERIFIED",
        "PR_OPENED",
    )


@pytest.mark.parametrize("kind", [JsonRunStore, SqliteRunStore])
def test_a_run_another_writer_moved_mid_review_is_not_overwritten(
    rig: Rig, kind: type[JsonRunStore | SqliteRunStore]
) -> None:
    store = kind(rig.home)

    def stop_then_pass(request: VerifierRequest) -> VerifierResult:
        (running,) = store.list_runs()
        store.transition_run(
            running.run_id, S.BLOCKED_VERIFIER_UNAVAILABLE, block_reason="owner stop"
        )
        return review("PASS")(request)

    with pytest.raises(TransitionError, match="not TIER3_REVIEWING"):
        run_work_item(
            rig.spec(base_branch="main", title="Greet the whole world"),
            hstack_home=rig.home,
            store=store,
            builder_driver=StubBuilder([edit(GOOD)]),
            verifier_driver=StubVerifier([stop_then_pass]),
        )
    (stopped,) = store.list_runs()
    assert (stopped.state, stopped.block_reason) == (S.BLOCKED_VERIFIER_UNAVAILABLE, "owner stop")


def test_red_tier1_through_every_fix_round_trips_the_breaker(rig: Rig) -> None:
    builder = StubBuilder(
        [edit(BAD), edit(("src/app.txt", "BROKEN again\n")), edit(("src/app.txt", "BROKEN 3\n"))]
    )
    verifier = StubVerifier([])
    record = run(rig, builder, verifier)
    assert record.state is S.BLOCKED_CIRCUIT_BREAKER
    assert record.fix_rounds_used == 2
    assert record.block_reason == "Tier 1 is red after 2 of 2 fix rounds"
    assert len(builder.requests) == 3
    assert verifier.requests == []


def test_fix_round_without_a_new_commit_trips_the_breaker(rig: Rig) -> None:
    builder = StubBuilder([edit(BAD), edit()])
    record = run(rig, builder)
    assert record.state is S.BLOCKED_CIRCUIT_BREAKER
    assert record.fix_rounds_used == 1
    assert record.block_reason == "fix round produced no new commit"
    assert path_of(rig, record.run_id)[-2:] == [S.EXECUTING, S.BLOCKED_CIRCUIT_BREAKER]
    assert [a.head_sha for a in rig.store.get_attempts(record.run_id)] == [record.head_sha, None]


def test_review_fail_gets_a_fix_round_with_the_findings(rig: Rig) -> None:
    builder = StubBuilder([edit(HALF), edit(GOOD)])
    verifier = StubVerifier([review("FAIL", BLOCKING), review("PASS")])
    record = run(rig, builder, verifier)
    assert record.state is S.VERIFIED
    assert record.fix_rounds_used == 1
    assert path_of(rig, record.run_id) == [*TO_REVIEW, *TO_REVIEW[2:], S.VERIFIED]
    assert "[blocking] `src/app.txt:1` greets only half the world" in builder.requests[1].brief
    reviews = [a for a in rig.store.get_attempts(record.run_id) if a.role == "verifier"]
    assert [a.verdict for a in reviews] == ["FAIL", "PASS"]
    assert reviews[1].head_sha == record.head_sha != reviews[0].head_sha
    failed, passed = events_of(rig, record.run_id, "gate_result", "tier3")
    assert (failed["detail"]["passed"], failed["detail"]["verdict"]) == (False, "FAIL")
    assert failed["detail"]["findings"] == [
        {"severity": "blocking", "path": "src/app.txt", "message": BLOCKING.message, "line": 1}
    ]
    assert failed["head_sha"] == reviews[0].head_sha
    assert passed["detail"]["passed"] is True
    assert verifier.requests[1].artifact_dir.name == "verifier-2"


def test_review_fail_through_every_fix_round_trips_the_breaker(rig: Rig) -> None:
    builder = StubBuilder(
        [edit(HALF), edit(("src/app.txt", "hi\n")), edit(("src/app.txt", "yo\n"))]
    )
    verifier = StubVerifier([review("FAIL", BLOCKING) for _ in range(3)])
    record = run(rig, builder, verifier)
    assert record.state is S.BLOCKED_CIRCUIT_BREAKER
    assert record.block_reason == "Tier 3 review is FAIL after 2 of 2 fix rounds"
    with pytest.raises(StoreError, match="no PR draft"):
        rig.store.load_pr_draft(record.run_id)


@pytest.mark.parametrize("status", ["blocked", "denied", "timeout", "failed"])
def test_unavailable_verifier_fails_closed(rig: Rig, status: AttemptStatus) -> None:
    verifier = StubVerifier([review("PASS", status=status)])
    record = run(rig, StubBuilder([edit(GOOD)]), verifier)
    assert record.state is S.BLOCKED_VERIFIER_UNAVAILABLE
    assert record.block_reason == f"verifier {status}: stub verifier {status}"
    (_, attempt) = rig.store.get_attempts(record.run_id)
    assert (attempt.status, attempt.verdict) == (status, None)
    with pytest.raises(StoreError, match="no PR draft"):
        rig.store.load_pr_draft(record.run_id)
    (tier3,) = events_of(rig, record.run_id, "gate_result", "tier3")
    assert (tier3["detail"]["passed"], tier3["detail"]["status"]) == (False, status)
    assert tier3["detail"]["verdict"] is None


def test_pass_with_a_blocking_finding_fails_closed(rig: Rig) -> None:
    verifier = StubVerifier([review("PASS", BLOCKING)])
    record = run(rig, StubBuilder([edit(GOOD)]), verifier)
    assert record.state is S.BLOCKED_VERIFIER_UNAVAILABLE
    assert record.block_reason == (
        "verifier failed: verifier returned PASS alongside a blocking finding"
    )
    (_, attempt) = rig.store.get_attempts(record.run_id)
    assert (attempt.status, attempt.verdict) == ("failed", None)
    (tier3,) = events_of(rig, record.run_id, "gate_result", "tier3")
    assert (tier3["detail"]["passed"], tier3["detail"]["verdict"]) == (False, None)
    with pytest.raises(StoreError, match="no PR draft"):
        rig.store.load_pr_draft(record.run_id)


def test_pass_with_only_non_blocking_findings_verifies(rig: Rig) -> None:
    nit = VerifierFinding("non-blocking", "src/app.txt", "consider a comma", 1)
    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review("PASS", nit)]))
    assert record.state is S.VERIFIED


def test_done_review_without_a_verdict_fails_closed(rig: Rig) -> None:
    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review(None)]))
    assert record.state is S.BLOCKED_VERIFIER_UNAVAILABLE


def test_publish_refuses_a_wrong_sha_and_an_unverified_run(rig: Rig) -> None:
    failed = run(rig, StubBuilder([edit()]))
    with pytest.raises(SafeOutputError, match="not VERIFIED"):
        publish_verified_run(failed.run_id, "a" * 40, hstack_home=rig.home)
    verified = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    with pytest.raises(SafeOutputError, match="does not match"):
        publish_verified_run(verified.run_id, verified.base_sha, hstack_home=rig.home)
    assert rig.forge.gh_calls() == []
    assert rig.store.get_run(verified.run_id).state is S.VERIFIED
    assert list(rig.origin_branches()) == ["main"]


def test_failed_publish_keeps_the_run_verified_and_logs_it(rig: Rig) -> None:
    verified = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    leaked = "ghp_SomeOtherLeakedToken0123456789"
    rig.forge.plan(pr_create={"stderr": f"HTTP 422 for {TOKEN} and {leaked}", "exit": 1})
    with pytest.raises(SafeOutputError, match="gh pr create failed"):
        publish_verified_run(verified.run_id, str(verified.head_sha), hstack_home=rig.home)
    assert rig.store.get_run(verified.run_id).state is S.VERIFIED
    last = rig.store.get_events(verified.run_id)[-1]
    assert (last["kind"], last["head_sha"]) == ("safe_output_failed", verified.head_sha)
    assert "HTTP 422" in str(last["detail"])
    assert TOKEN not in str(last["detail"]) and leaked not in str(last["detail"])
    assert events_of(rig, verified.run_id, "safe_output_done") == []


def test_hstack_home_expands_the_user_directory(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("HOME", str(rig.tmp))
    monkeypatch.chdir(rig.tmp)
    home = Path("~") / rig.home.name
    record = run_work_item(
        rig.spec(),
        hstack_home=home,
        builder_driver=StubBuilder([edit(GOOD)]),
        verifier_driver=StubVerifier([review()]),
    )
    assert record.state is S.VERIFIED
    assert record.clone_path == str(rig.home / "work" / record.run_id)
    published = publish_verified_run(record.run_id, str(record.head_sha), hstack_home=home)
    assert published.pr_number == 42
    assert rig.store.get_run(record.run_id).state is S.PR_OPENED


def test_a_co_authored_by_title_is_stripped_from_the_commit_and_the_draft(rig: Rig) -> None:
    title = "Co-Authored-By: Mallory <mallory@evil.example>"
    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review()]), title=title)
    assert record.state is S.VERIFIED
    message = git(rig.mirror, "show", "-s", "--format=%B", str(record.head_sha))
    assert message.splitlines()[0] == "wi-1"
    assert "co-authored-by" not in message.lower()
    pr_title, body = rig.store.load_pr_draft(record.run_id)
    assert pr_title == "wi-1"
    assert "co-authored-by" not in body.lower()


def test_agy_builder_config_fails_closed_before_any_fetch(rig: Rig) -> None:
    rig.write_repo_config(
        builder_driver="agy",
        builder_model="gemini-4-neon",
        verifier_driver="claude",
        verifier_model="claude-opus-5-5",
    )
    builder = StubBuilder([], driver_name="agy", vendor="google")
    verifier = StubVerifier([], driver_name="claude", vendor="anthropic")
    with pytest.raises(EngineError, match="Phase 1 builds only with the claude driver"):
        run_work_item(
            rig.spec(), hstack_home=rig.home, builder_driver=builder, verifier_driver=verifier
        )
    assert rig.store.list_runs() == ()
    assert "refs/remotes/origin/main" not in git(rig.mirror, "for-each-ref")


def test_injected_drivers_must_match_the_repo_config(rig: Rig) -> None:
    impostor = StubVerifier([], driver_name="claude", vendor="anthropic")
    with pytest.raises(EngineError, match=r"verifier driver is claude \(anthropic\)"):
        run_work_item(
            rig.spec(),
            hstack_home=rig.home,
            builder_driver=StubBuilder([]),
            verifier_driver=impostor,
        )
    assert rig.store.list_runs() == ()


def test_unsafe_run_id_is_refused_before_anything_is_written(rig: Rig) -> None:
    with pytest.raises(StoreError, match="run id"):
        run_work_item(
            rig.spec(),
            hstack_home=rig.home,
            builder_driver=StubBuilder([]),
            verifier_driver=StubVerifier([]),
            run_id="../escape",
        )
    assert not (rig.home / "runs").exists()
    assert not (rig.home / "escape").exists()


def test_builder_brief_carries_rules_and_feedback(rig: Rig) -> None:
    spec = replace(load_work_item_spec(rig.spec()), allowed_protected_paths=("config/**",))
    first = build_builder_brief(spec)
    assert first.startswith("# Greet the whole world\n")
    assert "The greeting in src/app.txt is too short." in first
    assert "Protected paths this work item may change: `config/**`." in first
    assert "## Fix round" not in first
    again = build_builder_brief(spec, feedback="Tier 1 failed: boom")
    assert again.endswith("Tier 1 failed: boom\n")


def test_verifier_brief_fences_a_diff_that_holds_backticks(rig: Rig) -> None:
    spec = load_work_item_spec(rig.spec())
    diff = "+```python\n+print('hi')\n+```\n"
    brief = build_verifier_brief(spec, diff, "Tier 1 PASS", "c" * 40)
    assert f"````diff\n{diff.rstrip()}\n````" in brief
    assert brief.index("## Spec") < brief.index("## Tier 1 summary") < brief.index("## Diff")


def test_pr_draft_stays_within_forty_lines(rig: Rig) -> None:
    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    long_body = "## Problem\n\n" + "".join(f"Line {n} of a long problem.\n" for n in range(60))
    spec = replace(load_work_item_spec(rig.spec()), body=long_body)
    findings = tuple(VerifierFinding("non-blocking", f"f{n}.txt", "nit", n) for n in range(50))
    result = VerifierResult("done", "PASS", findings, "ok", 1.0, (), None, Path("/x"))
    _, body = build_pr_draft(spec, record, "Tier 1 PASS\n- `sh check.sh`: exit 0", result)
    assert len(body.splitlines()) <= 40
    assert "  - and 42 more" in body
    assert "Line 0 of a long problem." in body
    assert "50 findings" in body


def test_pr_draft_is_scrubbed_single_line_and_capped(rig: Rig) -> None:
    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    secret = "ghp_DraftLeak0123456789abcdefgh"
    body_text = (
        f"Use {secret} to log in.\nCo-Authored-By: Mallory <m@evil.example>\n"
        + "".join(f"Line {n} of a long problem.\n" for n in range(60))
    )
    spec = replace(
        load_work_item_spec(rig.spec()),
        title=f"  Greet the\nwhole world {secret}\n  co-authored-by: Eve <e@evil.example>  ",
        body=body_text,
    )
    findings = tuple(
        VerifierFinding(
            "non-blocking",
            f"f{n}.txt\nCo-Authored-By: Eve <e@evil.example>",
            f"leaks {secret}\nCo-Authored-By: Eve <e@evil.example>\nsecond line",
            n,
        )
        for n in range(50)
    )
    result = VerifierResult("done", "PASS", findings, "ok", 1.0, (), None, Path("/x"))
    tier1 = f"Tier 1 PASS {secret}\n- `sh check.sh`: exit 0"
    title, body = build_pr_draft(spec, record, tier1, result)

    assert title == "Greet the whole world [REDACTED]"
    lines = body.splitlines()
    assert len(lines) <= 40
    assert [line for line in lines if line.startswith("## ")] == [
        "## Why",
        "## What changed",
        "## Scope",
        "## Verification",
    ]
    verdict = f"- Tier 3 cross-vendor review (google): PASS at `{record.head_sha}`, 50 findings."
    assert verdict in lines
    assert "- Tier 1 PASS [REDACTED], run in a sandboxed depth-1 checkout" in body
    assert "  - and 42 more" in lines
    assert "Use [REDACTED] to log in." in lines
    assert secret not in body and secret not in title
    assert "co-authored-by" not in body.lower() and "co-authored-by" not in title.lower()
    assert "  - [non-blocking] `f0.txt:0` leaks [REDACTED] second line" in lines


def test_an_empty_title_after_scrubbing_falls_back_to_the_work_item(rig: Rig) -> None:
    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    spec = replace(load_work_item_spec(rig.spec()), title="Co-Authored-By: Eve <e@x>\n  \n")
    result = VerifierResult("done", "PASS", (), "ok", 1.0, (), None, Path("/x"))
    title, _ = build_pr_draft(spec, record, "Tier 1 PASS", result)
    assert title == "wi-1"


LEAKED = "ghp_EngineLeak0123456789abcdefghijklmn"


def test_pr_draft_drops_nul_bytes_so_it_always_saves(rig: Rig) -> None:
    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    spec = replace(
        load_work_item_spec(rig.spec()), title="Greet\x00 the world", body="Fix the\x00 greeting.\n"
    )
    finding = VerifierFinding("non-blocking", "src/app\x00.txt", "nit\x00 here", 1)
    result = VerifierResult("done", "PASS", (finding,), "ok", 1.0, (), None, Path("/x"))
    title, body = build_pr_draft(spec, record, "Tier 1 PASS\x00", result)
    assert "\x00" not in title + body
    rig.store.save_pr_draft(record.run_id, title, body)
    assert rig.store.load_pr_draft(record.run_id) == (title, body)


def test_setup_failure_secrets_stay_out_of_the_status_file(rig: Rig) -> None:
    noise = f"{'x' * 3000} {LEAKED} {'z' * (2000 - 20 - 1)}"
    (rig.forge.toolchain / "sh").write_text(
        f"#!/bin/sh\nprintf '%s' '{noise}'\nexit 7\n", encoding="utf-8"
    )
    (rig.forge.toolchain / "sh").chmod(0o755)
    record = run(rig, StubBuilder([]))
    assert record.state is S.BLOCKED_BASELINE
    status = (rig.home / "runs" / record.run_id / "status.json").read_text()
    assert LEAKED[-20:] not in status
    assert record.block_reason is not None
    assert LEAKED[-20:] not in record.block_reason


def test_tier3_event_secrets_stay_out_of_the_status_file(rig: Rig) -> None:
    def leaky(request: VerifierRequest) -> VerifierResult:
        request.artifact_dir.mkdir(parents=True, exist_ok=True)
        finding = VerifierFinding("non-blocking", f"src/{LEAKED}.txt", f"saw {LEAKED}", 1)
        return VerifierResult(
            "done", "PASS", (finding,), f"read {LEAKED}", 1.0, (), None, request.artifact_dir
        )

    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([leaky]))
    assert record.state is S.VERIFIED
    status = (rig.home / "runs" / record.run_id / "status.json").read_text()
    assert LEAKED not in status
    (tier3,) = events_of(rig, record.run_id, "gate_result", "tier3")
    assert tier3["detail"]["reason"] == "read [REDACTED]"
    assert tier3["detail"]["findings"] == [
        {
            "severity": "non-blocking",
            "path": "src/[REDACTED].txt",
            "message": "saw [REDACTED]",
            "line": 1,
        }
    ]


def test_an_unavailable_verifier_reason_is_scrubbed(rig: Rig) -> None:
    def leaky(request: VerifierRequest) -> VerifierResult:
        request.artifact_dir.mkdir(parents=True, exist_ok=True)
        return VerifierResult(
            "failed", None, (), f"crashed reading {LEAKED}", 1.0, (), None, request.artifact_dir
        )

    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([leaky]))
    assert record.state is S.BLOCKED_VERIFIER_UNAVAILABLE
    assert record.block_reason == "verifier failed: crashed reading [REDACTED]"
    assert LEAKED not in (rig.home / "runs" / record.run_id / "status.json").read_text()
