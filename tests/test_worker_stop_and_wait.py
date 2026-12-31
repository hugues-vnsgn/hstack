import fcntl
import importlib.util
import json
import os
import signal
import subprocess
import threading
import time
from collections.abc import Iterator, Mapping
from pathlib import Path
from typing import Any

import pytest
from worker_rig import (
    STREAM,
    WORKER,
    Run,
    WorkerRig,
    agy_result,
    alive,
    claude_result,
    ndjson,
    options,
    wait_until,
)

NO_GRACE = {"GRACE_S": 0}
SHORT_START = {"WAIT_START_S": 0.3}


@pytest.fixture
def rig(tmp_path: Path) -> Iterator[WorkerRig]:
    rig = WorkerRig(tmp_path)
    yield rig
    rig.close()


@pytest.fixture
def worker(monkeypatch: pytest.MonkeyPatch) -> Iterator[Any]:
    """worker.py in this process, which must not see the Orca that the tests may run in."""
    for name in [name for name in os.environ if name.startswith("ORCA_")]:
        monkeypatch.delenv(name)
    spec = importlib.util.spec_from_file_location("worker_in_process", WORKER)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    signals = (signal.SIGTERM, signal.SIGHUP, signal.SIGINT)
    handlers = [signal.getsignal(signum) for signum in signals]
    yield module
    for signum, handler in zip(signals, handlers, strict=True):
        signal.signal(signum, handler)


def use_env(monkeypatch: pytest.MonkeyPatch, rig: WorkerRig) -> None:
    for name, value in rig.env.items():
        monkeypatch.setenv(name, value)


def start_until_the_cli_runs(
    rig: WorkerRig, job: Mapping[str, Any], **env: str
) -> tuple[subprocess.Popen[str], str]:
    path = rig.write_job(job)
    before = len(rig.calls())
    runner = rig.start(path, env=env)
    wait_until(lambda: len(rig.calls()) > before, "the CLI starting")
    return runner, path


def start_until_the_cli_is_recorded(rig: WorkerRig) -> tuple[subprocess.Popen[str], str]:
    runner, path = start_until_the_cli_runs(rig, rig.job("antigravity"))
    wait_until((rig.out_dir / "job-1.child").exists, "the runner recording its CLI")
    return runner, path


def test_a_run_past_its_deadline_times_out_kills_its_process_group_and_keeps_its_output(
    rig: WorkerRig,
) -> None:
    rig.plan(ndjson({"partial": 1}, {"never": "printed"}), hold_last_line=True, child=30)
    done = rig.cli(rig.write_job(rig.job(timeout_s=1)), constants=NO_GRACE)
    status = rig.status()
    assert done.code == 0
    assert (status["state"], status["exit"]) == ("timeout", None)
    assert status["reason"] == "no exit within 1 s"
    assert "--permission-mode" in status["argv_flags"]
    assert (rig.out_dir / "job-1.raw.json").read_text() == ndjson({"partial": 1})
    pids = [rig.calls()[0]["pid"], rig.pid_in("child.pid")]
    wait_until(lambda: not any(map(alive, pids)), "the CLI and its child dying")


@pytest.mark.parametrize(("timeout_s", "sleep", "state"), [(0.5, 20, "timeout"), (20, 0, "done")])
def test_a_detached_descendant_that_holds_stdout_does_not_hold_the_run(
    rig: WorkerRig, timeout_s: float, sleep: float, state: str
) -> None:
    rig.plan(claude_result(), detached=20, sleep=sleep)
    started = time.monotonic()
    rig.cli(rig.write_job(rig.job(timeout_s=timeout_s)), constants=NO_GRACE)
    assert time.monotonic() - started < 10
    assert rig.status()["state"] == state
    os.kill(rig.pid_in("detached.pid"), signal.SIGKILL)


def test_a_refused_group_kill_still_ends_as_a_timeout(
    rig: WorkerRig, worker: Any, monkeypatch: pytest.MonkeyPatch
) -> None:
    def refuse(pid: int, signum: int) -> None:
        raise PermissionError(1, "Operation not permitted")

    rig.plan(claude_result(), sleep=1.2)
    use_env(monkeypatch, rig)
    monkeypatch.setattr(os, "killpg", refuse)
    monkeypatch.setattr(worker, "GRACE_S", 0)
    assert worker.main([rig.write_job(rig.job(timeout_s=0.3))]) == 0
    assert (rig.status()["state"], rig.status()["exit"]) == ("timeout", None)


@pytest.mark.parametrize(
    ("signum", "reason"),
    [
        (signal.SIGTERM, "stopped by SIGTERM"),
        (signal.SIGHUP, "stopped by SIGHUP"),
        (signal.SIGINT, "stopped by Ctrl-C (SIGINT)"),
    ],
)
def test_a_stopped_run_writes_a_failed_status_exits_128_plus_the_signal_and_kills_its_cli(
    rig: WorkerRig, signum: signal.Signals, reason: str
) -> None:
    rig.plan(claude_result(), sleep=30, child=30)
    runner, path = start_until_the_cli_runs(rig, rig.job())
    waiter = rig.start("--wait", path)
    assert rig.files() == ["job-1.child", "job-1.lock"]
    runner.send_signal(signum)
    out, err = runner.communicate(timeout=10)
    assert (runner.returncode, err) == (128 + signum, "")
    status = rig.status()
    seconds = status.pop("duration_s")
    assert status == {
        "id": "job-1",
        "harness": "claude",
        "model": "claude-sonnet-5-5",
        "effort": "low",
        "access": "read",
        "state": "failed",
        "reason": reason,
        "signal": signum.name,
        "exit": None,
    }
    line = f"job-1 failed {seconds} s {reason}\n"
    assert out == line
    assert waiter.communicate(timeout=10) == (line, "")
    assert waiter.returncode == 0
    assert rig.files() == ["job-1.status.json"]
    pids = [rig.calls()[0]["pid"], rig.pid_in("child.pid")]
    wait_until(lambda: not any(map(alive, pids)), "the CLI and its child dying")


@pytest.mark.parametrize("state", ["done", "failed"])
def test_wait_prints_the_runners_line_and_exits_0_whatever_the_state(
    rig: WorkerRig, state: str
) -> None:
    rig.plan(claude_result(is_error=state == "failed"))
    path = rig.write_job(rig.job())
    ran = rig.cli(path)
    assert ran.out.startswith(f"job-1 {state} ")
    assert rig.cli("--wait", path) == Run(0, ran.out, "")


def test_wait_outlasts_its_start_window_and_the_job_timeout_while_the_runner_lives(
    rig: WorkerRig,
) -> None:
    rig.plan(STREAM, sleep=1.5)
    runner, path = start_until_the_cli_runs(rig, rig.job("antigravity", timeout_s=0.2))
    waited = rig.cli("--wait", path, constants={**NO_GRACE, **SHORT_START})
    assert (waited.code, waited.err) == (0, "")
    assert waited.out.startswith("job-1 done ")
    assert runner.wait(timeout=5) == 0


def test_wait_may_start_before_the_runner(rig: WorkerRig) -> None:
    rig.plan(claude_result())
    path = rig.write_job(rig.job())
    waiter = rig.start("--wait", path)
    time.sleep(0.3)
    assert waiter.poll() is None
    ran = rig.cli(path)
    assert waiter.communicate(timeout=10) == (ran.out, "")
    assert waiter.returncode == 0


def test_wait_exits_1_when_no_runner_starts(rig: WorkerRig) -> None:
    waited = rig.cli("--wait", rig.write_job(rig.job()), constants=SHORT_START)
    assert (waited.code, waited.out) == (1, "")
    assert "lost runner for job-1: did not start" in waited.err


@pytest.mark.parametrize("waiting_already", [True, False])
def test_wait_on_a_killed_runner_exits_1_and_kills_the_cli_it_left_behind(
    rig: WorkerRig, waiting_already: bool
) -> None:
    rig.plan(become=rig.idle("agy", 30), child=30)
    runner, path = start_until_the_cli_is_recorded(rig)
    waiter = rig.start("--wait", path) if waiting_already else None
    time.sleep(0.3)
    pids = [rig.calls()[0]["pid"], rig.pid_in("child.pid")]
    runner.kill()
    runner.wait(timeout=5)
    assert waiting_already or all(map(alive, pids))
    waiter = waiter or rig.start("--wait", path)
    out, err = waiter.communicate(timeout=10)
    assert (waiter.returncode, out) == (1, "")
    assert "lost runner for job-1: exited without writing job-1.status.json" in err
    assert f"stopped its leftover agy (pid {pids[0]}) and its process group" in err
    wait_until(lambda: not any(map(alive, pids)), "the leftover CLI and its child dying")
    assert rig.files() == ["job-1.lock"]
    again = rig.cli("--wait", path)
    assert again.code == 1
    assert "exited without writing" in again.err
    assert "leftover" not in again.err


def lose_a_runner_and_its_cli(rig: WorkerRig) -> tuple[str, int]:
    rig.plan(become=rig.idle("agy", 30))
    runner, path = start_until_the_cli_is_recorded(rig)
    runner.kill()
    runner.wait(timeout=5)
    pid = rig.calls()[-1]["pid"]
    os.killpg(pid, signal.SIGKILL)
    wait_until(lambda: not alive(pid), "the CLI dying")
    return path, pid


def test_wait_says_so_when_the_lost_runners_cli_is_gone_too(rig: WorkerRig) -> None:
    path, pid = lose_a_runner_and_its_cli(rig)
    waited = rig.cli("--wait", path)
    assert waited.code == 1
    assert f"its agy (pid {pid}) no longer runs" in waited.err


@pytest.mark.parametrize(
    ("name", "age_s", "killed"),
    [("agy", 0, True), ("agy", 60, False), ("claude", 0, False)],
    ids=["the recorded CLI", "same name, other start time", "same start time, other name"],
)
def test_wait_never_kills_a_process_that_only_reuses_the_lost_clis_pid(
    rig: WorkerRig, name: str, age_s: float, killed: bool
) -> None:
    path, _ = lose_a_runner_and_its_cli(rig)
    record = rig.out_dir / "job-1.child"
    with subprocess.Popen(rig.idle(name, 30), start_new_session=True) as other:
        fields = {"pid": other.pid, "started": time.time() - age_s}
        record.write_text(json.dumps(json.loads(record.read_text()) | fields))
        waited = rig.cli("--wait", path)
        survived = other.poll() is None
        other.kill()
    assert waited.code == 1
    assert ("stopped its leftover agy" in waited.err) is killed
    assert survived is not killed


def test_a_job_file_written_after_a_lost_run_waits_for_a_new_runner(rig: WorkerRig) -> None:
    path, _ = lose_a_runner_and_its_cli(rig)
    later = time.time() + 5
    os.utime(path, (later, later))
    waited = rig.cli("--wait", path, constants=SHORT_START)
    assert waited.code == 1
    assert "did not start" in waited.err
    rig.plan(agy_result())
    assert rig.cli(path).code == 0
    assert rig.status()["state"] == "done"
    assert "job-1.lock" not in rig.files()


def test_a_status_file_from_an_earlier_run_never_answers_for_this_one(rig: WorkerRig) -> None:
    path = rig.write_job(rig.job())
    rig.plan(claude_result())
    rig.cli(path)
    later = time.time() + 5
    os.utime(path, (later, later))
    waited = rig.cli("--wait", path, constants=SHORT_START)
    assert (waited.code, waited.out) == (1, "")
    assert "did not start" in waited.err
    rig.plan(claude_result(), sleep=30)
    start_until_the_cli_runs(rig, rig.job())
    assert "job-1.status.json" not in rig.files()


@pytest.mark.parametrize(
    ("job", "message"),
    [
        ('{"id": ', ""),
        ("[]", "not a JSON object"),
        ({"id": ...}, "missing id"),
        ({"id": 7}, "id"),
        ({"id": "../job-1"}, "one file name"),
        ({"id": "job-1\njob-2 done"}, "one file name"),
        ({"out_dir": ...}, "missing out_dir"),
        ({"out_dir": "out"}, "absolute out_dir"),
        ({"timeout_s": 0}, "timeout_s"),
    ],
)
def test_wait_on_a_job_it_cannot_follow_exits_2(rig: WorkerRig, job: Any, message: str) -> None:
    text = job if isinstance(job, str) else rig.job(**job)
    waited = rig.cli("--wait", rig.write_job(text))
    assert (waited.code, waited.out) == (2, "")
    assert message in waited.err
    assert waited.err.count("\n") == 1


def test_wait_on_a_missing_job_file_exits_2(rig: WorkerRig) -> None:
    waited = rig.cli("--wait", str(rig.root / "gone.json"))
    assert (waited.code, waited.out) == (2, "")
    assert "gone.json" in waited.err


def test_a_second_runner_exits_2_and_leaves_the_first_one_alone(rig: WorkerRig) -> None:
    rig.plan(claude_result(), sleep=1)
    runner, path = start_until_the_cli_runs(rig, rig.job())
    second = rig.cli(path)
    assert (second.code, second.out) == (2, "")
    assert second.err.startswith("worker.py: ")
    assert runner.wait(timeout=10) == 0
    assert rig.status()["state"] == "done"
    assert len(rig.calls()) == 1


def test_a_waiter_that_holds_the_lock_for_a_moment_does_not_stop_a_starting_runner(
    rig: WorkerRig, worker: Any, monkeypatch: pytest.MonkeyPatch
) -> None:
    rig.plan(claude_result())
    path = rig.write_job(rig.job())
    use_env(monkeypatch, rig)
    rig.out_dir.mkdir()
    with (rig.out_dir / "job-1.lock").open("w") as probe:
        fcntl.flock(probe, fcntl.LOCK_EX | fcntl.LOCK_NB)
        release = threading.Timer(0.02, fcntl.flock, (probe, fcntl.LOCK_UN))
        release.start()
        assert worker.main([path]) == 0
        release.join()
    assert rig.status()["state"] == "done"


class WindowsOs:
    name = "nt"

    def __getattr__(self, attribute: str) -> Any:
        return getattr(os, attribute)


@pytest.mark.parametrize(
    ("taskkill", "falls_back"),
    [("exit 0", False), ("exit 128", True), ("exec /bin/sleep 5", True), (None, True)],
)
def test_simulated_windows_stop_runs_taskkill_on_the_tree_and_kills_the_cli_if_that_fails(
    rig: WorkerRig,
    worker: Any,
    monkeypatch: pytest.MonkeyPatch,
    taskkill: str | None,
    falls_back: bool,
) -> None:
    if taskkill:
        stub = rig.bin / "taskkill"
        stub.write_text(f"#!/bin/sh\necho \"$*\" > '{rig.root}/taskkill.txt'\n{taskkill}\n")
        stub.chmod(0o755)
    monkeypatch.setenv("PATH", str(rig.bin))
    monkeypatch.setattr(worker, "os", WindowsOs())
    monkeypatch.setattr(worker, "GRACE_S", 2)
    with subprocess.Popen(["/bin/sleep", "30"]) as process:
        worker.stop(process)
        if falls_back:
            assert process.wait(timeout=5) == -signal.SIGKILL
        else:
            assert process.poll() is None
            process.kill()
    if taskkill:
        assert (rig.root / "taskkill.txt").read_text() == f"/T /F /PID {process.pid}\n"


def test_simulated_windows_starts_the_cli_in_its_own_process_group(
    rig: WorkerRig, worker: Any, monkeypatch: pytest.MonkeyPatch
) -> None:
    started: list[dict[str, Any]] = []

    def popen(cmd: list[str], **kwargs: Any) -> None:
        started.append({"flags": options(cmd), **kwargs})
        raise OSError("no Windows here")

    monkeypatch.setattr(worker, "os", WindowsOs())
    monkeypatch.setattr(subprocess, "Popen", popen)
    assert worker.main([rig.write_job(rig.job())]) == 0
    [call] = started
    assert call["creationflags"] == 0x200
    assert "start_new_session" not in call
    assert call["env"]["HINDSIGHT_DISABLE_HOOKS"] == "1"
