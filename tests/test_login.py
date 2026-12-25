import json
from pathlib import Path
from typing import Any

import pytest
from rig import Rig, claude_only, git, make_rig, write_python_stub, write_stub

from factory import drivers
from factory.engine import resume_run, run_work_item
from factory.types import RunRecord, RunState

S = RunState
GOOD = "hello world\n"
BAD = "hello BROKEN world\n"
FIX_ROUND = [S.INTAKE, S.BASELINE_CHECKING, S.EXECUTING, S.DIFF_GATE, S.TIER1_CHECKING, S.EXECUTING]

START = {"lasts": 100, "refusal": {"api_error": "oauth_refresh_store_refused"}}

SANDBOX_STUB = """shift 3
export IN_SANDBOX=1
exec "$@"
"""

# The login lasts for `workers` workers. Only a claude outside the sandbox can save a new one.
CLAUDE_STUB = """import json, os, sys, time
from pathlib import Path

plan_path = Path({plan!r})
plan = json.loads(plan_path.read_text())
argv, sandboxed = sys.argv[1:], "IN_SANDBOX" in os.environ
review = "--restricted" in argv
role = ("reviewer" if review else "builder") if sandboxed else "renewal"
call = {{"role": role, "argv": argv, "cwd": os.getcwd(), "env": dict(os.environ)}}
call |= {{"cwd_entries": os.listdir(), "stdin": sys.stdin.read()}}
with open({log!r}, "a", encoding="utf-8") as log:
    log.write(json.dumps(call) + "\\n")


def end(text, code=0, **fields):
    print(json.dumps({{"type": "result", "subtype": "success", "is_error": code != 0,
        "result": text, "total_cost_usd": 0.25, "num_turns": 1, "session_id": "s",
        "permission_denials": [], "api_error_status": None}} | fields))
    sys.exit(code)


if not sandboxed:
    if plan["renewal"] == "fails":
        print("Not logged in \\u00b7 Please run /login")
        sys.exit(1)
    if plan["renewal"] == "hangs":
        time.sleep(30)
    if plan["renewal"] == "works":
        plan_path.write_text(json.dumps(plan | {{"workers": plan["lasts"]}}))
    print("ok")
    sys.exit(0)
if plan["workers"] == 0:
    if not review:
        Path("src/half-done.txt").write_text("half")
    end("Failed to authenticate.", 1, **plan["refusal"])
plan["workers"] -= 1
if not review:
    Path("src/app.txt").write_text(plan["edits"].pop(0))
plan_path.write_text(json.dumps(plan))
verdict = {{"verdict": "PASS", "findings": [], "unchecked": []}}
end("done", structured_output=verdict if review else None)
"""


class Login:
    def __init__(self, rig: Rig) -> None:
        self.path = rig.tmp / "login.json"
        self.log = rig.tmp / "claude-calls.jsonl"

    def set(self, **fields: object) -> None:
        old = json.loads(self.path.read_text()) if self.path.exists() else START
        self.path.write_text(json.dumps(old | fields))

    def calls(self) -> list[dict[str, Any]]:
        return [json.loads(line) for line in self.log.read_text().splitlines()]

    def roles(self) -> list[str]:
        return [call["role"] for call in self.calls()]


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    rig = make_rig(tmp_path, monkeypatch)
    claude_only(rig)
    owner_home = rig.tmp / "owner-home"
    owner_home.mkdir()
    monkeypatch.setenv("HOME", str(owner_home))
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(rig.tmp / "another-login"))
    write_stub(rig.tmp / "sandbox-exec", SANDBOX_STUB)
    return rig


@pytest.fixture
def login(rig: Rig) -> Login:
    login = Login(rig)
    code = CLAUDE_STUB.format(plan=str(login.path), log=str(login.log))
    write_python_stub(rig.forge.toolchain / "claude", code)
    return login


def run(rig: Rig) -> RunRecord:
    return run_work_item(rig.spec(), hstack_home=rig.home)


def attempts(rig: Rig, record: RunRecord) -> list[tuple[str, str]]:
    return [(a.role, a.status) for a in rig.store.get_attempts(record.run_id)]


def states(rig: Rig, record: RunRecord) -> list[object]:
    return [e["to_state"] for e in rig.store.get_events(record.run_id) if e["kind"] == "transition"]


def test_a_run_that_starts_with_an_ended_login_renews_it_and_reaches_verified(
    rig: Rig, login: Login
) -> None:
    login.set(workers=0, renewal="works", edits=[GOOD])
    record = run(rig)
    assert (record.state, record.fix_rounds_used) == (S.VERIFIED, 0)
    assert login.roles() == ["builder", "renewal", "builder", "reviewer"]
    assert attempts(rig, record) == [
        ("builder", "blocked"),
        ("builder", "done"),
        ("verifier", "done"),
    ]
    changed = git(Path(record.clone_path), "diff", "--name-only", record.base_sha, "HEAD")
    assert changed.split() == ["src/app.txt", "src/half-done.txt"]


def test_the_renewal_uses_the_login_of_the_workers_and_no_folder_a_worker_can_write(
    rig: Rig, login: Login
) -> None:
    login.set(workers=0, renewal="works", edits=[GOOD])
    record = run(rig)
    worker, renewal, *_ = login.calls()
    own = {"IN_SANDBOX", "PWD", "SHLVL", "TMPDIR", "CLAUDE_CODE_TMPDIR"}
    shared = {key: value for key, value in worker["env"].items() if key not in own}
    assert {key: value for key, value in renewal["env"].items() if key not in own} == shared
    assert "CLAUDE_CONFIG_DIR" not in renewal["env"]
    assert renewal["cwd_entries"] == []
    for folder in (renewal["cwd"], renewal["env"]["TMPDIR"], renewal["env"]["CLAUDE_CODE_TMPDIR"]):
        assert not Path(folder).resolve().is_relative_to(rig.home)
        assert not Path(folder).resolve().is_relative_to(record.clone_path)
    assert "Greet the whole world" not in json.dumps([renewal["argv"], renewal["stdin"]])


@pytest.mark.parametrize(
    "refusal",
    [
        {"api_error": "oauth_refresh_store_refused"},
        {"api_error": "token_revoked", "api_error_status": 403},
    ],
)
def test_a_login_that_ends_in_a_fix_round_pauses_the_run_and_resume_keeps_the_first_change(
    rig: Rig, login: Login, refusal: dict[str, object]
) -> None:
    login.set(workers=1, renewal="fails", refusal=refusal, edits=[BAD, GOOD])
    paused = run(rig)
    assert states(rig, paused) == [*FIX_ROUND[1:], S.BLOCKED_BUILDER_QUOTA]
    assert login.roles() == ["builder", "builder", "renewal"]
    assert paused.fix_rounds_used == 1
    first = str(paused.head_sha)
    assert git(rig.mirror, "show", f"{first}:src/app.txt") == BAD.strip()
    assert "claude login" in str(paused.block_reason)
    assert "Not logged in" in str(paused.block_reason)

    login.set(workers=100)
    resumed = resume_run(paused.run_id, hstack_home=rig.home)
    assert (resumed.state, resumed.fix_rounds_used) == (S.VERIFIED, 1)
    assert login.roles()[3:] == ["builder", "reviewer"]
    assert "src/app.txt is BROKEN" in login.calls()[3]["stdin"]
    history = git(Path(resumed.clone_path), "rev-list", f"{resumed.base_sha}..HEAD").split()
    assert history == [resumed.head_sha, first]


def test_a_review_with_an_ended_login_is_asked_again_after_the_renewal(
    rig: Rig, login: Login
) -> None:
    login.set(workers=1, renewal="works", edits=[GOOD])
    record = run(rig)
    assert record.state is S.VERIFIED
    assert login.roles() == ["builder", "reviewer", "renewal", "reviewer"]


@pytest.mark.parametrize(
    ("renewal", "why"), [("fails", "Not logged in"), ("hangs", "claude did not exit within 5s")]
)
def test_a_review_that_cannot_get_a_login_pauses_and_resume_needs_no_new_builder(
    rig: Rig, login: Login, monkeypatch: pytest.MonkeyPatch, renewal: str, why: str
) -> None:
    if renewal == "hangs":
        monkeypatch.setattr(drivers, "LOGIN_RENEWAL_TIMEOUT_S", 5.0)
    login.set(workers=1, renewal=renewal, edits=[GOOD])
    paused = run(rig)
    assert paused.state is S.BLOCKED_VERIFIER_UNAVAILABLE
    assert why in str(paused.block_reason)
    login.set(workers=100)
    resumed = resume_run(paused.run_id, hstack_home=rig.home)
    assert (resumed.state, resumed.head_sha) == (S.VERIFIED, paused.head_sha)
    assert login.roles() == ["builder", "reviewer", "renewal", "reviewer"]


def test_a_worker_gets_one_renewal_per_start_of_the_run(rig: Rig, login: Login) -> None:
    login.set(workers=0, renewal="useless", edits=[GOOD])
    paused = run(rig)
    assert paused.state is S.BLOCKED_BUILDER_QUOTA
    assert login.roles() == ["builder", "renewal", "builder"]

    login.set(renewal="works")
    assert resume_run(paused.run_id, hstack_home=rig.home).state is S.VERIFIED
    assert login.roles()[3:] == ["builder", "renewal", "builder", "reviewer"]


def test_a_login_that_ends_twice_in_a_run_is_renewed_twice(rig: Rig, login: Login) -> None:
    login.set(workers=0, lasts=1, renewal="works", edits=[GOOD])
    assert run(rig).state is S.VERIFIED
    assert login.roles() == ["builder", "renewal", "builder", "reviewer", "renewal", "reviewer"]
