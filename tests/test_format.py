import contextlib
import json
import os
import signal
import socket
import sys
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest
from rig import (
    Rig,
    StubBuilder,
    StubVerifier,
    edit,
    git,
    make_rig,
    review,
    write,
)
from test_resume import control_plane, kill, resume, wait_for

from factory import engine
from factory import sandbox as sandbox_module
from factory.cli import main
from factory.engine import publish_verified_run, run_work_item
from factory.types import RunRecord, RunState

S = RunState
GOOD = "hello world\n"
UGLY = ("src/app.txt", "hello   world\n")
UGLY_AND_BROKEN = ("src/app.txt", "hello   BROKEN world\n")
LAYOUT = """#!/bin/sh
# The layout rule is one space between words.
code=0
for file in src/*.txt; do
  tidy=$(tr -s ' ' < "$file")
  [ "$tidy" = "$(cat "$file")" ] && continue
  if [ "$1" = --check ]; then echo "$file has a wrong layout" >&2; code=1
  else printf '%s\\n' "$tidy" > "$file"; fi
done
"""


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    made = make_rig(tmp_path, monkeypatch)
    formatter(made)
    return made


def formatter(rig: Rig, extra: str = "", *, sandbox_allow: str = "") -> None:
    tool = rig.forge.toolchain / "layout"
    tool.write_text(f'{LAYOUT}if [ "$1" != --check ]; then\n:\n{extra}\nfi\nexit $code\n')
    tool.chmod(0o755)
    rig.write_repo_config(tier1_commands=(("sh", "check.sh"), ("layout", "--check")))
    path = rig.home / "repos" / "widgets.toml"
    text = path.read_text().replace("sandbox_allow = []", f"sandbox_allow = [{sandbox_allow}]")
    path.write_text(f'{text}format_commands = [["layout"]]\n')


def run(rig: Rig, builder: StubBuilder, spec: Path | None = None) -> RunRecord:
    return run_work_item(
        spec or rig.spec(),
        hstack_home=rig.home,
        builder_driver=builder,
        verifier_driver=StubVerifier([review()]),
    )


def gates(rig: Rig, run_id: str, name: str) -> list[dict[str, Any]]:
    events: list[dict[str, Any]] = list(rig.store.get_events(run_id))
    return [event for event in events if event["detail"].get("gate") == name]


def shown(rig: Rig, sha: object, path: str) -> str:
    return git(rig.mirror, "show", f"{sha}:{path}") + "\n"


def changed(rig: Rig, record: RunRecord) -> list[str]:
    diff = git(rig.mirror, "diff", "--name-only", record.base_sha, str(record.head_sha))
    return diff.splitlines()


def test_a_layout_error_reaches_the_hidden_tests_without_a_fix_round(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("HOME", str(rig.tmp))
    hidden = "tests/hidden/probe.sh"
    holdout = rig.home / "holdouts" / "widgets" / "greeting"
    write(holdout / "files", hidden, "grep -qx 'hello world' src/app.txt\n")
    (holdout / "holdout.toml").write_text(
        f"files = {json.dumps([hidden])}\ncommands = {json.dumps([['sh', hidden]])}\n"
    )
    spec = rig.spec()
    spec.write_text(spec.read_text().replace("---\n", "---\nholdouts: [greeting]\n", 1))
    builder, verifier = StubBuilder([edit(UGLY)]), StubVerifier([review()])

    record = run_work_item(
        spec, hstack_home=rig.home, builder_driver=builder, verifier_driver=verifier
    )

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 0)
    head = str(record.head_sha)
    built = rig.store.get_attempts(record.run_id)[0].head_sha
    assert shown(rig, built, "src/app.txt") == UGLY[1]
    assert shown(rig, head, "src/app.txt") == GOOD
    assert git(rig.mirror, "rev-parse", f"{head}^") == built
    (tier1,) = gates(rig, record.run_id, "head_tier1")
    (hidden_tests,) = gates(rig, record.run_id, "holdout")
    assert (tier1["head_sha"], hidden_tests["head_sha"]) == (head, head)
    assert hidden_tests["detail"]["passed"] is True
    assert "+hello world\n" in verifier.requests[0].brief
    assert "hello   world" not in verifier.requests[0].brief
    (formatted,) = gates(rig, record.run_id, "format")
    assert formatted["head_sha"] == head
    assert (formatted["detail"]["passed"], formatted["detail"]["files"]) == (True, ["src/app.txt"])
    assert "`layout`: exit 0" in formatted["detail"]["summary"]
    assert [e["head_sha"] for e in gates(rig, record.run_id, "diff_gate")] == [built, head]

    publish_verified_run(record.run_id, head, hstack_home=rig.home)
    assert rig.origin_branches()[record.branch_name] == head


def test_a_layout_error_beside_a_red_test_uses_one_fix_round_for_the_test(rig: Rig) -> None:
    seen: list[str] = []

    def fix(request: Any) -> Any:
        seen.append((request.cwd / "src/app.txt").read_text())
        return edit(UGLY)(request)

    builder = StubBuilder([edit(UGLY_AND_BROKEN), fix])

    record = run(rig, builder)

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 1)
    brief = builder.requests[1].brief
    assert "src/app.txt is BROKEN" in brief
    assert "wrong layout" not in brief
    assert seen == ["hello BROKEN world\n"]
    assert shown(rig, record.head_sha, "src/app.txt") == GOOD


@pytest.mark.parametrize(
    ("extra", "left_out"),
    [
        ("echo 'level: 2' > config/settings.yml", ["config/settings.yml"]),
        ("echo x >> check.sh; rm tests/existing.test.txt", ["check.sh", "tests/existing.test.txt"]),
        ("mkdir -p .github; echo x > .github/ci.yml", [".github/"]),
        ("rm src/new.txt; ln -s app.txt src/new.txt", ["src/new.txt"]),
    ],
    ids=["protected", "outside", "created", "replaced"],
)
def test_other_edits_of_a_formatter_stay_out_of_the_commit_and_the_run_names_them(
    rig: Rig, capsys: pytest.CaptureFixture[str], extra: str, left_out: list[str]
) -> None:
    formatter(rig, extra)

    record = run(rig, StubBuilder([edit(UGLY, ("src/new.txt", "new\n"))]))

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 0)
    assert changed(rig, record) == ["src/app.txt", "src/new.txt"]
    assert shown(rig, record.head_sha, "src/app.txt") == GOOD
    assert shown(rig, record.head_sha, "src/new.txt") == "new\n"
    assert git(Path(record.clone_path), "status", "--porcelain") == ""
    (event,) = gates(rig, record.run_id, "format")
    assert event["detail"]["passed"] is False
    assert (event["detail"]["files"], event["detail"]["left_out"]) == (["src/app.txt"], left_out)
    assert main(["status", record.run_id, "--home", str(rig.home)]) == 0
    (line,) = [x for x in capsys.readouterr().out.splitlines() if x.startswith("formatter")]
    assert "config fault" in line
    assert all(path in line for path in left_out)


def test_a_formatted_file_that_breaks_the_diff_gate_is_not_used(rig: Rig) -> None:
    formatter(rig, "echo '{\"name\": \"w\", \"scripts\": {\"test\": \"true\"}}' > package.json")
    package = '{"name": "w", "scripts": {"test": "sh check.sh"}}\n'

    record = run(rig, StubBuilder([edit(("src/app.txt", GOOD), ("package.json", package))]))

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 0)
    assert shown(rig, record.head_sha, "package.json") == package
    assert record.head_sha == rig.store.get_attempts(record.run_id)[0].head_sha
    (event,) = gates(rig, record.run_id, "format")
    assert (event["detail"]["passed"], event["detail"]["files"]) == (False, [])
    assert "package.json key 'scripts' changed" in event["detail"]["summary"]


def test_a_failing_formatter_leaves_the_change_to_tier1(rig: Rig) -> None:
    formatter(rig, "echo 'cannot parse' >&2; exit 3")
    builder = StubBuilder([edit(UGLY), edit(("src/app.txt", GOOD))])

    record = run(rig, builder)

    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 1)
    assert "src/app.txt has a wrong layout" in builder.requests[1].brief
    first, _ = gates(rig, record.run_id, "format")
    assert first["head_sha"] == rig.store.get_attempts(record.run_id)[0].head_sha
    assert (first["detail"]["passed"], first["detail"]["files"]) == (False, [])
    assert "`layout`: exit 3" in first["detail"]["summary"]
    assert "cannot parse" in first["detail"]["summary"]


def test_a_tidy_change_keeps_the_head_that_the_builder_made(rig: Rig) -> None:
    record = run(rig, StubBuilder([edit(("src/app.txt", GOOD))]))
    assert record.state is S.VERIFIED
    assert record.head_sha == rig.store.get_attempts(record.run_id)[0].head_sha
    (event,) = gates(rig, record.run_id, "format")
    assert (event["detail"]["passed"], event["detail"]["files"]) == (True, [])


def test_no_formatter_runs_on_a_change_that_the_diff_gate_refuses(rig: Rig) -> None:
    record = run(rig, StubBuilder([edit(("config/settings.yml", "level: 9\n"))]))
    assert record.state is S.BLOCKED_DIFF_GATE
    assert gates(rig, record.run_id, "format") == []


def test_a_repo_without_a_formatter_records_no_format_step(rig: Rig) -> None:
    rig.write_repo_config()
    record = run(rig, StubBuilder([edit(UGLY)]))
    assert record.state is S.VERIFIED
    assert record.head_sha == rig.store.get_attempts(record.run_id)[0].head_sha
    assert gates(rig, record.run_id, "format") == []
    assert len(gates(rig, record.run_id, "diff_gate")) == 1


@pytest.mark.skipif(sys.platform != "darwin", reason="macOS sandbox-exec only")
def test_the_formatter_runs_in_the_real_sandbox_without_any_network(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(sandbox_module, "SANDBOX_EXEC", "/usr/bin/sandbox-exec")
    escape = rig.tmp / "escaped"
    with socket.create_server(("127.0.0.1", 0)) as server:
        port = server.getsockname()[1]
        formatter(
            rig,
            f"echo x > '{escape}' && echo WROTE >&2\n"
            f"/usr/bin/nc -z -G 2 127.0.0.1 {port} && echo CONNECTED >&2\nexit 4",
            sandbox_allow='"localhost"',
        )
        record = run(rig, StubBuilder([edit(UGLY), edit(("src/app.txt", GOOD))]))

    summary = gates(rig, record.run_id, "format")[0]["detail"]["summary"]
    assert "exit 4" in summary
    assert "Operation not permitted" in summary
    assert "WROTE" not in summary
    assert "CONNECTED" not in summary
    assert not escape.exists()


@pytest.fixture
def held(rig: Rig) -> Iterator[Path]:
    """A formatter that writes its result, then hangs while `hold` exists."""
    hold = rig.tmp / "hold"
    pid = rig.tmp / "held.pid"
    formatter(
        rig,
        f"if [ -f '{hold}' ]; then echo $$ > '{pid}.tmp'; mv '{pid}.tmp' '{pid}'; sleep 300; fi",
    )
    hold.touch()
    yield pid
    if pid.exists():
        with contextlib.suppress(OSError):
            os.killpg(int(pid.read_text()), signal.SIGKILL)


def test_a_kill_during_the_format_step_formats_again_without_a_new_builder_turn(
    rig: Rig, held: Path
) -> None:
    stub = rig.forge.toolchain / "claude"
    result = json.dumps({"type": "result", "subtype": "success", "session_id": "s"})
    stub.write_text(f"#!/bin/sh\nprintf 'hello   world\\n' > src/app.txt\necho '{result}'\n")
    stub.chmod(0o755)
    proc = control_plane(rig, "run", str(rig.spec()))
    wait_for(held.exists, proc)
    kill(proc)
    (rig.tmp / "hold").unlink()

    (crashed,) = rig.store.list_runs()
    built = rig.store.get_attempts(crashed.run_id)[0].head_sha
    assert (crashed.state, crashed.head_sha) == (S.DIFF_GATE, built)
    assert gates(rig, crashed.run_id, "format") == []

    builder = StubBuilder([])
    resumed = resume(rig, crashed.run_id, builder)

    assert (resumed.state, resumed.fix_rounds_used) == (S.VERIFIED, 0)
    assert builder.requests == []
    assert shown(rig, resumed.head_sha, "src/app.txt") == GOOD
    assert len(gates(rig, crashed.run_id, "format")) == 1


def test_a_stop_after_the_formatted_commit_can_still_take_a_later_fix_round(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    def stop(*args: Any, **kwargs: Any) -> None:
        raise SystemExit(137)

    with monkeypatch.context() as patched, pytest.raises(SystemExit):
        patched.setattr(engine, "reset_worker_clone", stop)
        run(rig, StubBuilder([edit(UGLY)]))
    (crashed,) = rig.store.list_runs()
    assert crashed.state is S.DIFF_GATE
    formatter(rig, "exit 3")

    resumed = resume(rig, crashed.run_id, StubBuilder([edit(("src/app.txt", GOOD))]))

    assert (resumed.state, resumed.fix_rounds_used) == (S.VERIFIED, 1)
    assert git(rig.mirror, "rev-parse", f"{resumed.head_sha}^") == crashed.head_sha


def test_a_repository_that_the_formatter_planted_in_a_submodule_does_not_run(rig: Rig) -> None:
    library, ran = rig.tmp / "library", rig.tmp / "ran.log"
    git(rig.tmp, "init", "-q", str(library))
    (library / "lib.txt").write_text("lib\n")
    git(library, "add", ".")
    git(library, "commit", "-q", "-m", "library")
    pinned = git(library, "rev-parse", "HEAD")
    git(rig.upstream, "update-index", "--add", "--cacheinfo", f"160000,{pinned},lib")
    git(rig.upstream, "commit", "-q", "-m", "a submodule")
    git(rig.origin, "fetch", "-q", str(rig.upstream), "+HEAD:refs/heads/main")
    with (library / ".git/config").open("a", encoding="utf-8") as config:
        config.write(f'[filter "x"]\n\tclean = "echo ran >> {ran}; cat"\n')
    (library / ".git/info/attributes").write_text("* filter=x\n")
    # Git filters a changed file only if its size is the same.
    (library / "lib.txt").write_text("bil\n")
    formatter(rig, f"mkdir -p lib; cp -R '{library}/.' lib")

    record = run(rig, StubBuilder([edit(UGLY)]))

    assert record.state is S.VERIFIED
    assert shown(rig, record.head_sha, "src/app.txt") == GOOD
    assert not ran.exists()
