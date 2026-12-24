import hashlib
import json
import os
import shutil
import tempfile
from collections.abc import Callable
from dataclasses import replace
from pathlib import Path

import pytest
from rig import (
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

from factory.config import ConfigError, load_holdout_set
from factory.drivers import BuilderRequest
from factory.engine import (
    EngineError,
    build_builder_brief,
    build_override_pr_draft,
    build_pr_draft,
    build_verifier_brief,
    override_verifier,
    resume_run,
    run_work_item,
)
from factory.types import (
    AllowedBaseFailure,
    BuilderResult,
    RunRecord,
    RunState,
    VerifierFinding,
    VerifierResult,
    WorkItemSpec,
)

S = RunState
GOOD = ("src/app.txt", "hello world\n")
HALF = ("src/app.txt", "hello half world\n")
SET = "shout-empty"
HIDDEN = "tests/secret_case/xq_probe.sh"
MARKER = "HOLDOUT-MARKER-7f3a"
NAME_MARKER = "xq_probe"
CHECK = f"""echo "{MARKER} running"
grep -qx "hello world" src/app.txt || {{ echo "{MARKER} wanted hello world" >&2; exit 1; }}
"""


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    made = make_rig(tmp_path, monkeypatch)
    monkeypatch.setenv("HOME", str(made.tmp))
    return made


def make_set(rig: Rig) -> Path:
    root = rig.home / "holdouts" / "widgets" / SET
    write(root / "files", HIDDEN, CHECK)
    manifest = f"files = {json.dumps([HIDDEN])}\ncommands = {json.dumps([['sh', HIDDEN]])}\n"
    (root / "holdout.toml").write_text(manifest, encoding="utf-8")
    return root


def spec_with(rig: Rig, line: str = f"holdouts: [{SET}]") -> Path:
    path = rig.spec()
    path.write_text(path.read_text().replace("---\n", f"---\n{line}\n", 1), encoding="utf-8")
    return path


def start(
    rig: Rig,
    builder: StubBuilder,
    verifier: StubVerifier | None = None,
    run_id: str | None = None,
) -> RunRecord:
    return run_work_item(
        spec_with(rig),
        hstack_home=rig.home,
        builder_driver=builder,
        verifier_driver=verifier or StubVerifier([]),
        run_id=run_id,
    )


def holdout_events(rig: Rig, run_id: str) -> list[object]:
    return [
        event["detail"]
        for event in rig.store.get_events(run_id)
        if isinstance(event["detail"], dict) and event["detail"].get("gate") == "holdout"
    ]


def leaks(rig: Rig, builder: StubBuilder, verifier: StubVerifier) -> list[str]:
    texts = {f"builder brief {i}": r.brief for i, r in enumerate(builder.requests)}
    texts |= {f"verifier brief {i}": r.brief for i, r in enumerate(verifier.requests)}
    named = [f"{where} names the set" for where, text in texts.items() if SET in text]
    holdouts = rig.home / "holdouts"
    for path in rig.home.rglob("*"):
        if path.is_file() and not path.is_symlink() and not path.is_relative_to(holdouts):
            texts[str(path)] = path.read_bytes().decode("utf-8", errors="replace")
    for run in rig.store.list_runs():
        texts[f"events {run.run_id}"] = json.dumps(rig.store.get_events(run.run_id))
        texts[f"run {run.run_id}"] = repr(run)
    return named + [where for where, text in texts.items() if MARKER in text or NAME_MARKER in text]


def test_a_passing_holdout_set_verifies_and_the_draft_names_only_set_head_and_hash(
    rig: Rig, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    scratch = tmp_path / "scratch"
    scratch.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(scratch))
    make_set(rig)
    pin = load_holdout_set(rig.home, "widgets", SET).sha256
    builder, verifier = StubBuilder([edit(GOOD)]), StubVerifier([review("PASS")])

    record = start(rig, builder, verifier)

    assert record.state is S.VERIFIED
    head = str(record.head_sha)
    assert rig.tier1_shas() == [head, head]
    assert holdout_events(rig, record.run_id) == [
        {"gate": "holdout", "set": SET, "sha256": pin, "passed": True}
    ]
    _, body = rig.store.load_pr_draft(record.run_id)
    verification = body.split("## Verification\n\n", 1)[1].splitlines()
    assert verification[1] == f"- Holdout set `{SET}` passed at `{head}` (sha256 `{pin[:12]}`)."
    assert len(verification) == 3
    assert "oldout" not in verifier.requests[0].brief
    assert not (Path(record.clone_path) / HIDDEN).exists()
    assert leaks(rig, builder, verifier) == []
    assert not [entry for entry in scratch.iterdir() if entry.name.startswith("hstack-holdout-")]


def test_a_failing_holdout_set_gets_a_fix_round_that_carries_no_holdout_content(
    rig: Rig,
) -> None:
    make_set(rig)
    builder, verifier = StubBuilder([edit(HALF), edit(GOOD)]), StubVerifier([review("PASS")])

    record = start(rig, builder, verifier)

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 1)
    first_head = git(rig.mirror, "rev-parse", f"{record.head_sha}^")
    fix_brief = builder.requests[1].brief
    assert f"A hidden behavioral test set failed on `{first_head}`." in fix_brief
    assert set(rig.tier1_shas()) == {first_head, record.head_sha}
    assert "Tier 1 PASS" not in fix_brief
    pin = load_holdout_set(rig.home, "widgets", SET).sha256
    assert holdout_events(rig, record.run_id) == [
        {"gate": "holdout", "set": SET, "sha256": pin, "passed": False},
        {"gate": "holdout", "set": SET, "sha256": pin, "passed": True},
    ]
    assert leaks(rig, builder, verifier) == []


def test_each_holdout_run_gets_a_fresh_checkout_under_the_factory_home_and_deletes_it(
    rig: Rig,
) -> None:
    root = make_set(rig)
    where = rig.tmp / "where.log"
    commands = [["sh", "-c", f"pwd -P >> {where}"], ["sh", HIDDEN]]
    (root / "holdout.toml").write_text(
        f"files = {json.dumps([HIDDEN])}\ncommands = {json.dumps(commands)}\n", encoding="utf-8"
    )

    record = start(rig, StubBuilder([edit(HALF), edit(GOOD)]), StubVerifier([review("PASS")]))

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 1)
    checkouts = [Path(line) for line in where.read_text().splitlines()]
    assert len(set(checkouts)) == 2
    for checkout in checkouts:
        assert checkout.name == "checkout"
        assert checkout.parent.parent == rig.home.resolve()
        assert checkout.parent.name.startswith("hstack-holdout-")
        assert not checkout.parent.exists()


def test_holdout_commands_get_the_setup_env_and_cached_home_dirs(rig: Rig) -> None:
    rig.write_repo_config()
    path = rig.home / "repos" / "widgets.toml"
    fill = '["sh", "-c", "mkdir -p \\"$TOOL_HOME\\" && echo cached > \\"$TOOL_HOME/marker\\""], '
    text = path.read_text(encoding="utf-8")
    text = text.replace("install_commands = [", f"install_commands = [{fill}", 1)
    text = text.replace(
        "\n[verification]\n",
        'cache_dirs = [".toolhome"]\n\n[setup.env]\nTOOL_HOME = "{home}/.toolhome"\n\n'
        "[verification]\n",
        1,
    )
    path.write_text(text, encoding="utf-8")
    root = make_set(rig)
    check = f'test "$(cat "$TOOL_HOME/marker")" = cached && sh {HIDDEN}'
    (root / "holdout.toml").write_text(
        f"files = {json.dumps([HIDDEN])}\ncommands = {json.dumps([['sh', '-c', check]])}\n",
        encoding="utf-8",
    )

    record = start(rig, StubBuilder([edit(GOOD)]), StubVerifier([review("PASS")]))

    assert record.state is S.VERIFIED, record.block_reason
    pin = load_holdout_set(rig.home, "widgets", SET).sha256
    assert holdout_events(rig, record.run_id) == [
        {"gate": "holdout", "set": SET, "sha256": pin, "passed": True}
    ]


def test_holdout_failures_count_toward_the_circuit_breaker(rig: Rig) -> None:
    make_set(rig)
    builder = StubBuilder(
        [edit(HALF), edit(("src/app.txt", "hello x world\n")), edit(("src/app.txt", "hi world\n"))]
    )

    record = start(rig, builder)

    assert record.state is S.BLOCKED_CIRCUIT_BREAKER
    assert record.block_reason == (
        f"Holdout set {SET} is red after 2 of 2 fix rounds. "
        f"The set itself can be wrong, so run `hstack check-holdout widgets {SET}`"
    )
    assert leaks(rig, builder, StubVerifier([])) == []


def test_a_fix_round_that_changes_nothing_still_tells_the_owner_which_set_is_red(rig: Rig) -> None:
    make_set(rig)
    builder = StubBuilder([edit(HALF), edit()])

    record = start(rig, builder)

    assert record.state is S.BLOCKED_CIRCUIT_BREAKER
    assert record.block_reason == (
        f"fix round produced no new commit (Holdout set {SET} is red)"
    )
    assert leaks(rig, builder, StubVerifier([])) == []


def test_a_holdout_set_edited_mid_run_fails_closed(rig: Rig) -> None:
    root = make_set(rig)

    def tamper(request: BuilderRequest) -> BuilderResult:
        (root / "files" / HIDDEN).write_text("exit 0\n", encoding="utf-8")
        return edit(HALF)(request)

    verifier = StubVerifier([review("PASS")])
    with pytest.raises(EngineError, match=f"holdout set '{SET}' changed since run"):
        start(rig, StubBuilder([tamper]), verifier, run_id="tampered")

    assert rig.store.get_run("tampered").state is S.TIER1_CHECKING
    assert verifier.requests == []
    assert holdout_events(rig, "tampered") == []


def _plant_file(request: BuilderRequest) -> BuilderResult:
    write(request.cwd, GOOD[0], GOOD[1])
    write(request.cwd, HIDDEN, "exit 0\n")
    return built(request)


def _plant_symlinked_parent(request: BuilderRequest) -> BuilderResult:
    write(request.cwd, GOOD[0], GOOD[1])
    outside = request.cwd.parent / "outside"
    outside.mkdir(exist_ok=True)
    os.symlink(outside, request.cwd / "tests" / "secret_case")
    return built(request)


def _plant_case_folded_parent(request: BuilderRequest) -> BuilderResult:
    write(request.cwd, GOOD[0], GOOD[1])
    write(request.cwd, "tests/SECRET_CASE/notes.txt", "x\n")
    return built(request)


def _plant_case_folded_leaf(request: BuilderRequest) -> BuilderResult:
    write(request.cwd, GOOD[0], GOOD[1])
    write(request.cwd, "tests/secret_case/XQ_PROBE.sh", "exit 0\n")
    return built(request)


def _plant_dangling_symlink(request: BuilderRequest) -> BuilderResult:
    write(request.cwd, GOOD[0], GOOD[1])
    (request.cwd / "tests" / "secret_case").mkdir(parents=True)
    os.symlink(request.cwd.parent / "outside" / "planted.sh", request.cwd / HIDDEN)
    return built(request)


@pytest.mark.parametrize(
    "plant",
    [
        _plant_file,
        _plant_symlinked_parent,
        _plant_case_folded_parent,
        _plant_case_folded_leaf,
        _plant_dangling_symlink,
    ],
)
def test_a_head_that_shadows_an_overlay_path_fails_closed(rig: Rig, plant: BuilderAction) -> None:
    make_set(rig)
    builder, verifier = StubBuilder([plant]), StubVerifier([review("PASS")])

    record = start(rig, builder, verifier)

    assert record.state is S.BLOCKED_CIRCUIT_BREAKER
    shadowed = f"head {record.head_sha} shadows an overlay path of holdout set {SET}"
    assert record.block_reason == shadowed
    assert verifier.requests == []
    assert rig.tier1_shas() == [record.head_sha]
    assert holdout_events(rig, record.run_id) == []
    outside = rig.home / "work" / "outside"
    assert not outside.exists() or list(outside.iterdir()) == []


def _mixed_case_folders(root: Path) -> None:
    write(root / "files", "Tests/other.sh", "x\n")
    manifest = f'files = ["{HIDDEN}", "Tests/other.sh"]\ncommands = [["sh"]]\n'
    (root / "holdout.toml").write_text(manifest, encoding="utf-8")


@pytest.mark.parametrize(
    ("mutate", "message"),
    [
        (shutil.rmtree, "cannot read"),
        (lambda root: (root / "files" / HIDDEN).unlink(), "manifest names"),
        (lambda root: write(root / "files", "tests/extra.sh", "x\n"), "manifest names"),
        (lambda root: write(root, "README.md", "x\n"), "must hold exactly"),
        (
            lambda root: (root / "holdout.toml").write_text("files = [", encoding="utf-8"),
            "invalid holdout.toml",
        ),
        (
            lambda root: (root / "holdout.toml").write_text(
                f'files = ["{HIDDEN}"]\ncommands = [["sh"]]\nextra = 1\n', encoding="utf-8"
            ),
            "unknown key",
        ),
        (
            lambda root: (root / "holdout.toml").write_text(
                f'files = ["{HIDDEN}"]\ncommands = []\n', encoding="utf-8"
            ),
            "at least one",
        ),
        (
            lambda root: (root / "holdout.toml").write_text(
                'files = ["../escape.sh"]\ncommands = [["sh"]]\n', encoding="utf-8"
            ),
            "repository-relative",
        ),
        (
            lambda root: (root / "holdout.toml").write_text(
                'files = [".git/hooks/pre-commit"]\ncommands = [["sh"]]\n', encoding="utf-8"
            ),
            "overlap",
        ),
        (
            lambda root: (root / "holdout.toml").write_text(
                f'files = ["{HIDDEN}", "{HIDDEN.upper()}"]\ncommands = [["sh"]]\n', encoding="utf-8"
            ),
            "overlap",
        ),
        (
            lambda root: (root / "holdout.toml").write_text(
                'files = [".GIT/hooks/pre-commit"]\ncommands = [["sh"]]\n', encoding="utf-8"
            ),
            "overlap",
        ),
        (_mixed_case_folders, "overlap"),
        (
            lambda root: (
                (root / "files" / HIDDEN).unlink(),
                (root / "files" / HIDDEN).symlink_to(root / "holdout.toml"),
            ),
            "not a regular file",
        ),
    ],
)
def test_a_malformed_or_missing_set_fails_before_any_worker_starts(
    rig: Rig, mutate: Callable[[Path], object], message: str
) -> None:
    root = make_set(rig)
    mutate(root)
    builder = StubBuilder([edit(GOOD)])

    with pytest.raises(ConfigError, match=message) as caught:
        start(rig, builder)

    assert f"holdout set '{SET}'" in str(caught.value)
    assert NAME_MARKER not in str(caught.value)
    assert builder.requests == []
    assert rig.store.list_runs() == ()
    assert rig.setup_shas() == [] and rig.tier1_shas() == []


@pytest.mark.parametrize(
    ("line", "message"),
    [
        ("holdouts: [Bad Name]", "lowercase slug"),
        (f"holdouts: [{SET}, {SET}]", "duplicate"),
        ("holdouts: behavior", "must be a list"),
    ],
)
def test_a_bad_holdouts_key_fails_before_any_worker_starts(
    rig: Rig, line: str, message: str
) -> None:
    make_set(rig)
    builder = StubBuilder([edit(GOOD)])
    with pytest.raises(ConfigError, match=message):
        run_work_item(
            spec_with(rig, line),
            hstack_home=rig.home,
            builder_driver=builder,
            verifier_driver=StubVerifier([]),
        )
    assert builder.requests == [] and rig.store.list_runs() == ()


def test_a_holdout_root_outside_the_home_directory_is_refused(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    make_set(rig)
    monkeypatch.setenv("HOME", str(rig.tmp / "elsewhere"))
    with pytest.raises(ConfigError, match="under the home directory"):
        load_holdout_set(rig.home, "widgets", SET)


def test_the_pin_covers_the_manifest_and_every_file(rig: Rig) -> None:
    root = make_set(rig)
    first = load_holdout_set(rig.home, "widgets", SET).sha256
    assert load_holdout_set(rig.home, "widgets", SET).sha256 == first
    manifest = (root / "holdout.toml").read_text()
    (root / "holdout.toml").write_text(manifest + "\n", encoding="utf-8")
    second = load_holdout_set(rig.home, "widgets", SET).sha256
    (root / "files" / HIDDEN).write_text(CHECK + "\n", encoding="utf-8")
    third = load_holdout_set(rig.home, "widgets", SET).sha256
    assert len({first, second, third}) == 3
    assert MARKER not in repr(load_holdout_set(rig.home, "widgets", SET))


def test_resume_keeps_the_pinned_hash(rig: Rig) -> None:
    root = make_set(rig)
    pin = load_holdout_set(rig.home, "widgets", SET).sha256
    original = (root / "files" / HIDDEN).read_bytes()
    record = start(
        rig, StubBuilder([edit(HALF), edit(GOOD, status="blocked", quota_exhausted=True)])
    )
    assert (record.state, record.fix_rounds_used) == (S.BLOCKED_BUILDER_QUOTA, 1)

    (root / "files" / HIDDEN).write_text("exit 0\n", encoding="utf-8")
    fix_builder = StubBuilder([edit(GOOD)])
    with pytest.raises(EngineError, match=f"expected {pin}"):
        resume_run(
            record.run_id,
            hstack_home=rig.home,
            builder_driver=fix_builder,
            verifier_driver=StubVerifier([]),
        )
    assert rig.store.get_run(record.run_id).state is S.TIER1_CHECKING
    assert "A hidden behavioral test set failed on `" in fix_builder.requests[0].brief

    (root / "files" / HIDDEN).write_bytes(original)
    verifier = StubVerifier([review("PASS")])
    resumed = resume_run(
        record.run_id,
        hstack_home=rig.home,
        builder_driver=StubBuilder([]),
        verifier_driver=verifier,
    )
    assert resumed.state is S.VERIFIED
    _, body = rig.store.load_pr_draft(record.run_id)
    assert f"(sha256 `{pin[:12]}`)" in body
    assert leaks(rig, fix_builder, verifier) == []


@pytest.mark.parametrize(
    "forged",
    [
        [],
        [{"head": "other", "passed": True}],
        [{"passed": False}],
        [{"sha256": "f" * 64, "passed": True}],
        [{"passed": True}, {"passed": False}],
    ],
)
def test_override_verifier_requires_a_passing_holdout_result_at_the_head(
    rig: Rig, forged: list[dict[str, object]]
) -> None:
    make_set(rig)
    pin = load_holdout_set(rig.home, "widgets", SET).sha256
    blocked = start(rig, StubBuilder([edit(GOOD)]), StubVerifier([review(None, status="blocked")]))
    assert blocked.state is S.BLOCKED_VERIFIER_UNAVAILABLE and blocked.head_sha is not None
    head = blocked.head_sha

    rig.store.create_run(replace(blocked, run_id="forged"))
    rig.store.record_event(
        "forged",
        "transition",
        from_state=S.INTAKE,
        to_state=S.BASELINE_CHECKING,
        detail={"holdouts": {SET: pin}},
    )
    for event in forged:
        detail = {"gate": "holdout", "set": SET, "sha256": event.get("sha256", pin)}
        detail["passed"] = event["passed"]
        at = head if event.get("head") is None else git(rig.mirror, "rev-parse", f"{head}^")
        rig.store.record_event("forged", "gate_result", head_sha=at, detail=detail)
    with pytest.raises(EngineError, match="no passing holdout result"):
        override_verifier("forged", head, "verifier down", hstack_home=rig.home)
    assert rig.store.get_run("forged").state is S.BLOCKED_VERIFIER_UNAVAILABLE

    overridden = override_verifier(blocked.run_id, head, "verifier down", hstack_home=rig.home)
    assert overridden.state is S.VERIFIED
    _, body = rig.store.load_pr_draft(blocked.run_id)
    assert f"- Holdout set `{SET}` passed at `{head}` (sha256 `{pin[:12]}`)." in body.splitlines()


def test_without_the_key_runs_record_no_holdout_trace(rig: Rig) -> None:
    make_set(rig)
    builder = StubBuilder([edit(GOOD)])
    record = run_work_item(
        rig.spec(),
        hstack_home=rig.home,
        builder_driver=builder,
        verifier_driver=StubVerifier([review("PASS")]),
    )
    assert record.state is S.VERIFIED
    assert rig.tier1_shas() == [record.head_sha]
    assert holdout_events(rig, record.run_id) == []
    first = rig.store.get_events(record.run_id)[0]
    assert (first["to_state"], first["detail"]) == (S.BASELINE_CHECKING, {})
    assert hashlib.sha256(builder.requests[0].brief.encode()).hexdigest() == (
        "9662d60342ae26ebb1373cc98bf00e2a9c0378fc436a04f4fb20f16571fa9e05"
    )
    _, body = rig.store.load_pr_draft(record.run_id)
    assert "oldout" not in body


def test_without_the_key_briefs_and_drafts_keep_their_pinned_bytes() -> None:
    spec = WorkItemSpec(
        work_item_id="wi-1",
        repo_id="widgets",
        title="Greet the whole world",
        base_branch="main",
        allowed_protected_paths=("config/a.yml",),
        body="\n## Problem\n\nThe greeting is too short.\n",
        spec_path=Path("/specs/wi-1.md"),
        spec_sha256="0" * 64,
    )
    run = RunRecord(
        run_id="r" * 32,
        work_item_id="wi-1",
        repo_id="widgets",
        spec_path="/specs/wi-1.md",
        spec_sha256="0" * 64,
        base_branch="main",
        base_sha="a" * 40,
        branch_name="hstack/wi-1-rrrrrrrr",
        clone_path="/w",
        head_sha="b" * 40,
        builder_vendor="anthropic",
        verifier_vendor="google",
        state=S.TIER3_REVIEWING,
        block_reason=None,
        pending_action=None,
        fix_rounds_used=1,
        override_sha=None,
        pr_number=None,
        pr_url=None,
        created_at="t",
        updated_at="t",
    )
    result = VerifierResult(
        status="done",
        verdict="PASS",
        findings=(VerifierFinding("non-blocking", "src/app.txt", "nit", 2),),
        reason="ok",
        duration_s=1.0,
        denials=(),
        session_id=None,
        artifact_dir=Path("/a"),
    )
    summary = "Tier 1 PASS\n- `sh check.sh`: exit 0 in 0.1s"
    red = (AllowedBaseFailure("npm run typecheck", "error TS2322: nope"),)
    outputs = {
        "builder": build_builder_brief(spec),
        "builder_feedback": build_builder_brief(spec, feedback="Tier 1 failed on `x`."),
        "verifier": build_verifier_brief(spec, "+hello\n", summary, "b" * 40),
        "pr_draft": "\x00".join(build_pr_draft(spec, run, summary, result)),
        "override_draft": "\x00".join(build_override_pr_draft(spec, run, summary, "verifier down")),
        "red_builder": build_builder_brief(
            spec, feedback="Tier 1 failed on `x`.", base_failures=red
        ),
        "red_verifier": build_verifier_brief(
            spec, "+hello\n", summary, "b" * 40, base_failures=red
        ),
        "red_pr_draft": "\x00".join(
            build_pr_draft(spec, run, summary, result, base_failures=red)
        ),
        "red_override_draft": "\x00".join(
            build_override_pr_draft(spec, run, summary, "verifier down", base_failures=red)
        ),
    }
    assert {k: hashlib.sha256(v.encode()).hexdigest() for k, v in outputs.items()} == {
        "builder": "c94e3e472be9f3dbfe27357e7962e168e5be906cca62a466d829aa29a177e1eb",
        "builder_feedback": "b5ecff2e60665c33985a1f0391c913109e44cf363f9f2f99aeb9c48be401cb52",
        "verifier": "86e8f770688a93d2d014d28baa633749c98f401f46ad82238ad6d61e59aa1c9b",
        "pr_draft": "5087aa80890c4db4c7c28a424f9eb32214f67794f4834047eab4a7a034195098",
        "override_draft": "0556d65205f9a660735de069382b7dd9fb1e96e22abe6f5547063b49019892cb",
        "red_builder": "4ccdb69d6e694b3f257bf5f1202bb69b86e6ceeafe86acf03664e0cb7c6a477c",
        "red_verifier": "472f22f0a635ffb655320975b16dcf6a494ba6a748d4a9242d7eb3df2c6dd616",
        "red_pr_draft": "319d26eaeba33cac5b06550aaf0e966fb029f66aef8371ea3451e16908f86d7d",
        "red_override_draft": "123a17f29965095646dd4d1e0ddfbc916259e981a0537e821f485ed0ca5e9e21",
    }
