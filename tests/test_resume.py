import contextlib
import json
import os
import shutil
import signal
import subprocess
import sys
import time
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any

import pytest
from rig import (
    PR_URL,
    Rig,
    StubBuilder,
    StubVerifier,
    edit,
    make_rig,
    review,
    write_stub,
)

from factory import engine
from factory.cli import main
from factory.drivers import BuilderRequest
from factory.engine import (
    merge_verified_run,
    publish_verified_run,
    resume_run,
    run_work_item,
)
from factory.safe_output import SafeOutputError, SafeOutputUnknownError
from factory.store import RepoLockedError
from factory.types import BuilderResult, MergeResult, RunRecord, RunState

S = RunState
GOOD = ("src/app.txt", "hello world\n")
BAD = ("src/app.txt", "hello BROKEN world\n")
PARTIAL = "src/app.txt.tmp.4242"
GROUPS = [{"name": "Gemini Models", "buckets": [{"id": "g", "remaining_fraction": 0.5}]}]
USAGE = json.dumps({"command": {"data": {"groups": GROUPS}}})
LAUNCH = """
import os, sys
from pathlib import Path
from factory import sandbox as sandbox_module
from factory.cli import main
root, sandbox, *argv = sys.argv[1:]
Path(root, "cp.pid").write_text(str(os.getpid()))
sandbox_module.SANDBOX_EXEC = sandbox
sys.exit(main(argv))
"""


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    return make_rig(tmp_path, monkeypatch)


@pytest.fixture
def orphans() -> Iterator[list[int]]:
    pids: list[int] = []
    yield pids
    for pid in pids:
        with contextlib.suppress(OSError):
            os.killpg(pid, signal.SIGKILL)


def run(
    rig: Rig, builder: StubBuilder, verifier: StubVerifier | None = None, **kwargs: Any
) -> RunRecord:
    return run_work_item(
        rig.spec(),
        hstack_home=rig.home,
        builder_driver=builder,
        verifier_driver=verifier or StubVerifier([]),
        **kwargs,
    )


def verified(rig: Rig) -> RunRecord:
    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    assert record.state is S.VERIFIED
    return record


def opened(rig: Rig) -> RunRecord:
    record = verified(rig)
    publish_verified_run(record.run_id, str(record.head_sha), hstack_home=rig.home)
    return rig.store.get_run(record.run_id)


def unavailable(rig: Rig) -> RunRecord:
    record = run(rig, StubBuilder([edit(GOOD)]), StubVerifier([review(None, status="failed")]))
    assert record.state is S.BLOCKED_VERIFIER_UNAVAILABLE
    return record


def resume(rig: Rig, run_id: str, builder: StubBuilder | None = None, **kwargs: Any) -> RunRecord:
    return resume_run(
        run_id,
        hstack_home=rig.home,
        builder_driver=builder or StubBuilder([]),
        verifier_driver=StubVerifier([review()]),
        **kwargs,
    )


def kinds(rig: Rig, run_id: str) -> list[tuple[str, object]]:
    events: list[dict[str, Any]] = list(rig.store.get_events(run_id))
    return [(e["kind"], e["detail"].get("action") or e["to_state"]) for e in events]


def pushes(rig: Rig) -> list[str]:
    return [args for _, args in rig.forge.git_calls() if " push " in f" {args} "]


def control_plane(rig: Rig, *argv: str) -> subprocess.Popen[bytes]:
    scratch = rig.tmp / "cp-tmp"
    scratch.mkdir(exist_ok=True)
    token = rig.tmp / "cp-home" / ".gemini" / "antigravity-cli" / "antigravity-oauth-token"
    token.parent.mkdir(parents=True, exist_ok=True)
    token.write_text("{}", encoding="utf-8")
    return subprocess.Popen(
        [
            sys.executable,
            "-I",
            "-c",
            LAUNCH,
            str(rig.forge.root),
            str(rig.tmp / "sandbox-exec"),
            "--home",
            str(rig.home),
            *argv,
        ],
        env={**os.environ, "TMPDIR": str(scratch), "HOME": str(rig.tmp / "cp-home")},
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )


def killed(proc: subprocess.Popen[bytes]) -> None:
    out, err = proc.communicate(timeout=60)
    assert proc.returncode == -signal.SIGKILL, (proc.returncode, out, err)


def kill(proc: subprocess.Popen[bytes]) -> None:
    os.kill(proc.pid, signal.SIGKILL)
    killed(proc)


def wait_for(ready: Callable[[], object], proc: subprocess.Popen[bytes] | None = None) -> None:
    # A control plane ends by its own limits, which are far below 900 s.
    limit_s = 60 if proc is None else 900
    deadline = time.monotonic() + limit_s
    while not ready():
        if proc is not None and proc.poll() is not None:
            out, err = proc.communicate()
            raise AssertionError(f"control plane exited {proc.returncode}: {out!r} {err!r}")
        assert time.monotonic() < deadline, f"still not ready after {limit_s} s"
        time.sleep(0.02)


def ps(pid: int, field: str) -> str:
    return subprocess.run(
        ["ps", "-o", f"{field}=", "-p", str(pid)], capture_output=True, text=True, check=False
    ).stdout.strip()


def alive(pid: int) -> bool:
    return ps(pid, "stat")[:1] not in ("", "Z")


def sleeper(rig: Rig, name: str, before: str = "", work: str = "sleep 300; exit 0") -> None:
    folder = rig.tmp / "sleepers"
    folder.mkdir(exist_ok=True)
    (folder / name).symlink_to("/bin/sh")
    body = f"{before}\nexec '{folder / name}' -c '{work}'\n"
    write_stub(rig.forge.toolchain / name, body)


def orphan(record: Path, orphans: list[int], proc: subprocess.Popen[bytes]) -> int:
    child = json.loads(record.read_text())
    pid: int = child["pid"]
    orphans.append(pid)
    # The record comes before the CLI runs. Until then the pid is a shell, which nothing reaps.
    wait_for(lambda: Path(ps(pid, "comm")).name == child["cli"], proc)
    return pid


def test_a_control_plane_killed_mid_build_resumes_on_a_clean_clone(
    rig: Rig, orphans: list[int]
) -> None:
    sleeper(rig, "claude", f"echo partial > {PARTIAL}")
    proc = control_plane(rig, "run", str(rig.spec()))
    child = rig.home / "runs"
    wait_for(
        lambda: list(child.glob("*/attempts/builder-1/claude.child"))
        and list(rig.home.glob(f"work/*/{PARTIAL}")),
        proc,
    )
    (record,) = child.glob("*/attempts/builder-1/claude.child")
    run_id = record.parents[2].name
    pid = orphan(record, orphans, proc)
    with pytest.raises(RepoLockedError):
        resume(rig, run_id)
    kill(proc)

    crashed = rig.store.get_run(run_id)
    assert (crashed.state, crashed.head_sha) == (S.EXECUTING, None)
    assert [a.status for a in rig.store.get_attempts(run_id)] == ["running"]
    assert alive(pid)

    clean: list[bool] = []

    def rebuild(request: BuilderRequest) -> BuilderResult:
        clean.append(not (request.cwd / PARTIAL).exists())
        return edit(GOOD)(request)

    resumed = resume(rig, run_id, StubBuilder([rebuild]))

    assert resumed.state is S.VERIFIED
    assert clean == [True]
    wait_for(lambda: not alive(pid))
    assert not record.exists()
    attempts = [(a.role, a.status) for a in rig.store.get_attempts(run_id)]
    assert attempts == [("builder", "failed"), ("builder", "done"), ("verifier", "done")]


def stopped_before_tier1(rig: Rig, monkeypatch: pytest.MonkeyPatch) -> RunRecord:
    def stop(*args: Any, **kwargs: Any) -> None:
        raise SystemExit(137)

    with monkeypatch.context() as patched, pytest.raises(SystemExit):
        patched.setattr(engine, "run_tier1", stop)
        run(rig, StubBuilder([edit(BAD)]))
    (record,) = rig.store.list_runs()
    assert (record.state, rig.tier1_shas()) == (S.TIER1_CHECKING, [])
    return record


@pytest.mark.parametrize("base", ["red", "green"])
def test_a_kill_during_the_late_base_check_resumes_at_the_base_check(
    rig: Rig, orphans: list[int], monkeypatch: pytest.MonkeyPatch, base: str
) -> None:
    hold, held = rig.tmp / "hold", rig.tmp / "held.pid"
    red = "echo base is red >&2; exit 1" if base == "red" else ":"
    check = f"""if ! grep -q world src/app.txt; then
  if [ -f '{hold}' ]; then echo $$ > '{held}.tmp'; mv '{held}.tmp' '{held}'; sleep 300; fi
  {red}
fi
"""
    rig.push_upstream("check.sh", check + (rig.upstream / "check.sh").read_text(), "slow base")
    record = stopped_before_tier1(rig, monkeypatch)
    head = str(record.head_sha)
    hold.touch()
    proc = control_plane(rig, "resume", record.run_id)
    wait_for(held.exists, proc)
    orphans.append(int(held.read_text()))
    kill(proc)
    hold.unlink()

    crashed = rig.store.get_run(record.run_id)
    assert (crashed.state, crashed.fix_rounds_used) == (S.TIER1_CHECKING, 0)
    assert rig.tier1_shas() == [head, record.base_sha]

    builder = StubBuilder([edit(GOOD)])
    resumed = resume(rig, record.run_id, builder)

    assert rig.tier1_shas()[2] == record.base_sha
    if base == "red":
        assert (resumed.state, resumed.fix_rounds_used) == (S.BLOCKED_BASELINE, 0)
        assert resumed.block_reason == f"Tier 1 is red on {record.base_sha}"
        assert builder.requests == []
        assert len(rig.tier1_shas()) == 3
    else:
        assert (resumed.state, resumed.fix_rounds_used) == (S.VERIFIED, 1)
        assert "src/app.txt is BROKEN" in builder.requests[0].brief
        assert rig.tier1_shas()[3:] == [resumed.head_sha]


def test_resume_trusts_the_base_check_an_older_version_ran_before_the_builder(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    record = stopped_before_tier1(rig, monkeypatch)
    rig.store.record_event(
        record.run_id,
        "gate_result",
        head_sha=record.base_sha,
        detail={"gate": "baseline_tier1", "passed": True, "summary": "Tier 1 PASS"},
    )

    resumed = resume(rig, record.run_id, StubBuilder([edit(GOOD)]))

    assert (resumed.state, resumed.fix_rounds_used) == (S.VERIFIED, 1)
    assert rig.tier1_shas() == [record.head_sha, resumed.head_sha]


def test_close_waits_for_a_live_engine_then_kills_the_worker_a_dead_one_left(
    rig: Rig, orphans: list[int], capsys: pytest.CaptureFixture[str]
) -> None:
    sleeper(rig, "claude", f"echo partial > {PARTIAL}")
    proc = control_plane(rig, "run", str(rig.spec()))
    wait_for(
        lambda: list(rig.home.glob("runs/*/attempts/builder-1/claude.child"))
        and list(rig.home.glob(f"work/*/{PARTIAL}")),
        proc,
    )
    (record,) = rig.home.glob("runs/*/attempts/builder-1/claude.child")
    (partial,) = rig.home.glob(f"work/*/{PARTIAL}")
    run_id = record.parents[2].name
    pid = orphan(record, orphans, proc)
    argv = ["close", run_id, "--reason", "not needed", "--home", str(rig.home)]

    assert main(argv) == 1
    assert "is locked by another run" in capsys.readouterr().err
    assert alive(pid)
    kill(proc)
    assert alive(pid)

    assert main(argv) == 0
    wait_for(lambda: not alive(pid))
    closed = rig.store.get_run(run_id)
    assert (closed.state, closed.block_reason) == (S.ABORTED, "closed by the owner: not needed")
    assert [a.status for a in rig.store.get_attempts(run_id)] == ["failed"]
    assert partial.exists()


def test_a_control_plane_killed_mid_review_reaps_agy_and_reviews_again(
    rig: Rig, orphans: list[int]
) -> None:
    blocked = unavailable(rig)
    sleeper(rig, "agy", f'[ "$1" = usage ] && {{ printf \'%s\\n\' \'{USAGE}\'; exit 0; }}')
    record = rig.home / "runs" / blocked.run_id / "attempts" / "verifier-2" / "agy.child"
    proc = control_plane(rig, "resume", blocked.run_id)
    wait_for(record.exists, proc)
    pid = orphan(record, orphans, proc)
    kill(proc)
    home = record.parent / "home"
    assert (home / ".gemini" / "antigravity-cli" / "antigravity-oauth-token").exists()

    crashed = rig.store.get_run(blocked.run_id)
    assert crashed.state is S.TIER3_REVIEWING
    assert [a.status for a in rig.store.get_attempts(blocked.run_id)][-1] == "running"

    reviewer = StubVerifier([review()])
    resumed = resume_run(blocked.run_id, hstack_home=rig.home, verifier_driver=reviewer)

    assert resumed.state is S.VERIFIED
    wait_for(lambda: not alive(pid))
    statuses = [(a.role, a.status, a.verdict) for a in rig.store.get_attempts(blocked.run_id)]
    assert statuses[1:] == [
        ("verifier", "failed", None),
        ("verifier", "failed", None),
        ("verifier", "done", "PASS"),
    ]
    assert "```text\nTier 1 PASS" in reviewer.requests[0].brief
    assert not home.exists()
    assert (record.parent / "brief.md").exists()


def test_close_removes_the_agy_login_that_a_killed_control_plane_left(
    rig: Rig, orphans: list[int]
) -> None:
    blocked = unavailable(rig)
    usage = f"[ \"$1\" = usage ] && {{ printf '%s\\n' '{USAGE}'; exit 0; }}"
    login = '"$HOME/.gemini/antigravity-cli"'
    renew = f"while :; do mkdir -p {login}; echo {{}} > {login}/antigravity-oauth-token; done"
    sleeper(rig, "agy", usage, renew)
    record = rig.home / "runs" / blocked.run_id / "attempts" / "verifier-2" / "agy.child"
    proc = control_plane(rig, "resume", blocked.run_id)
    wait_for(record.exists, proc)
    pid = orphan(record, orphans, proc)
    kill(proc)
    assert (record.parent / "home").exists()

    argv = ["close", blocked.run_id, "--reason", "not needed", "--home", str(rig.home)]
    assert main(argv) == 0

    wait_for(lambda: not alive(pid))
    assert not (record.parent / "home").exists()
    assert (record.parent / "brief.md").exists()


def test_a_kill_between_push_and_pr_create_resumes_without_a_second_push(rig: Rig) -> None:
    record = verified(rig)
    head = str(record.head_sha)
    flag = rig.forge.root / "kill-after-push"
    flag.write_text("")
    killed(control_plane(rig, "publish", record.run_id, "--sha", head))
    flag.unlink()

    crashed = rig.store.get_run(record.run_id)
    assert (crashed.state, crashed.pending_action) == (S.VERIFIED, "push")
    assert rig.origin_branches()[record.branch_name] == head
    assert rig.forge.prs() == []

    resumed = resume(rig, record.run_id)

    assert (resumed.state, resumed.pending_action, resumed.pr_number) == (S.PR_OPENED, None, 42)
    assert len(pushes(rig)) == 1
    assert [pr["number"] for pr in rig.forge.prs()] == [42]
    assert kinds(rig, record.run_id)[-5:] == [
        ("safe_output_intent", "push"),
        ("safe_output_done", "push"),
        ("safe_output_intent", "pr_create"),
        ("safe_output_done", "pr_create"),
        ("transition", "PR_OPENED"),
    ]


@pytest.mark.parametrize("when", ["before", "after"])
def test_a_kill_around_pr_create_never_opens_a_second_pr(rig: Rig, when: str) -> None:
    record = verified(rig)
    head = str(record.head_sha)
    rig.forge.plan(pr_create={"kill": when})
    killed(control_plane(rig, "publish", record.run_id, "--sha", head))
    rig.forge.plan(pr_create={})

    crashed = rig.store.get_run(record.run_id)
    assert (crashed.state, crashed.pending_action) == (S.VERIFIED, "pr_create")
    assert len(rig.forge.prs()) == (1 if when == "after" else 0)

    resumed = resume(rig, record.run_id)

    assert (resumed.state, resumed.pending_action) == (S.PR_OPENED, None)
    assert (resumed.pr_number, resumed.pr_url) == (42, PR_URL)
    assert [pr["number"] for pr in rig.forge.prs()] == [42]
    assert rig.forge.gh_verbs().count("pr create") == (1 if when == "after" else 2)
    assert len(pushes(rig)) == 1
    done = [e for e in rig.store.get_events(record.run_id) if e["kind"] == "safe_output_done"]
    detail: Any = done[-1]["detail"]
    assert detail.get("reconciled", False) is (when == "after")


@pytest.mark.parametrize("when", ["before", "after"])
def test_a_kill_around_pr_merge_resumes_to_one_merge(rig: Rig, when: str) -> None:
    record = opened(rig)
    head = str(record.head_sha)
    rig.forge.plan(pr_merge={"kill": when})
    killed(control_plane(rig, "merge", record.run_id, "--sha", head))
    rig.forge.plan(pr_merge={})

    crashed = rig.store.get_run(record.run_id)
    assert (crashed.state, crashed.pending_action) == (S.PR_OPENED, "pr_merge")

    resumed = resume(rig, record.run_id)

    if when == "after":
        assert (resumed.state, resumed.pending_action) == (S.MERGED, None)
    else:
        assert (resumed.state, resumed.pending_action) == (S.PR_OPENED, None)
        merged = merge_verified_run(record.run_id, head, hstack_home=rig.home)
        assert merged == MergeResult(42, PR_URL, head, record.branch_name)
        assert rig.store.get_run(record.run_id).state is S.MERGED
    assert rig.forge.gh_verbs().count("pr merge") == (1 if when == "after" else 2)
    assert rig.forge.prs()[0]["state"] == "MERGED"


def test_pre_exec_error_clears_pending_action_while_unknown_write_keeps_it(rig: Rig) -> None:
    record = verified(rig)
    head = str(record.head_sha)
    with pytest.raises(SafeOutputError) as pre_exec:
        publish_verified_run(record.run_id, head, hstack_home=rig.home, gh_bin="gh-does-not-exist")
    assert not isinstance(pre_exec.value, SafeOutputUnknownError)
    assert rig.store.get_run(record.run_id).pending_action is None

    rig.forge.plan(pr_create={"stderr": "502 bad gateway", "exit": 1})
    with pytest.raises(SafeOutputUnknownError):
        publish_verified_run(record.run_id, head, hstack_home=rig.home)
    after_unknown = rig.store.get_run(record.run_id)
    assert (after_unknown.state, after_unknown.pending_action) == (S.VERIFIED, "pr_create")
    events = [e["kind"] for e in rig.store.get_events(record.run_id)]
    assert "safe_output_failed" in events

    rig.forge.plan(pr_create={})
    resumed = resume(rig, record.run_id)
    assert (resumed.state, resumed.pending_action, resumed.pr_number) == (S.PR_OPENED, None, 42)


def test_pre_exec_missing_gh_during_open_and_merge_clears_intent(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    record = verified(rig)
    head = str(record.head_sha)
    real_which = shutil.which
    gh_lookups = 0

    def fail_on(target: int) -> Callable[..., str | None]:
        def which(cmd: str, *args: Any, **kwargs: Any) -> str | None:
            nonlocal gh_lookups
            if cmd == "gh":
                gh_lookups += 1
                if gh_lookups == target:
                    return None
            return real_which(cmd, *args, **kwargs)

        return which

    monkeypatch.setattr(shutil, "which", fail_on(2))
    with pytest.raises(SafeOutputError, match="not found on PATH"):
        publish_verified_run(record.run_id, head, hstack_home=rig.home)
    assert gh_lookups == 2
    assert rig.store.get_run(record.run_id).pending_action is None
    events = [e["kind"] for e in rig.store.get_events(record.run_id)]
    assert "safe_output_failed" in events

    monkeypatch.setattr(shutil, "which", real_which)
    publish_verified_run(record.run_id, head, hstack_home=rig.home)
    assert rig.store.get_run(record.run_id).state is S.PR_OPENED

    gh_lookups = 0
    monkeypatch.setattr(shutil, "which", fail_on(4))
    with pytest.raises(SafeOutputError, match="not found on PATH"):
        merge_verified_run(record.run_id, head, hstack_home=rig.home)
    assert gh_lookups == 4
    after = rig.store.get_run(record.run_id)
    assert (after.state, after.pending_action) == (S.PR_OPENED, None)
