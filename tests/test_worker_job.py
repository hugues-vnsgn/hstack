import json
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest
from worker_rig import (
    BOT_TOKEN,
    BRIEF,
    ORCA,
    SCHEMA,
    STREAM,
    USAGE,
    WORKER,
    WorkerRig,
    agy_result,
    claude_result,
    help_text,
    ndjson,
    omp_answer,
    omp_stream,
    options,
    usage_with,
)

GEMINI_5H_EMPTY = "gemini-5h at 0%, resets 2026-12-11T04:53:50Z"


@pytest.fixture
def rig(tmp_path: Path) -> Iterator[WorkerRig]:
    rig = WorkerRig(tmp_path)
    yield rig
    rig.close()


@pytest.mark.parametrize(
    ("access", "expected"),
    [
        ("read", {"--permission-mode": "dontAsk", "--allowedTools": "Read,Glob,Grep"}),
        ("edit", {"--permission-mode": "acceptEdits", "--allowedTools": "Read,Glob,Grep"}),
        ("owner-approved", {"--permission-mode": "bypassPermissions"}),
    ],
)
def test_a_claude_job_starts_claude_with_exactly_these_flags(
    rig: WorkerRig, access: str, expected: dict[str, str]
) -> None:
    rig.run(rig.job(access=access), claude_result())
    [call] = rig.calls()
    assert call["cli"] == "claude"
    assert options(call["argv"]) == {
        "-p": None,
        "--model": "claude-sonnet-5-5",
        "--effort": "low",
        "--output-format": "json",
        "--json-schema": json.dumps(SCHEMA),
        "--no-session-persistence": None,
        "--permission-prompts": "none",
        "--max-turns": "20",
        "--setting-sources": "project",
        "--strict-mcp-config": None,
        "--mcp-config": '{"mcpServers":{}}',
        **expected,
    }


def test_a_claude_job_passes_its_allow_rules_turns_and_plugin_dir(rig: WorkerRig) -> None:
    rule = "Bash(git status:*)"
    rig.run(rig.job(allow=[rule], max_turns=4, plugin_dir="/opt/plugin"), claude_result())
    rig.run(rig.job(access="edit", allow=[rule]), claude_result())
    read, edit = [options(call["argv"]) for call in rig.calls()]
    assert read["--allowedTools"] == "Read,Glob,Grep,Bash(git status:*)"
    assert (read["--max-turns"], read["--plugin-dir"]) == ("4", "/opt/plugin")
    assert edit["--allowedTools"] == "Read,Glob,Grep,Bash(git status:*)"


def test_a_job_and_its_wait_read_a_tilde_as_the_home_folder(rig: WorkerRig) -> None:
    paths = {"brief": "brief.md", "cwd": "ws", "schema_path": "schema.json", "out_dir": "out"}
    fields = {key: f"~/{name}" for key, name in {**paths, "plugin_dir": "plugin"}.items()}
    rig.plan(claude_result())
    path = rig.write_job(rig.job(**fields))
    done, waited = rig.cli(path), rig.cli("--wait", path)
    assert (done.code, done.err) == (0, "")
    assert waited == done
    assert rig.status()["state"] == "done"
    [call] = rig.calls()
    assert options(call["argv"])["--plugin-dir"] == str(rig.root / "plugin")


@pytest.mark.parametrize(
    ("harness", "flag", "name"),
    [("antigravity", "--json-schema", "schema.json"), ("claude", "--plugin-dir", "plugin")],
)
def test_the_cli_finds_a_relative_path_of_the_job_from_the_runners_folder(
    rig: WorkerRig, harness: str, flag: str, name: str
) -> None:
    fields = {"brief": "brief.md", "schema_path": "schema.json", "cwd": "ws", "out_dir": "out"}
    path = rig.write_job(rig.job(harness, plugin_dir="plugin", **fields))
    rig.plan(agy_result() if harness == "antigravity" else claude_result())
    assert rig.start(path, cwd=rig.root).wait(timeout=10) == 0
    assert rig.status()["state"] == "done"
    [call] = rig.calls()
    given = options(call["argv"])[flag]
    assert given
    assert Path(call["cwd"], given) == rig.root / name


def test_trim_claude_false_keeps_the_users_settings_and_mcp_servers(rig: WorkerRig) -> None:
    rig.run(rig.job(trim_claude=False), claude_result())
    flags = options(rig.calls()[0]["argv"])
    assert not flags.keys() & {"--setting-sources", "--strict-mcp-config", "--mcp-config"}


@pytest.mark.parametrize("allow", [None, ["command(git status)"]])
@pytest.mark.parametrize(
    ("access", "expected"),
    [
        ("read", {"--mode": "plan"}),
        ("edit", {"--mode": "accept-edits"}),
        ("owner-approved", {"--dangerously-skip-permissions": None}),
    ],
)
def test_an_antigravity_job_starts_agy_with_exactly_these_flags(
    rig: WorkerRig, access: str, expected: dict[str, str | None], allow: list[str] | None
) -> None:
    rig.run(rig.job("antigravity", access=access, allow=allow), agy_result())
    [call] = rig.calls()
    assert call["cli"] == "agy"
    flags = options(call["argv"])
    settings = flags.pop("--settings", None)
    assert (json.loads(settings) if settings else None) == (
        {"permissions": {"allow": allow}} if allow else None
    )
    assert flags == {
        "-p": BRIEF,
        "--model": "gemini-4-hydrogen-low",
        "--output-format": "stream-json",
        "--json-schema": str(rig.schema),
        "--print-timeout": "60s",
        **expected,
    }


@pytest.mark.parametrize(
    ("model", "effort", "started"),
    [
        ("gemini-4-hydrogen", "medium", "gemini-4-hydrogen-medium"),
        ("gemini-4-neon-xhigh", "xhigh", "gemini-4-neon-xhigh"),
    ],
)
def test_an_agy_model_id_carries_the_jobs_effort_once(
    rig: WorkerRig, model: str, effort: str, started: str
) -> None:
    rig.run(rig.job("antigravity", model=model, effort=effort), agy_result())
    assert options(rig.calls()[0]["argv"])["--model"] == started


def test_a_job_without_a_timeout_gives_agy_ten_minutes(rig: WorkerRig) -> None:
    rig.run(rig.job("antigravity", timeout_s=...), agy_result())
    assert options(rig.calls()[0]["argv"])["--print-timeout"] == "600s"


def test_every_cli_runs_in_the_jobs_cwd_marked_as_a_worker_with_no_hindsight_hooks(
    rig: WorkerRig,
) -> None:
    rig.run(rig.job(), claude_result())
    rig.run(rig.job("antigravity", skip_quota_check=False), agy_result(), usage=USAGE)
    rig.run(rig.job("omp"), omp_stream(*omp_answer()))
    claude, usage, agy, omp = rig.calls()
    assert {call["cwd"] for call in (claude, agy, omp)} == {str(rig.workspace)}
    assert usage["argv"] == ["usage", "--output-format", "json"]
    for call in (claude, usage, agy, omp):
        assert call["env"] == {
            "HINDSIGHT_DISABLE_HOOKS": "1",
            "HSTACK_WORKER": "1",
            "RIG_MARK": "inherited",
        }


def test_claude_reads_the_brief_on_stdin_and_agy_as_an_argument(rig: WorkerRig) -> None:
    brief = "---\nrole: reader\n---\nRead README.md and return its second line.\n"
    rig.brief.write_text(brief)
    claude_status = rig.run(rig.job(), claude_result())
    agy_status = rig.run(rig.job("antigravity"), agy_result())
    claude, agy = rig.calls()
    assert (claude["stdin"], brief in claude["argv"]) == (brief, False)
    assert (agy["stdin"], agy["argv"][:2]) == ("", ["-p", brief])
    for status, call in ((claude_status, claude), (agy_status, agy)):
        assert status["state"] == "done"
        assert status["argv_flags"] == [
            arg for arg in call["argv"] if arg.startswith("--") and arg != brief
        ]


def test_a_brief_larger_than_a_pipe_reaches_a_claude_that_reads_late(rig: WorkerRig) -> None:
    brief = "".join(f"line {number} of a long brief\n" for number in range(16000))
    assert len(brief) > 256 * 1024
    rig.brief.write_text(brief)
    assert rig.run(rig.job(), claude_result(), read_delay=1.3)["state"] == "done"
    assert rig.calls()[0]["stdin"] == brief


def test_an_agy_brief_over_128000_bytes_fails_before_any_cli_starts(rig: WorkerRig) -> None:
    rig.brief.write_text("é" * 64_000, encoding="utf-8")
    assert rig.run(rig.job("antigravity"), agy_result())["state"] == "done"
    assert len(rig.calls()) == 1
    rig.brief.write_text("é" * 64_000 + "x", encoding="utf-8")
    status = rig.run(rig.job("antigravity", skip_quota_check=False), agy_result(), usage=USAGE)
    assert (status["state"], status["exit"]) == ("failed", None)
    assert "128001 bytes" in status["reason"]
    assert len(rig.calls()) == 1
    assert rig.run(rig.job(), claude_result())["state"] == "done"


@pytest.mark.parametrize(
    ("fields", "exit_code", "state", "reason"),
    [
        ({}, 0, "done", "main"),
        (
            {"structured_output": {"status": "blocked", "summary": "needs git"}},
            0,
            "blocked",
            "needs git",
        ),
        ({}, 1, "failed", "harness exited 1"),
        ({"structured_output": None}, 0, "failed", "no structured_output"),
        (
            {"structured_output": {"status": "maybe"}},
            0,
            "failed",
            "structured_output has no done or blocked status",
        ),
        ({"is_error": True, "result": "Not logged in"}, 0, "failed", "Not logged in"),
        ({"api_error": "overloaded"}, 0, "failed", "overloaded"),
        ({"is_error": True, "api_error": "no_credential"}, 1, "failed", "no_credential"),
        ({"subtype": "error_max_turns"}, 0, "failed", "error_max_turns"),
        ({"permission_denials": [{"tool_name": "Bash"}]}, 0, "denied", "Bash"),
        ({"permission_denials": [{"tool_name": "Bash"}], "is_error": True}, 1, "denied", "Bash"),
    ],
)
def test_the_state_of_a_claude_result(
    rig: WorkerRig, fields: dict[str, Any], exit_code: int, state: str, reason: str
) -> None:
    status = rig.run(rig.job(), claude_result(**fields), exit=exit_code)
    assert (status["state"], status["exit"]) == (state, exit_code)
    assert reason in status["reason"]
    assert status["denials"] == (["Bash"] if state == "denied" else [])


TRUNCATED = "".join(STREAM.splitlines(keepends=True)[:-1])


@pytest.mark.parametrize(
    ("stdout", "plan", "state", "reason", "denials"),
    [
        (agy_result(), {}, "done", "main", []),
        (agy_result(), {"exit": 1}, "failed", "harness exited 1", []),
        (agy_result(status="ERROR"), {}, "failed", "agy reported status ERROR", []),
        (
            agy_result(denied_actions=[{"action": "command", "display_name": "Bash"}]),
            {},
            "denied",
            "command",
            ["command"],
        ),
        (
            agy_result(structured_output=None),
            {"stderr": "no output produced, so it was auto-denied."},
            "denied",
            "auto-denied",
            ["stderr: auto-denied"],
        ),
        (TRUNCATED, {}, "failed", "without a result event", []),
        (TRUNCATED, {"stderr": "auto-denied"}, "denied", "auto-denied", ["stderr: auto-denied"]),
    ],
)
def test_the_state_of_an_agy_result(
    rig: WorkerRig,
    stdout: Any,
    plan: dict[str, Any],
    state: str,
    reason: str,
    denials: list[str],
) -> None:
    status = rig.run(rig.job("antigravity"), stdout, **plan)
    assert (status["state"], status["denials"]) == (state, denials)
    assert reason in status["reason"]
    assert status["session"] == ("conv-1531" if stdout == TRUNCATED else "c-1")


FIRST = claude_result(structured_output=None, result="The subagent is still running")
LAST = claude_result(structured_output={"status": "done", "summary": "second"})


@pytest.mark.parametrize(
    "stdout",
    [
        ndjson(FIRST, LAST),
        json.dumps([{"type": "system"}, FIRST, LAST, {"type": "other"}]),
        "warning: something\n" + json.dumps(LAST),
    ],
    ids=["two objects", "one array", "after a text line"],
)
def test_the_last_claude_result_wins(rig: WorkerRig, stdout: str) -> None:
    status = rig.run(rig.job(), stdout)
    assert (status["state"], status["reason"]) == ("done", "second")


@pytest.mark.parametrize("access", ["edit", "owner-approved"])
def test_a_done_edit_job_fails_when_a_listed_file_is_not_under_its_cwd(
    rig: WorkerRig, access: str
) -> None:
    kept = rig.workspace / "kept.py"
    kept.touch()
    (rig.root / "outside.py").touch()

    def state_with(listed: Any, status: str = "done") -> tuple[str, str]:
        answer = {"status": status, "summary": "edited", "files_changed": listed}
        found = rig.run(rig.job(access=access), claude_result(structured_output=answer))
        return found["state"], found["reason"]

    assert state_with(["kept.py", str(kept)]) == ("done", "edited")
    assert state_with(None) == ("done", "edited")
    state, reason = state_with(["kept.py", "gone.py", "../outside.py"])
    assert state == "failed"
    assert reason.endswith(": gone.py, ../outside.py")
    assert state_with("kept.py") == ("failed", "files_changed is not a list")
    assert state_with(["gone.py"], status="blocked") == ("blocked", "edited")


def test_a_read_job_may_list_a_file_that_does_not_exist(rig: WorkerRig) -> None:
    answer = {"status": "done", "summary": "read", "files_changed": ["gone.py"]}
    assert rig.run(rig.job(), claude_result(structured_output=answer))["state"] == "done"


def test_a_claude_status_file_holds_these_fields(rig: WorkerRig) -> None:
    status = rig.run(rig.job(), claude_result(), stderr="log line")
    assert status.pop("duration_s") >= 0
    assert status.pop("argv_flags")
    assert status == {
        "id": "job-1",
        "harness": "claude",
        "model": "claude-sonnet-5-5",
        "effort": "low",
        "access": "read",
        "state": "done",
        "reason": "main",
        "exit": 0,
        "structured": {"status": "done", "summary": "main"},
        "text": "ok",
        "denials": [],
        "usage": {
            "input": 4,
            "output": 192,
            "cache_read": 41358,
            "cache_create": 7,
            "cost_usd": 0.0061,
            "turns": 3,
        },
        "session": "s-1",
    }
    assert rig.files() == ["job-1.raw.json", "job-1.status.json", "job-1.stderr.txt"]
    assert json.loads((rig.out_dir / "job-1.raw.json").read_text()) == claude_result()
    assert (rig.out_dir / "job-1.stderr.txt").read_text() == "log line"


def test_an_antigravity_status_file_adds_the_quota_check(rig: WorkerRig) -> None:
    status = rig.run(rig.job("antigravity"), STREAM)
    assert status.pop("duration_s") >= 0
    assert status.pop("argv_flags")
    assert status == {
        "id": "job-1",
        "harness": "antigravity",
        "model": "gemini-4-hydrogen",
        "effort": "low",
        "access": "read",
        "quota_check": "skipped",
        "state": "done",
        "reason": "All checks passed.",
        "exit": 0,
        "structured": {"status": "done", "summary": "All checks passed."},
        "text": '{"status":"done","summary":"All checks passed."}',
        "denials": [],
        "usage": {
            "input": 12400,
            "output": 310,
            "cache_read": 8100,
            "cache_create": None,
            "cost_usd": None,
            "turns": 2,
        },
        "session": "conv-1531",
    }
    assert (rig.out_dir / "job-1.raw.json").read_text() == STREAM


def test_a_run_prints_one_line_with_the_id_state_seconds_and_cut_reason(rig: WorkerRig) -> None:
    answer = {"status": "blocked", "summary": "x" * 200}
    rig.plan(claude_result(structured_output=answer))
    done = rig.cli(rig.write_job(rig.job()))
    seconds = rig.status()["duration_s"]
    assert (done.code, done.err) == (0, "")
    assert done.out == f"job-1 blocked {seconds} s {'x' * 120}\n"
    assert rig.status()["reason"] == "x" * 200


def test_a_reason_of_several_lines_prints_as_one_in_a_run_and_in_a_wait(rig: WorkerRig) -> None:
    summary = "one\ntwo\r\n\n  three\u2028four"
    rig.plan(claude_result(structured_output={"status": "done", "summary": summary}))
    path = rig.write_job(rig.job())
    done, waited = rig.cli(path), rig.cli("--wait", path)
    assert done.out == f"job-1 done {rig.status()['duration_s']} s one two three four\n"
    assert waited == done
    assert rig.status()["reason"] == summary


@pytest.mark.parametrize(
    ("encoding", "summary", "printed"),
    [("ascii", "a → b", "a \\u2192 b"), ("utf-8", "a \ud800 b", "a \\ud800 b")],
)
def test_a_character_the_terminal_cannot_encode_prints_as_its_escape(
    rig: WorkerRig, encoding: str, summary: str, printed: str
) -> None:
    rig.plan(claude_result(structured_output={"status": "done", "summary": summary}))
    path = rig.write_job(rig.job())
    env = {"PYTHONIOENCODING": encoding}
    done, waited = rig.cli(path, env=env), rig.cli("--wait", path, env=env)
    assert (done.code, done.err) == (0, "")
    assert done.out.endswith(f" s {printed}\n")
    assert waited == done
    assert rig.status()["reason"] == summary


@pytest.mark.parametrize(
    ("result", "state"), [({}, "done"), ({"usage": 5}, "failed")], ids=["done", "unexpected shape"]
)
def test_a_run_and_a_wait_whose_terminal_is_gone_still_report_the_result(
    rig: WorkerRig, result: dict[str, Any], state: str
) -> None:
    rig.plan(claude_result(**result), hold_last_line=True)
    path = rig.write_job(rig.job())
    runner, waiter = rig.start(path), rig.start("--wait", path)
    for process in (runner, waiter):
        assert process.stdout and process.stderr
        process.stdout.close()
        process.stderr.close()
    (rig.root / "release").touch()
    assert (runner.wait(timeout=10), waiter.wait(timeout=10)) == (0, 0)
    assert rig.status()["state"] == state


def test_stdout_that_is_not_json_fails_and_is_kept(rig: WorkerRig) -> None:
    text = "Error: unknown option --permission-prompts\n"
    status = rig.run(rig.job(), text, stderr="see --help", exit=1)
    assert (status["state"], status["exit"]) == ("failed", 1)
    assert "unknown option --permission-prompts" in status["reason"]
    assert "see --help" in status["reason"]
    assert (rig.out_dir / "job-1.raw.json").read_text() == text


def test_a_result_of_an_unexpected_shape_fails_and_is_kept(rig: WorkerRig) -> None:
    status = rig.run(rig.job(), claude_result(usage=5))
    assert (status["state"], status["harness"], status["exit"]) == ("failed", "claude", None)
    assert json.loads((rig.out_dir / "job-1.raw.json").read_text())["usage"] == 5


def test_a_missing_cli_fails_with_its_name_and_no_flags(rig: WorkerRig) -> None:
    done = rig.cli(rig.write_job(rig.job()), env={"PATH": "/usr/bin:/bin"})
    status = rig.status()
    assert (done.code, status["state"], status["exit"]) == (0, "failed", None)
    assert "could not start claude" in status["reason"]
    assert "argv_flags" not in status


def test_a_status_file_that_cannot_be_written_exits_2_and_leaves_no_temporary_file(
    rig: WorkerRig,
) -> None:
    rig.plan(claude_result(), mkdir=str(rig.out_dir / "job-1.status.json"))
    done = rig.cli(rig.write_job(rig.job()))
    assert (done.code, done.out) == (2, "")
    assert "job-1.status.json" in done.err
    assert rig.files() == ["job-1.raw.json", "job-1.status.json", "job-1.stderr.txt"]


@pytest.mark.parametrize(
    ("harness", "fields", "message"),
    [
        ("claude", {"access": "auto"}, "access auto"),
        ("claude", {"cwd": ...}, "missing cwd"),
        ("claude", {"cwd": None}, "cwd"),
        ("claude", {"model": ""}, "model"),
        ("codex", {}, "harness codex"),
        ("claude", {"brief": "/nowhere/gone.md"}, "gone.md"),
        ("claude", {"schema_path": "/nowhere/gone.json"}, "gone.json"),
        ("claude", {"effort": "max"}, "effort max"),
        ("antigravity", {"model": "gemini-4-neon-high"}, "gemini-4-neon-high"),
        ("claude", {"allow": "Read"}, "allow"),
        ("claude", {"allow": [1]}, "allow"),
        ("claude", {"timeout_s": None}, "timeout_s"),
        ("claude", {"timeout_s": "600"}, "timeout_s"),
        ("claude", {"timeout_s": True}, "timeout_s"),
        ("claude", {"timeout_s": 0}, "timeout_s"),
        ("claude", {"max_turns": 1.5}, "max_turns"),
        ("claude", {"max_turns": True}, "max_turns"),
        ("claude", {"max_turns": 0}, "max_turns"),
        ("omp", {"max_cost_usd": 0}, "max_cost_usd"),
        ("omp", {"max_cost_usd": "1"}, "max_cost_usd"),
        ("claude", {"plugin_dir": 7}, "plugin_dir"),
        ("claude", {"trim_claude": "false"}, "trim_claude"),
        ("claude", {"skip_quota_check": None}, "skip_quota_check"),
        ("claude", {"review": "yes"}, "review"),
    ],
)
def test_a_bad_job_that_names_an_id_and_out_dir_ends_failed_and_starts_no_cli(
    rig: WorkerRig, harness: str, fields: dict[str, Any], message: str
) -> None:
    done = rig.cli(rig.write_job(rig.job(harness, **fields)))
    status = rig.status()
    assert (done.code, status["state"], status["exit"]) == (0, "failed", None)
    assert message in done.err
    assert message in status["reason"]
    assert rig.files() == ["job-1.status.json"]
    assert rig.calls() == []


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
        ({"out_dir": None}, "out_dir"),
    ],
)
def test_a_job_without_a_usable_id_or_out_dir_exits_2_and_writes_nothing(
    rig: WorkerRig, job: Any, message: str
) -> None:
    text = job if isinstance(job, str) else rig.job(**job)
    done = rig.cli(rig.write_job(text))
    assert (done.code, done.out) == (2, "")
    assert done.err.startswith("worker.py: ")
    assert message in done.err
    assert done.err.count("\n") == 1
    assert (rig.files(), rig.calls()) == ([], [])
    assert not list(rig.root.rglob("*.status.json"))


def test_an_out_dir_that_is_a_file_exits_2(rig: WorkerRig) -> None:
    rig.out_dir.write_text("a file")
    done = rig.cli(rig.write_job(rig.job()))
    assert (done.code, done.out, rig.calls()) == (2, "", [])
    assert str(rig.out_dir) in done.err


@pytest.mark.parametrize("args", [[], ["a.json", "b.json"], ["--wait"], ["--check-quota"]])
def test_a_command_line_of_no_known_form_exits_2(rig: WorkerRig, args: list[str]) -> None:
    done = rig.cli(*args)
    assert (done.code, done.out) == (2, "")
    assert done.err


def test_the_usage_line_names_the_three_forms(rig: WorkerRig) -> None:
    err = rig.cli().err
    for form in ("[--pane] <job.json>", "--wait <job.json>", "--check-quota <agy model id>"):
        assert form in err


def quota(rig: WorkerRig, model: str, usage: str | None) -> dict[str, Any]:
    rig.plan(usage=usage)
    done = rig.cli("--check-quota", model)
    assert (done.code, done.err) == (0, "")
    report: dict[str, Any] = json.loads(done.out)
    return report


def test_check_quota_prints_the_models_pool_as_json(rig: WorkerRig) -> None:
    assert quota(rig, "gemini-4-hydrogen-low", USAGE) == {
        "model": "gemini-4-hydrogen-low",
        "available": True,
        "group": "Gemini Models",
        "buckets": [
            {
                "id": "gemini-weekly",
                "remaining_fraction": 0.24418920278549194,
                "reset_time": "2026-12-17T03:53:50Z",
            },
            {
                "id": "gemini-5h",
                "remaining_fraction": 0.3175433874130249,
                "reset_time": "2026-12-11T04:53:50Z",
            },
        ],
        "check": "ok",
        "reason": "",
    }
    assert [call["argv"] for call in rig.calls()] == [["usage", "--output-format", "json"]]


@pytest.mark.parametrize(
    ("model", "empty", "available", "reason"),
    [
        ("gemini-4-neon-xhigh", {"gemini_5h": 0}, False, GEMINI_5H_EMPTY),
        (
            "gemini-4-neon-xhigh",
            {"gemini_weekly": 0},
            False,
            "gemini-weekly at 0%, resets 2026-12-17T03:53:50Z",
        ),
        ("claude-opus-5-5-high", {"3p_5h": 0}, False, "3p-5h at 0%, resets no reset shown"),
        ("gpt-7-low", {"3p_5h": 0}, False, "3p-5h at 0%, resets no reset shown"),
        ("gemini-4-neon-xhigh", {"3p_5h": 0}, True, ""),
        ("claude-opus-5-5-high", {"gemini_5h": 0}, True, ""),
    ],
)
def test_an_empty_bucket_makes_only_its_own_pool_unavailable(
    rig: WorkerRig, model: str, empty: dict[str, float], available: bool, reason: str
) -> None:
    report = quota(rig, model, usage_with(**empty))
    assert (report["available"], report["reason"]) == (available, reason)
    assert report["check"] == ("ok" if available else "exhausted")


def without_group(name: str) -> str:
    usage = json.loads(USAGE)
    data = usage["command"]["data"]
    data["groups"] = [group for group in data["groups"] if group["name"] != name]
    return json.dumps(usage)


@pytest.mark.parametrize(
    ("model", "usage", "check", "reason"),
    [
        ("orchestrator-argon", USAGE, "unknown-model", "orchestrator-argon"),
        ("gemini-4-neon-high", None, "unreadable", "unreadable"),
        ("gemini-4-neon-high", '{"status": "SUCCESS"}', "unreadable", "unreadable"),
        (
            "gemini-4-neon-high",
            USAGE.replace("remaining_fraction", "left"),
            "unreadable",
            "unreadable",
        ),
        ("gemini-4-neon-high", without_group("Gemini Models"), "unreadable", "no Gemini Models"),
    ],
)
def test_a_quota_that_cannot_be_read_never_blocks(
    rig: WorkerRig, model: str, usage: str | None, check: str, reason: str
) -> None:
    report = quota(rig, model, usage)
    assert (report["available"], report["check"]) == (True, check)
    assert reason in report["reason"]


def test_an_empty_pool_blocks_an_antigravity_job_before_agy_starts(rig: WorkerRig) -> None:
    empty = usage_with(gemini_5h=0)
    job = rig.job("antigravity", skip_quota_check=False)
    status = rig.run(job, agy_result(), usage=empty)
    assert (status["state"], status["exit"]) == ("blocked", None)
    assert status["quota_check"] == "exhausted"
    assert status["reason"] == f"agy quota: {GEMINI_5H_EMPTY}"
    assert [call["argv"][0] for call in rig.calls()] == ["usage"]
    assert rig.files() == ["job-1.status.json"]


@pytest.mark.parametrize(("usage", "check"), [(USAGE, "ok"), (None, "unreadable")])
def test_a_pool_with_room_or_an_unreadable_one_runs_the_job(
    rig: WorkerRig, usage: str | None, check: str
) -> None:
    status = rig.run(rig.job("antigravity", skip_quota_check=False), agy_result(), usage=usage)
    assert (status["state"], status["quota_check"]) == ("done", check)


def test_a_skipped_quota_check_reads_no_usage_and_runs_the_job(rig: WorkerRig) -> None:
    empty = usage_with(gemini_5h=0)
    status = rig.run(rig.job("antigravity", skip_quota_check=True), agy_result(), usage=empty)
    assert (status["state"], status["quota_check"]) == ("done", "skipped")
    assert [call["argv"][0] for call in rig.calls()] == ["-p"]


@pytest.mark.parametrize("brief", [BRIEF, "x" * 128_001], ids=["short brief", "oversized brief"])
def test_a_claude_model_on_the_antigravity_harness_is_blocked_and_starts_nothing(
    rig: WorkerRig, brief: str
) -> None:
    rig.brief.write_text(brief)
    job = rig.job("antigravity", model="claude-sonnet-5-5", skip_quota_check=False)
    status = rig.run(job, agy_result(), usage=USAGE)
    assert (status["state"], status["exit"]) == ("blocked", None)
    assert "claude-sonnet-5-5" in status["reason"]
    assert "harness claude" in status["reason"]
    assert not status.keys() & {"quota_check", "argv_flags"}
    assert (rig.calls(), rig.files()) == ([], ["job-1.status.json"])


ANSWERS: dict[str, Any] = {
    "claude": claude_result(),
    "antigravity": agy_result(),
    "omp": omp_stream(*omp_answer()),
}
HOSTS = WORKER.parent / "hosts"


@pytest.mark.parametrize("harness", ANSWERS)
@pytest.mark.parametrize("place", ORCA)
def test_in_orca_only_a_review_starts_a_cli(rig: WorkerRig, place: str, harness: str) -> None:
    rig.env |= ORCA[place]
    fields = {"skip_quota_check": False} if harness == "antigravity" else {}
    rig.plan(ANSWERS[harness], usage=USAGE)
    printed = rig.cli(rig.write_job(rig.job(harness, **fields))).out
    status = rig.status("job-1")
    assert (status["state"], status["exit"]) == ("blocked", None)
    assert not status.keys() & {"quota_check", "argv_flags"}
    assert (rig.calls(), rig.files()) == ([], ["job-1.status.json"])
    if place != "bot":
        page = HOSTS / "orca-worker.md"
        cli = "agy" if harness == "antigravity" else harness
        start = f"read hosts/{page.name} and start the {cli} CLI in its own terminal."
    elif harness != "omp":
        page = HOSTS / "orca-bot-start.md"
        start = f"read hosts/{page.name} and run `orca orchestration worker-start`."
    else:
        page = None
        start = "a bot chat starts no omp worker, so take the role's next alternative."
    assert f"in Orca, {start} " in printed
    assert "a code review whose verdict counts there, with the job field review" in status["reason"]
    if page:
        assert page.is_file()
        assert status["reason"].endswith(str(page))
    assert BOT_TOKEN not in status["reason"]

    review = rig.run(rig.job(harness, review=True, **fields), ANSWERS[harness], usage=USAGE)
    assert review["state"] == "done"
    assert rig.calls()[-1]["env"]["HSTACK_WORKER"] == "1"


@pytest.mark.parametrize("harness", ANSWERS)
@pytest.mark.parametrize(
    "env",
    [dict.fromkeys(set().union(*ORCA.values()), ""), {"ORCA_APP_VERSION": "1", "ORCA_CLI": "orca"}],
    ids=["empty variables", "other Orca variables"],
)
def test_a_session_that_orca_does_not_run_starts_every_job(
    rig: WorkerRig, env: dict[str, str], harness: str
) -> None:
    rig.env |= env
    assert rig.run(rig.job(harness), ANSWERS[harness])["state"] == "done"
    assert len(rig.calls()) == 1


@pytest.mark.parametrize(
    ("harness", "model", "named"),
    [
        ("antigravity", "claude-sonnet-5-5", "harness claude"),
        ("omp", "google/gemini-4-neon", "its own CLI"),
        ("omp", "deepseek", "<provider>/<model-id>"),
    ],
)
def test_in_orca_a_wrong_model_is_still_the_first_reason(
    rig: WorkerRig, harness: str, model: str, named: str
) -> None:
    outside = rig.run(rig.job(harness, model=model))
    rig.env |= ORCA["pane"]
    inside = rig.run(rig.job(harness, model=model))
    assert (inside["state"], inside["reason"]) == (outside["state"], outside["reason"])
    assert named in inside["reason"]
    assert rig.calls() == []


def test_in_orca_a_long_agy_brief_is_no_reason_to_shorten_it(rig: WorkerRig) -> None:
    """Only the argument that this runner passes has the limit. In a terminal agy reads the file."""
    rig.brief.write_text("x" * 128_001)
    rig.env |= ORCA["pane"]
    status = rig.run(rig.job("antigravity"))
    assert (status["state"], rig.calls()) == ("blocked", [])
    assert "orca-worker.md" in status["reason"]
    status = rig.run(rig.job("antigravity", review=True))
    assert (status["state"], rig.calls()) == ("failed", [])
    assert "128000-byte limit" in status["reason"]


@pytest.mark.parametrize("place", ORCA)
def test_the_other_commands_work_in_orca(rig: WorkerRig, place: str) -> None:
    rig.env |= ORCA[place]
    rig.plan(usage=USAGE)
    path = rig.write_job(rig.job("omp"))
    done, waited = rig.cli(path), rig.cli("--wait", path)
    assert (done.code, waited.code, waited.out) == (0, 0, done.out)
    assert done.out.startswith("job-1 blocked ")
    quota = rig.cli("--check-quota", "gemini-4-neon-high")
    assert json.loads(quota.out)["check"] == "ok"
    assert rig.cli("--help").out == help_text()
