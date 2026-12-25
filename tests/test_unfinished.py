import json
import os
import shutil
from collections.abc import Callable
from dataclasses import replace
from pathlib import Path
from typing import Any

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

from factory import engine
from factory.cli import main
from factory.drivers import BuilderRequest
from factory.engine import resume_run, run_work_item
from factory.types import BuilderResult, RunRecord, RunState

S = RunState
SECTION = "## Unfinished edits"
GOOD = ("src/app.txt", "hello world\n")
BAD = ("src/app.txt", "hello BROKEN world\n")
NEW = ("src/new.txt", "new\n")
SECRET = "ghp_Unfinished0123456789abcdef"


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    return make_rig(tmp_path, monkeypatch)


def quota(*changes: tuple[str, str | None]) -> BuilderAction:
    return edit(*changes, status="blocked", quota_exhausted=True)


def run(rig: Rig, *actions: BuilderAction, spec: Path | None = None) -> tuple[RunRecord, list[str]]:
    builder = StubBuilder(list(actions))
    record = run_work_item(
        spec or rig.spec(),
        hstack_home=rig.home,
        builder_driver=builder,
        verifier_driver=StubVerifier([review()]),
    )
    return record, [request.brief for request in builder.requests]


def resume(rig: Rig, run_id: str, *actions: BuilderAction) -> tuple[RunRecord, list[str]]:
    builder = StubBuilder(list(actions))
    record = resume_run(
        run_id,
        hstack_home=rig.home,
        builder_driver=builder,
        verifier_driver=StubVerifier([review()]),
    )
    return record, [request.brief for request in builder.requests]


def steps(rig: Rig, run_id: str) -> list[dict[str, Any]]:
    events: list[dict[str, Any]] = list(rig.store.get_events(run_id))
    return [e["detail"] for e in events if e["detail"].get("gate") == "unfinished_work"]


def passed(rig: Rig, run_id: str) -> list[bool]:
    return [step["passed"] for step in steps(rig, run_id)]


def status_line(rig: Rig, run_id: str, capsys: pytest.CaptureFixture[str]) -> list[str]:
    capsys.readouterr()
    assert main(["status", run_id, "--home", str(rig.home)]) == 0
    return [x for x in capsys.readouterr().out.splitlines() if x.startswith("unfinished")]


def seen(files: dict[str, str | None], *paths: str) -> BuilderAction:
    """Note what the builder finds, then finish without an edit."""

    def act(request: BuilderRequest) -> BuilderResult:
        for path in paths:
            found = request.cwd / path
            files[path] = found.read_text() if found.exists() else None
        files["HEAD"] = git(request.cwd, "rev-parse", "HEAD")
        return built(request)

    return act


def test_a_quota_stop_keeps_the_edits_and_they_become_the_change(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    paused, first = run(rig, quota(GOOD, NEW, ("node_modules/x.txt", "ignored\n")))
    assert paused.state is S.BLOCKED_BUILDER_QUOTA
    assert paused.head_sha is None
    assert SECTION not in first[0]
    (line,) = status_line(rig, paused.run_id, capsys)
    assert "2 files" in line
    saved = steps(rig, paused.run_id)[0]["commit"]
    assert git(rig.mirror, "rev-parse", f"{saved}^") == paused.base_sha
    assert git(rig.mirror, "for-each-ref", "--contains", saved) == ""

    files: dict[str, str | None] = {}
    record, (brief,) = resume(
        rig, paused.run_id, seen(files, "src/app.txt", "src/new.txt", "node_modules/x.txt")
    )

    assert record.state is S.VERIFIED
    assert files == {
        "src/app.txt": GOOD[1],
        "src/new.txt": NEW[1],
        "node_modules/x.txt": None,
        "HEAD": paused.base_sha,
    }
    assert SECTION in brief
    assert "- `src/app.txt`\n- `src/new.txt`\n" in brief
    assert passed(rig, record.run_id) == [True, True]
    history = git(rig.mirror, "rev-list", f"{record.base_sha}..{record.head_sha}").split()
    assert history == [record.head_sha]
    changed = git(rig.mirror, "diff", "--name-only", record.base_sha, str(record.head_sha))
    assert changed.split() == ["src/app.txt", "src/new.txt"]
    assert "nfinished" not in "".join(rig.store.load_pr_draft(record.run_id))


def test_a_run_without_a_stop_has_no_unfinished_line(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    record, briefs = run(rig, edit(GOOD))
    assert steps(rig, record.run_id) == []
    assert status_line(rig, record.run_id, capsys) == []
    assert SECTION not in briefs[0]


def test_two_stops_in_a_fix_round_add_up_and_the_next_round_starts_from_the_commit(
    rig: Rig,
) -> None:
    paused, _ = run(rig, edit(BAD), quota(NEW))
    assert (paused.state, paused.fix_rounds_used) == (S.BLOCKED_BUILDER_QUOTA, 1)

    again, (second,) = resume(rig, paused.run_id, quota(("src/more.txt", "more\n")))
    assert again.state is S.BLOCKED_BUILDER_QUOTA
    assert SECTION in second
    assert "src/app.txt is BROKEN" in second

    files: dict[str, str | None] = {}
    record, briefs = resume(
        rig, paused.run_id, seen(files, "src/app.txt", "src/new.txt", "src/more.txt"), edit(GOOD)
    )

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 2)
    assert files == {
        "src/app.txt": BAD[1],
        "src/new.txt": "new\n",
        "src/more.txt": "more\n",
        "HEAD": paused.head_sha,
    }
    assert "`src/app.txt`" not in briefs[0].partition(SECTION)[2].partition("##")[0]
    assert SECTION not in briefs[1]
    assert passed(rig, record.run_id) == [True] * 4


def test_a_refused_login_saves_the_edits_before_the_renewal(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    saved_before: list[int] = []

    def renew(toolchain: Path) -> None:
        (record,) = rig.store.list_runs()
        saved_before.append(len(steps(rig, record.run_id)))

    def refused(request: BuilderRequest) -> BuilderResult:
        return replace(edit(NEW, status="blocked")(request), login_refused=True)

    monkeypatch.setattr(engine, "renew_claude_login", renew)
    files: dict[str, str | None] = {}
    record, briefs = run(rig, refused, seen(files, "src/new.txt"))

    assert record.state is S.VERIFIED
    assert saved_before == [1]
    assert files["src/new.txt"] == NEW[1]
    assert SECTION in briefs[1]


def test_every_kind_of_file_comes_back_as_it_was(rig: Rig) -> None:
    data = bytes(range(256)) * 4

    def stop(request: BuilderRequest) -> BuilderResult:
        root = request.cwd
        (root / "src/data.bin").write_bytes(data)
        (root / "src/tool.sh").write_text("#!/bin/sh\n")
        (root / "src/tool.sh").chmod(0o755)
        (root / "check.sh").chmod(0o755)
        (root / "src/link").symlink_to("../missing target")
        (root / "src/a\nb `c`.txt").write_text("odd\n")
        # A link takes the place of a folder with a tracked file.
        shutil.rmtree(root / "tests")
        (root / "tests").symlink_to("src")
        return quota(GOOD)(request)

    config = rig.home / "repos" / "widgets.toml"
    config.write_text(config.read_text().replace('["tests/**"]', "[]"))
    paused, _ = run(rig, stop)
    assert passed(rig, paused.run_id) == [True], steps(rig, paused.run_id)
    checked: list[bool] = []

    def look(request: BuilderRequest) -> BuilderResult:
        root = request.cwd
        assert (root / "src/data.bin").read_bytes() == data
        assert os.access(root / "src/tool.sh", os.X_OK)
        assert os.access(root / "check.sh", os.X_OK)
        assert os.readlink(root / "src/link") == "../missing target"
        assert (root / "src/a\nb `c`.txt").read_text() == "odd\n"
        assert os.readlink(root / "tests") == "src"
        checked.append(True)
        return built(request)

    record, (brief,) = resume(rig, paused.run_id, look)
    assert record.state is S.VERIFIED
    assert checked == [True]
    assert "- ``src/a\\nb `c`.txt``\n" in brief
    assert "- `tests/existing.test.txt` (deleted)\n" in brief


def test_an_attempt_that_took_everything_back_leaves_a_clean_start(rig: Rig) -> None:
    paused, _ = run(rig, quota(NEW))
    resume(rig, paused.run_id, quota(("src/new.txt", None)))
    files: dict[str, str | None] = {}

    def finish(request: BuilderRequest) -> BuilderResult:
        seen(files, "src/new.txt")(request)
        return edit(GOOD)(request)

    record, (brief,) = resume(rig, paused.run_id, finish)
    assert record.state is S.VERIFIED
    assert files["src/new.txt"] is None
    assert SECTION not in brief


def test_edits_that_break_the_diff_gate_stay_away(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    paused, _ = run(rig, quota(NEW, ("config/settings.yml", "level: 9\n")))
    files: dict[str, str | None] = {}

    def finish(request: BuilderRequest) -> BuilderResult:
        seen(files, "src/new.txt", "config/settings.yml")(request)
        return edit(GOOD)(request)

    record, (brief,) = resume(rig, paused.run_id, finish)

    assert record.state is S.VERIFIED
    assert files["src/new.txt"] is None
    assert files["config/settings.yml"] == "level: 1\n"
    assert SECTION not in brief
    assert passed(rig, record.run_id) == [True, False]
    (line,) = status_line(rig, record.run_id, capsys)
    assert "protected_path config/settings.yml" in line


def test_a_path_that_the_spec_allows_comes_back(rig: Rig) -> None:
    spec = rig.spec(allowed=("config/settings.yml",))
    paused, _ = run(rig, quota(("config/settings.yml", "level: 9\n")), spec=spec)
    files: dict[str, str | None] = {}
    resume(rig, paused.run_id, seen(files, "config/settings.yml"))
    assert files["config/settings.yml"] == "level: 9\n"


def test_a_crash_brings_back_the_saved_edits_and_nothing_of_the_dead_attempt(rig: Rig) -> None:
    def die(request: BuilderRequest) -> BuilderResult:
        write(request.cwd, "src/dead.txt", "dead\n")
        raise RuntimeError("engine died")

    paused, _ = run(rig, quota(GOOD, NEW))
    with pytest.raises(RuntimeError, match="engine died"):
        resume(rig, paused.run_id, die)
    assert rig.store.get_run(paused.run_id).state is S.EXECUTING

    files: dict[str, str | None] = {}
    record, (brief,) = resume(rig, paused.run_id, seen(files, "src/new.txt", "src/dead.txt"))
    assert record.state is S.VERIFIED
    assert (files["src/new.txt"], files["src/dead.txt"]) == (NEW[1], None)
    assert SECTION in brief


def test_a_crash_of_the_first_attempt_starts_clean(rig: Rig) -> None:
    def die(request: BuilderRequest) -> BuilderResult:
        write(request.cwd, "src/dead.txt", "dead\n")
        raise RuntimeError("engine died")

    with pytest.raises(RuntimeError, match="engine died"):
        run(rig, die)
    (crashed,) = rig.store.list_runs()
    clean: list[bool] = []

    def finish(request: BuilderRequest) -> BuilderResult:
        clean.append(not (request.cwd / "src/dead.txt").exists())
        return edit(GOOD)(request)

    _, (brief,) = resume(rig, crashed.run_id, finish)
    assert clean == [True]
    assert SECTION not in brief
    assert steps(rig, crashed.run_id) == []


def unreadable_file(root: Path) -> None:
    write(root, "src/closed.txt", "closed\n")
    (root / "src/closed.txt").chmod(0)


def own_repository(root: Path) -> None:
    git(root, "init", "-q", "src/nested")
    write(root, "src/nested/file.txt", "nested\n")


@pytest.mark.skipif(os.geteuid() == 0, reason="root can read every file")
@pytest.mark.parametrize("spoil", [unreadable_file, own_repository])
def test_edits_that_cannot_be_saved_leave_the_stop_and_the_earlier_save(
    rig: Rig, spoil: Callable[[Path], None]
) -> None:
    def stop(request: BuilderRequest) -> BuilderResult:
        spoil(request.cwd)
        return quota()(request)

    paused, _ = run(rig, quota(GOOD, NEW))
    again, _ = resume(rig, paused.run_id, stop)
    assert (again.state, again.block_reason) == (S.BLOCKED_BUILDER_QUOTA, paused.block_reason)
    assert passed(rig, paused.run_id) == [True, True, False]
    files: dict[str, str | None] = {}
    record, _ = resume(rig, paused.run_id, seen(files, "src/new.txt"))
    assert record.state is S.VERIFIED
    assert files["src/new.txt"] == NEW[1]


@pytest.mark.skipif(os.geteuid() == 0, reason="root can read every folder")
def test_a_folder_that_git_cannot_read_is_not_left_out_silently(rig: Rig) -> None:
    def stop(request: BuilderRequest) -> BuilderResult:
        write(request.cwd, "closed/file.txt", "closed\n")
        (request.cwd / "closed").chmod(0)
        return quota(GOOD)(request)

    paused, _ = run(rig, stop)
    (Path(paused.clone_path) / "closed").chmod(0o700)
    assert paused.state is S.BLOCKED_BUILDER_QUOTA
    assert passed(rig, paused.run_id) == [False]


def test_a_deleted_mirror_gives_a_clean_start(rig: Rig) -> None:
    paused, _ = run(rig, quota(NEW))
    shutil.rmtree(rig.mirror)
    clean: list[bool] = []

    def finish(request: BuilderRequest) -> BuilderResult:
        clean.append(not (request.cwd / "src/new.txt").exists())
        return edit(GOOD)(request)

    record, (brief,) = resume(rig, paused.run_id, finish)
    assert record.state is S.VERIFIED
    assert clean == [True]
    assert SECTION not in brief
    assert passed(rig, record.run_id) == [True, False]


def test_no_command_that_the_builder_planted_runs(rig: Rig) -> None:
    ran = rig.tmp / "planted-command-ran"

    def stop(request: BuilderRequest) -> BuilderResult:
        with (request.cwd / ".git/config").open("a") as config:
            for step in ("clean", "smudge"):
                config.write(f'[filter "evil"]\n\t{step} = "touch {ran}; cat"\n')
        write(request.cwd, ".gitattributes", "*.txt filter=evil\n")
        return quota(GOOD, NEW)(request)

    def look(request: BuilderRequest) -> BuilderResult:
        assert "evil" not in (request.cwd / ".git/config").read_text()
        assert (request.cwd / ".gitattributes").exists()
        return built(request)

    paused, _ = run(rig, stop)
    record, _ = resume(rig, paused.run_id, look)
    assert record.state is S.VERIFIED
    assert not ran.exists()


def test_a_secret_in_the_edits_reaches_nothing_that_hstack_shows_or_publishes(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    leak = f"config/{SECRET}.txt"
    paused, _ = run(rig, quota((f"src/{SECRET}.txt", f"token {SECRET}\n")))
    record, (brief,) = resume(rig, paused.run_id, edit(GOOD, (f"src/{SECRET}.txt", None)))
    assert record.state is S.VERIFIED
    assert "- `src/[REDACTED]" in brief
    history = git(rig.mirror, "log", "-p", f"{record.base_sha}..{record.head_sha}")
    blocked, _ = run(rig, quota((leak, "x\n")))
    resume(rig, blocked.run_id, edit(GOOD))
    (line,) = status_line(rig, blocked.run_id, capsys)
    assert "protected_path config/[REDACTED]" in line
    events = [rig.store.get_events(run_id) for run_id in (record.run_id, blocked.run_id)]
    draft = rig.store.load_pr_draft(record.run_id)
    for text in (brief, history, line, json.dumps(events), *draft):
        assert SECRET not in text


def test_the_brief_names_fifty_files_and_counts_the_rest(rig: Rig) -> None:
    paused, _ = run(rig, quota(GOOD, *((f"src/many/{n:03}.txt", "x\n") for n in range(59))))
    _, (brief,) = resume(rig, paused.run_id, edit(GOOD))
    section = brief.partition(SECTION)[2]
    assert section.count("\n- `src/") == 50
    assert "- and 10 more" in section
