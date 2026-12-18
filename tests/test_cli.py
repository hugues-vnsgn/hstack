import json
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest
from rig import PR_URL, TOKEN, Rig, StubBuilder, StubVerifier, edit, make_rig, review

from factory import cli, engine
from factory.cli import main
from factory.types import RunState

GOOD = ("src/app.txt", "hello world\n")

CLAUDE_STUB = """#!{python} -I
import json, os, sys
brief = sys.stdin.read()
with open({log!r}, "a", encoding="utf-8") as log:
    log.write(json.dumps({{"argv": sys.argv[1:], "cwd": os.getcwd(), "brief": brief}}) + "\\n")
with open("src/app.txt", "w", encoding="utf-8") as handle:
    handle.write("hello world\\n")
print(json.dumps({{
    "type": "result",
    "subtype": "success",
    "is_error": False,
    "result": "done",
    "total_cost_usd": 0.12,
    "num_turns": 2,
    "session_id": "sess-claude-1",
    "permission_denials": [],
}}))
"""

AGY_STUB = """#!{python} -I
import json, os, sys
with open({log!r}, "a", encoding="utf-8") as log:
    log.write(json.dumps({{"argv": sys.argv[1:2], "cwd": os.getcwd()}}) + "\\n")
if sys.argv[1:2] == ["usage"]:
    groups = [{{"name": "Gemini Models", "buckets": [{{"id": "g", "remaining_fraction": 1.0}}]}}]
    print(json.dumps({{"command": {{"data": {{"groups": groups}}}}}}))
    sys.exit(0)
print(json.dumps({{
    "event": "result",
    "conversation_id": "conv-agy-1",
    "result": {{
        "status": "SUCCESS",
        "denied_actions": [],
        "structured_output": {{"verdict": "PASS", "findings": []}},
    }},
}}))
"""


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    return make_rig(tmp_path, monkeypatch)


def use_drivers(
    monkeypatch: pytest.MonkeyPatch, builder: StubBuilder, verifier: StubVerifier
) -> None:
    monkeypatch.setattr(engine, "make_builder_driver", lambda name, **_: builder)
    monkeypatch.setattr(engine, "make_verifier_driver", lambda name, **_: verifier)


def run_cli(*args: str) -> int:
    return main(list(args))


def test_run_status_and_publish_through_the_cli(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    use_drivers(monkeypatch, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    home = str(rig.home)

    assert run_cli("run", str(rig.spec()), "--home", home) == 0
    (record,) = rig.store.list_runs()
    shown = capsys.readouterr().out
    assert f"run         {record.run_id}\n" in shown
    assert "state       VERIFIED\n" in shown
    assert f"next        hstack publish {record.run_id} --sha {record.head_sha}\n" in shown
    assert rig.forge.gh_calls() == []

    assert run_cli("status", "--home", home) == 0
    listing = capsys.readouterr().out.splitlines()
    assert listing[0].split() == ["RUN", "STATE", "WORK", "ITEM", "CREATED"]
    assert listing[1].split()[:3] == [record.run_id, "VERIFIED", "wi-1"]

    assert run_cli("status", record.run_id, "--home", home) == 0
    detail = capsys.readouterr().out
    assert "   1 builder  claude-opus-5-5 high done at " in detail
    assert f"   2 verifier gemini-4-neon high done PASS at {record.head_sha}" in detail
    assert "pr draft    Greet the whole world\n" in detail

    assert run_cli("publish", record.run_id, "--sha", str(record.head_sha), "--home", home) == 0
    assert capsys.readouterr().out == f"opened PR #42 {PR_URL} at {record.head_sha}\n"
    assert rig.store.get_run(record.run_id).state is RunState.PR_OPENED


def test_status_reads_hstack_home_from_the_environment(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.setenv("HSTACK_HOME", str(rig.home))
    assert run_cli("status") == 0
    assert capsys.readouterr().out == f"no runs under {rig.home / 'runs'}\n"


def test_a_blocked_run_exits_one_and_names_the_blocker(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    use_drivers(monkeypatch, StubBuilder([edit()]), StubVerifier([]))
    assert run_cli("run", str(rig.spec()), "--home", str(rig.home)) == 1
    shown = capsys.readouterr().out
    assert "state       FAILED_WORKER\n" in shown
    assert "blocker     builder left no diff\n" in shown
    assert "next " not in shown


def test_runtime_errors_exit_one_with_a_message(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    home = str(rig.home)
    assert run_cli("status", "ghost", "--home", home) == 1
    assert "hstack: no run ghost at" in capsys.readouterr().err
    assert run_cli("run", str(rig.tmp / "missing.md"), "--home", home) == 1
    assert "cannot read spec" in capsys.readouterr().err

    use_drivers(monkeypatch, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    assert run_cli("run", str(rig.spec()), "--home", home) == 0
    (record,) = rig.store.list_runs()
    capsys.readouterr()
    assert run_cli("publish", record.run_id, "--sha", record.base_sha, "--home", home) == 1
    assert "does not match" in capsys.readouterr().err
    assert rig.forge.gh_calls() == []


@pytest.mark.parametrize(
    "argv",
    [
        [],
        ["doctor"],
        ["resume", "run1"],
        ["override-verifier", "run1", "--sha", "a" * 40, "--reason", "x"],
        ["merge", "run1", "--sha", "a" * 40],
        ["run"],
        ["status", "../escape"],
        ["status", "a/b"],
        ["publish", "run1"],
        ["publish", "run1", "--sha", "abc123"],
        ["publish", "../escape", "--sha", "a" * 40],
        ["status", "--bogus"],
    ],
)
def test_invalid_arguments_exit_two(
    argv: list[str], tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    assert main([*argv, "--home", str(tmp_path)] if argv else argv) == 2
    assert "usage: hstack" in capsys.readouterr().err
    assert not (tmp_path / "runs").exists()


def test_help_exits_zero(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["--help"]) == 0
    assert "usage: hstack" in capsys.readouterr().out


def test_python_dash_m_factory_lists_only_the_m1_commands(tmp_path: Path) -> None:
    proc = subprocess.run(
        [sys.executable, "-I", "-m", "factory", "--help"],
        cwd=tmp_path,
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr
    commands = [line.split()[0] for line in proc.stdout.splitlines() if line.startswith("    ")]
    assert commands == ["run", "status", "publish"]


def test_home_works_before_and_after_the_command_and_expands_the_user(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    use_drivers(monkeypatch, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    monkeypatch.setenv("HOME", str(rig.tmp))
    monkeypatch.chdir(rig.tmp)
    tilde = f"~/{rig.home.name}"
    assert run_cli("--home", tilde, "run", str(rig.spec())) == 0
    (record,) = rig.store.list_runs()
    capsys.readouterr()
    for argv in (["--home", tilde, "status"], ["status", "--home", tilde]):
        assert run_cli(*argv) == 0
        assert record.run_id in capsys.readouterr().out
    assert run_cli("--home", "/nowhere", "status", "--home", str(rig.home)) == 0
    assert record.run_id in capsys.readouterr().out
    assert not (rig.tmp / "~").exists()


def test_errors_are_redacted_on_stderr(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    leaky = rig.tmp / f"token={TOKEN}" / "wi-1.md"
    assert run_cli("run", str(leaky), "--home", str(rig.home)) == 1
    err = capsys.readouterr().err
    assert err.startswith("hstack: ")
    assert "token=[REDACTED]" in err
    assert TOKEN not in err


@pytest.mark.parametrize("error", [OSError, ValueError])
def test_unexpected_os_and_value_errors_exit_one_redacted(
    rig: Rig,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    error: type[Exception],
) -> None:
    def explode(*args: Any, **kwargs: Any) -> None:
        raise error(f"disk on fire near {TOKEN}")

    monkeypatch.setattr(cli, "run_work_item", explode)
    assert run_cli("run", str(rig.spec()), "--home", str(rig.home)) == 1
    err = capsys.readouterr().err
    assert err == "hstack: disk on fire near [REDACTED]\n"


def test_status_survives_a_missing_pr_draft_but_publish_fails_closed(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    use_drivers(monkeypatch, StubBuilder([edit(GOOD)]), StubVerifier([review()]))
    home = str(rig.home)
    assert run_cli("run", str(rig.spec()), "--home", home) == 0
    (record,) = rig.store.list_runs()
    (rig.home / "runs" / record.run_id / "pr-draft.json").unlink()
    capsys.readouterr()

    assert run_cli("status", record.run_id, "--home", home) == 0
    shown = capsys.readouterr().out
    assert "pr draft    (missing)\n" in shown
    assert f"next        hstack publish {record.run_id} --sha {record.head_sha}\n" in shown

    assert run_cli("publish", record.run_id, "--sha", str(record.head_sha), "--home", home) == 1
    assert "no PR draft" in capsys.readouterr().err
    assert rig.forge.gh_calls() == []
    assert rig.store.get_run(record.run_id).state is RunState.VERIFIED


def test_real_drivers_run_the_toolchain_binaries_end_to_end(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    logs = {name: rig.tmp / f"{name}-calls.jsonl" for name in ("claude", "agy")}
    for name, stub in (("claude", CLAUDE_STUB), ("agy", AGY_STUB)):
        binary = rig.forge.toolchain / name
        binary.write_text(stub.format(python=sys.executable, log=str(logs[name])))
        binary.chmod(0o755)
    monkeypatch.setenv("HOME", str(rig.tmp / "empty-home"))
    home = str(rig.home)

    assert run_cli("--home", home, "run", str(rig.spec())) == 0
    (record,) = rig.store.list_runs()
    assert record.state is RunState.VERIFIED
    assert f"next        hstack publish {record.run_id} --sha {record.head_sha}\n" in (
        capsys.readouterr().out
    )
    (build,) = [json.loads(line) for line in logs["claude"].read_text().splitlines()]
    assert build["cwd"] == record.clone_path
    assert "Greet the whole world" in build["brief"]
    assert [json.loads(line)["argv"][:1] for line in logs["agy"].read_text().splitlines()] == [
        ["usage"],
        ["-p"],
    ]
    assert rig.forge.gh_calls() == []

    assert run_cli("--home", home, "status", record.run_id) == 0
    detail = capsys.readouterr().out
    assert "   1 builder  claude-opus-5-5 high done at " in detail
    assert f"   2 verifier gemini-4-neon high done PASS at {record.head_sha}" in detail

    assert run_cli("--home", home, "publish", record.run_id, "--sha", str(record.head_sha)) == 0
    assert capsys.readouterr().out == f"opened PR #42 {PR_URL} at {record.head_sha}\n"
    assert rig.store.get_run(record.run_id).state is RunState.PR_OPENED
    assert rig.origin_branches()[record.branch_name] == record.head_sha
