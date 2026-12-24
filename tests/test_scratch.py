import contextlib
import json
import os
import signal
import tempfile
from collections.abc import Iterator
from pathlib import Path

import pytest
from rig import GITHUB_URL, Rig, git, make_rig, write, write_stub
from test_resume import (
    USAGE,
    alive,
    control_plane,
    kill,
    killed,
    opened,
    orphan,
    resume,
    sleeper,
    unavailable,
    verified,
    wait_for,
)

from factory.cli import main
from factory.clone import ensure_cp_mirror
from factory.config import resolve_repo_config
from factory.engine import merge_verified_run
from factory.scratch import RunScratch, run_folder, run_scratch
from factory.types import RunState

S = RunState
RECORD = "temporary-folders.json"


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    made = make_rig(tmp_path, monkeypatch)
    # The killed process uses `cp-tmp`, so a resume here also proves that $TMPDIR may change.
    own = made.tmp / "own-tmp"
    own.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(own))
    (made.tmp / "held").mkdir()
    result = json.dumps({"type": "result", "subtype": "success", "session_id": "s"})
    body = f"printf 'hello world\\n' > src/app.txt\necho '{result}'\n"
    write_stub(made.forge.toolchain / "claude", body)
    return made


@pytest.fixture
def orphans() -> Iterator[list[int]]:
    pids: list[int] = []
    yield pids
    for pid in pids:
        with contextlib.suppress(OSError):
            os.killpg(pid, signal.SIGKILL)


def hanging(rig: Rig) -> tuple[str, ...]:
    """A command that writes its $TMPDIR to `held/<pid>` and hangs while `hold` exists."""
    held = rig.tmp / "held"
    script = (
        f"if [ -f '{rig.tmp / 'hold'}' ]; then echo \"$TMPDIR\" > '{held}/.'$$; "
        f"mv '{held}/.'$$ '{held}/'$$; sleep 300; fi"
    )
    return ("sh", "-c", script)


def held_pids(rig: Rig) -> set[int]:
    return {int(path.name) for path in (rig.tmp / "held").iterdir() if path.name.isdigit()}


def folders(rig: Rig) -> set[Path]:
    return set((rig.tmp / "cp-tmp").glob("*"))


def other_repo_spec(rig: Rig) -> Path:
    repos = rig.home / "repos"
    config = (repos / "widgets.toml").read_text(encoding="utf-8")
    (repos / "gadgets.toml").write_text(
        config.replace('repo_id = "widgets"', 'repo_id = "gadgets"'), encoding="utf-8"
    )
    mirror = ensure_cp_mirror(resolve_repo_config("gadgets", rig.home), hstack_home=rig.home)
    git(mirror, "config", f"url.{rig.origin}.insteadOf", GITHUB_URL)
    text = rig.spec().read_text(encoding="utf-8")
    path = rig.tmp / "specs" / "wi-2.md"
    path.write_text(
        text.replace("id: wi-1", "id: wi-2").replace("repo: widgets", "repo: gadgets"),
        encoding="utf-8",
    )
    return path


@contextlib.contextmanager
def second_run(rig: Rig, orphans: list[int]) -> Iterator[Path]:
    """Another run with the same home and $TMPDIR, held in Tier 1. Give its folder."""
    before = folders(rig)
    proc = control_plane(rig, "run", str(other_repo_spec(rig)))
    try:
        wait_for(lambda: held_pids(rig), proc)
        (pid,) = held_pids(rig)
        orphans.append(pid)
        (folder,) = folders(rig) - before
        yield folder
        assert proc.poll() is None
        assert alive(pid)
        assert len(list(folder.glob("*/checkout/src/app.txt"))) == 1
    finally:
        proc.kill()
        proc.wait()


def widgets_run(rig: Rig) -> str:
    (run_id,) = (run.run_id for run in rig.store.list_runs() if run.repo_id == "widgets")
    return run_id


def assert_nothing_of(rig: Rig, run_id: str) -> None:
    assert list((rig.tmp / "own-tmp").iterdir()) == []
    left = {path.name for path in (rig.home / "runs" / run_id).iterdir()}
    assert left.isdisjoint({RECORD, "command.child"})


def test_a_resume_after_a_kill_in_tier1_removes_only_the_folders_of_its_run(
    rig: Rig, orphans: list[int]
) -> None:
    rig.write_repo_config(tier1_commands=(hanging(rig), ("sh", "check.sh")))
    hold = rig.tmp / "hold"
    hold.touch()
    with second_run(rig, orphans) as other:
        others = held_pids(rig)
        proc = control_plane(rig, "run", str(rig.spec()))
        wait_for(lambda: held_pids(rig) - others, proc)
        (pid,) = held_pids(rig) - others
        orphans.append(pid)
        kill(proc)
        (left,) = folders(rig) - {other}
        assert alive(pid)
        tier1_tmp = (rig.tmp / "held" / str(pid)).read_text(encoding="utf-8").strip()
        assert Path(tier1_tmp).is_relative_to(left)
        assert len(tier1_tmp) <= len(str(rig.tmp / "cp-tmp" / "hstack-tier1-12345678" / "tmp"))
        hold.unlink()

        run_id = widgets_run(rig)
        assert resume(rig, run_id).state is S.VERIFIED

        assert folders(rig) == {other}
        wait_for(lambda: not alive(pid))
        assert_nothing_of(rig, run_id)


def test_a_resume_after_a_kill_in_the_review_removes_only_the_folders_of_its_run(
    rig: Rig, orphans: list[int]
) -> None:
    rig.write_repo_config(tier1_commands=(hanging(rig), ("sh", "check.sh")))
    blocked = unavailable(rig)
    (rig.tmp / "hold").touch()
    sleeper(rig, "agy", f'[ "$1" = usage ] && {{ printf \'%s\\n\' \'{USAGE}\'; exit 0; }}')
    child = rig.home / "runs" / blocked.run_id / "attempts" / "verifier-2" / "agy.child"
    with second_run(rig, orphans) as other:
        proc = control_plane(rig, "resume", blocked.run_id)
        wait_for(child.exists, proc)
        pid = orphan(child, orphans, proc)
        kill(proc)
        (left,) = folders(rig) - {other}
        assert len(list(left.glob("hstack-t3-*"))) == 1

        assert resume(rig, blocked.run_id).state is S.VERIFIED

        assert folders(rig) == {other}
        wait_for(lambda: not alive(pid))
        assert_nothing_of(rig, blocked.run_id)


@pytest.mark.parametrize("command", ["resume", "close"])
def test_a_kill_in_the_hidden_tests_leaves_no_folder_after_resume_or_close(
    rig: Rig, orphans: list[int], monkeypatch: pytest.MonkeyPatch, command: str
) -> None:
    # A holdout set must live below the home directory of each process.
    monkeypatch.setenv("HOME", str(rig.tmp))
    (rig.tmp / "cp-home").symlink_to(rig.tmp)
    hidden = "tests/hidden/probe.sh"
    holdout = rig.home / "holdouts" / "widgets" / "greeting"
    write(holdout / "files", hidden, "exit 0\n")
    (holdout / "holdout.toml").write_text(
        f"files = {json.dumps([hidden])}\ncommands = {json.dumps([list(hanging(rig))])}\n",
        encoding="utf-8",
    )
    spec = rig.spec()
    text = spec.read_text(encoding="utf-8")
    spec.write_text(text.replace("---\n", "---\nholdouts: [greeting]\n", 1), encoding="utf-8")
    foreign = rig.home / "hstack-holdout-0123abcd"
    foreign.mkdir()
    (rig.tmp / "hold").touch()
    proc = control_plane(rig, "run", str(spec))
    wait_for(lambda: held_pids(rig), proc)
    (pid,) = held_pids(rig)
    orphans.append(pid)
    kill(proc)
    (rig.tmp / "hold").unlink()
    (left,) = set(rig.home.glob("hstack-holdout-*")) - {foreign}
    tier1_tmp = (rig.tmp / "held" / str(pid)).read_text(encoding="utf-8").strip()
    assert Path(tier1_tmp) == left / "tmp"
    assert len(left.name) == len(foreign.name)

    run_id = widgets_run(rig)
    if command == "resume":
        assert resume(rig, run_id).state is S.VERIFIED
    else:
        argv = ["close", run_id, "--reason", "not needed", "--home", str(rig.home)]
        assert main(argv) == 0
        assert rig.store.get_run(run_id).state is S.ABORTED

    assert list(rig.home.glob("hstack-holdout-*")) == [foreign]
    assert folders(rig) == set()
    wait_for(lambda: not alive(pid))
    assert_nothing_of(rig, run_id)


def test_a_resume_after_a_kill_in_pr_create_removes_the_folder(rig: Rig) -> None:
    record = verified(rig)
    rig.forge.plan(pr_create={"kill": "before"})
    killed(control_plane(rig, "publish", record.run_id, "--sha", str(record.head_sha)))
    rig.forge.plan(pr_create={})
    assert len(list((rig.tmp / "cp-tmp").glob("*/hstack-pr-*"))) == 1

    assert resume(rig, record.run_id).state is S.PR_OPENED

    assert folders(rig) == set()
    assert_nothing_of(rig, record.run_id)


def test_a_second_merge_removes_the_folder_of_a_killed_one(rig: Rig) -> None:
    record = opened(rig)
    head = str(record.head_sha)
    rig.forge.plan(pr_view={"kill": "before"})
    killed(control_plane(rig, "merge", record.run_id, "--sha", head))
    rig.forge.plan(pr_view={})
    assert rig.store.get_run(record.run_id).pending_action is None
    assert len(list((rig.tmp / "cp-tmp").glob("*/hstack-gh-*"))) == 1

    merge_verified_run(record.run_id, head, hstack_home=rig.home)

    assert folders(rig) == set()
    assert_nothing_of(rig, record.run_id)


def test_a_run_has_one_folder_and_removes_it_at_its_end(rig: Rig) -> None:
    assert run_folder() is None
    with run_scratch(rig.home, "run-1"):
        folder = run_folder()
        assert folder is not None and folder.is_dir()
        assert run_folder() == folder
        with run_scratch(rig.home, "run-2"):
            assert run_folder() != folder
        assert list((rig.tmp / "own-tmp").iterdir()) == [folder]
    assert run_folder() is None
    assert_nothing_of(rig, "run-1")


def test_a_leftover_with_write_protected_folders_goes_away(tmp_path: Path) -> None:
    left = RunScratch(tmp_path, "run-1").claim(tmp_path, "hst-")
    module = left / "cache" / "module"
    module.mkdir(parents=True)
    (module / "code.go").write_text("x\n")
    module.chmod(0o500)
    module.parent.chmod(0o500)

    RunScratch(tmp_path, "run-1").discard_recorded()

    assert not left.exists()
    assert not (tmp_path / "runs" / "run-1" / RECORD).exists()


def test_a_cleanup_follows_no_link_and_ignores_a_name_that_no_run_makes(tmp_path: Path) -> None:
    kept = tmp_path / "kept"
    kept.mkdir()
    (kept / "file").write_text("x\n")
    left = RunScratch(tmp_path, "run-1").claim(tmp_path, "hst-")
    left.rmdir()
    left.symlink_to(kept)
    RunScratch(tmp_path, "run-1").discard_recorded()
    assert (kept / "file").exists()

    record = tmp_path / "runs" / "run-1" / RECORD
    for text in (json.dumps([str(kept), 7, "hst-0123abcd"]), "{broken", "7"):
        record.write_text(text)
        RunScratch(tmp_path, "run-1").discard_recorded()
        assert (kept / "file").exists()
