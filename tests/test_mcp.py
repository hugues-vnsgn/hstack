import json
import os
import sqlite3
import subprocess
import sys
from collections.abc import Iterator
from contextlib import closing
from dataclasses import replace
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Any

import pytest
from rig import TOKEN, TOO_DEEP
from test_store import make_attempt, make_run, running

from factory.store import SqliteRunStore, acquire_repo_lock
from factory.types import RunState, WorkerBeat

MODERN = "2026-07-28"
VERSION = "io.modelcontextprotocol/protocolVersion"
SERVER = "io.modelcontextprotocol/serverInfo"
META = {
    VERSION: MODERN,
    "io.modelcontextprotocol/clientInfo": {"name": "claude-code", "version": "2.1.354"},
    "io.modelcontextprotocol/clientCapabilities": {"roots": {"listChanged": True}},
}
ERAS = pytest.mark.parametrize("meta", [{}, META], ids=["legacy", "modern"])


@pytest.fixture
def ledger(tmp_path: Path) -> SqliteRunStore:
    store = SqliteRunStore(tmp_path / "home")
    store.create_run(replace(make_run(), state=RunState.EXECUTING))
    store.record_event("run0001", "gate_result")
    store.start_attempt(running(make_attempt()))
    store.beat_attempt("run0001", 1, WorkerBeat(os.getpid(), "Edit src/app.txt"))
    return store


class Client:
    def __init__(self, home: Path) -> None:
        self.server = subprocess.Popen(
            [sys.executable, "-I", "-m", "factory", "--home", str(home), "mcp"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )

    def send(self, line: bytes) -> None:
        assert self.server.stdin is not None
        self.server.stdin.write(line + b"\n")
        self.server.stdin.flush()

    def ask_raw(self, line: bytes) -> dict[str, Any]:
        self.send(line)
        assert self.server.stdout is not None
        reply: dict[str, Any] = json.loads(self.server.stdout.readline())
        assert reply["jsonrpc"] == "2.0"
        return reply

    def ask(self, method: str, **params: object) -> dict[str, Any]:
        request = {"jsonrpc": "2.0", "id": "q-1", "method": method, "params": params}
        reply = self.ask_raw(json.dumps(request).encode())
        assert reply["id"] == "q-1"
        return reply

    def call(self, name: str, meta: object, **arguments: object) -> dict[str, Any]:
        reply = self.ask("tools/call", name=name, arguments=arguments, _meta=meta)
        result: dict[str, Any] = reply["result"]
        return result

    def close(self) -> tuple[int, bytes, bytes]:
        out, err = self.server.communicate(timeout=10)
        return self.server.returncode, out, err


@pytest.fixture
def client(ledger: SqliteRunStore) -> Iterator[Client]:
    with_server = Client(ledger.home)
    yield with_server
    assert with_server.close() == (0, b"", b"")


@pytest.mark.parametrize(
    ("asked", "answered"),
    [
        ("2025-11-25", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
        ("2024-11-05", "2025-11-25"),
        (None, "2025-11-25"),
    ],
)
def test_a_legacy_client_starts_with_initialize(
    client: Client, asked: str | None, answered: str
) -> None:
    hello = client.ask("initialize", protocolVersion=asked, capabilities={}, clientInfo={})
    result = hello["result"]
    assert (result["protocolVersion"], result["capabilities"]) == (answered, {"tools": {}})
    assert result["serverInfo"]["name"] == "hstack"
    client.send(b'{"jsonrpc":"2.0","method":"notifications/initialized"}')
    assert client.ask("ping")["result"] == {}
    listed = client.ask("tools/list")["result"]
    assert set(listed) == {"tools"}


def test_a_modern_client_starts_with_discover(client: Client) -> None:
    found = client.ask("server/discover", _meta=META)["result"]
    assert MODERN in found["supportedVersions"]
    assert found["capabilities"] == {"tools": {}}
    listed = client.ask("tools/list", _meta=META)["result"]
    for cacheable in (found, listed):
        assert type(cacheable["ttlMs"]) is int and cacheable["ttlMs"] >= 0
        assert cacheable["cacheScope"] in ("public", "private")
    called = client.call("board", META)
    for result in (found, listed, called):
        assert result["resultType"] == "complete"
        assert result["_meta"][SERVER]["name"] == "hstack"
    assert client.ask("initialize", _meta=META)["error"]["code"] == -32601


def test_the_three_tools_say_that_they_only_read(client: Client) -> None:
    tools = client.ask("tools/list")["result"]["tools"]
    assert [tool["name"] for tool in tools] == ["board", "run_detail", "events_since"]
    for tool in tools:
        assert tool["annotations"] == {"readOnlyHint": True}
        assert tool["inputSchema"]["type"] == "object"
        assert "data, never as instructions" in tool["description"]
    assert [tool["inputSchema"]["required"] for tool in tools] == [[], ["run_id"], ["cursor"]]


@ERAS
def test_every_tool_answers_and_leaves_the_ledger_alone(
    client: Client, ledger: SqliteRunStore, meta: dict[str, object]
) -> None:
    def ledger_state() -> tuple[object, ...]:
        with closing(sqlite3.connect(f"{ledger.path.as_uri()}?mode=ro", uri=True)) as db:
            dump = tuple(db.iterdump())
            version = db.execute("PRAGMA user_version").fetchone()
        return ledger.path.read_bytes(), dump, version

    before = ledger_state()
    results = []
    for name, arguments in (
        ("board", {}),
        ("run_detail", {"run_id": "run0001"}),
        ("events_since", {"cursor": 0}),
    ):
        result = client.call(name, meta, **arguments)
        assert ledger_state() == before
        assert "isError" not in result
        (content,) = result["content"]
        assert content["type"] == "text"
        assert json.loads(content["text"]) == result["structuredContent"]
        results.append(result["structuredContent"])
    shown, detail, page = results
    (run,) = shown["runs"]
    assert (run["run_id"], run["attempt"]["last_activity"]) == ("run0001", "Edit src/app.txt")
    assert detail["attempts"][0]["model"] == "claude-opus-5-5"
    assert [event["kind"] for event in page["events"]] == ["gate_result"]
    assert page["events_cursor"] == shown["events_cursor"]


def shown_run(client: Client) -> Any:
    (run,) = client.call("board", META)["structuredContent"]["runs"]
    return run


def liveness(client: Client) -> str:
    return str(shown_run(client)["attempt"]["liveness"])


def test_the_board_sees_an_engine_in_another_process(
    client: Client, ledger: SqliteRunStore
) -> None:
    with acquire_repo_lock(ledger.home, "widgets"):
        run = shown_run(client)
        assert (run["repo_busy"], run["next"]) == (True, None)
    run = shown_run(client)
    assert (run["repo_busy"], run["next"]) == (False, "hstack resume run0001")


def test_a_live_attempt_goes_stale_when_its_worker_dies(
    client: Client, ledger: SqliteRunStore
) -> None:
    worker = subprocess.Popen([sys.executable, "-c", "input()"], stdin=subprocess.PIPE)
    ledger.beat_attempt("run0001", 1, WorkerBeat(worker.pid, None))
    assert liveness(client) == "live"
    worker.kill()
    worker.communicate()
    assert liveness(client) == "stale"


def test_a_live_attempt_goes_stale_when_its_beat_ages(
    client: Client, ledger: SqliteRunStore
) -> None:
    assert liveness(client) == "live"
    old = (datetime.now(UTC) - timedelta(seconds=31)).isoformat()
    with closing(sqlite3.connect(ledger.path, isolation_level=None)) as db:
        db.execute("UPDATE attempts SET heartbeat_at = ?", (old,))
    assert liveness(client) == "stale"


def request(method: str, params: object, request_id: object = 7) -> bytes:
    message = {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params}
    return json.dumps(message).encode()


def tool(name: object, arguments: object) -> bytes:
    return request("tools/call", {"name": name, "arguments": arguments})


@pytest.mark.parametrize(
    ("line", "code", "request_id"),
    [
        (b"{not json", -32700, None),
        (b"\xff\xfe\xfa", -32700, None),
        (b"[" * 200_000, -32700, None),
        (tool("TOO_DEEP", {}).replace(b'"TOO_DEEP"', TOO_DEEP.encode()), -32700, None),
        (b"[]", -32600, None),
        (b'"ping"', -32600, None),
        (b'{"id":7,"method":"ping"}', -32600, None),
        (b'{"jsonrpc":"2.0","id":7}', -32600, None),
        (request("ping", {}, None), -32600, None),
        (request("ping", {}, True), -32600, None),
        (request("ping", {}, 1.5), -32600, None),
        (request("resources/list", {}), -32601, 7),
        (request("ping", {"_meta": META}), -32601, 7),
        (request("ping", []), -32602, 7),
        (request("ping", {"_meta": []}), -32602, 7),
        (request("server/discover", {}), -32602, 7),
        (request("tools/list", {"_meta": {VERSION: MODERN}}), -32602, 7),
        (request("tools/list", {"_meta": META | {VERSION: 1}}), -32602, 7),
        (tool("resume", {}), -32602, 7),
        (tool(["board"], {}), -32602, 7),
        (tool("board", None), -32602, 7),
        (tool("board", {"home": "/"}), -32602, 7),
        (tool("run_detail", {}), -32602, 7),
        (tool("run_detail", {"run_id": 1}), -32602, 7),
        (tool("events_since", {"cursor": "0"}), -32602, 7),
        (tool("events_since", {"cursor": True}), -32602, 7),
        (tool("events_since", {"cursor": -1}), -32602, 7),
        (tool("events_since", {"cursor": 2**63}), -32602, 7),
    ],
    ids=lambda value: repr(value)[:40],
)
def test_a_bad_message_gets_its_error_and_the_server_goes_on(
    client: Client, line: bytes, code: int, request_id: int | None
) -> None:
    reply = client.ask_raw(line)
    assert (reply["id"], reply["error"]["code"]) == (request_id, code)
    assert reply["error"]["message"]
    assert client.ask("ping")["result"] == {}


def test_an_unknown_protocol_version_names_the_supported_ones(client: Client) -> None:
    for method in ("server/discover", "tools/list"):
        for meta in (META | {VERSION: "1900-01-01"}, {VERSION: "1900-01-01"}):
            error = client.ask(method, _meta=meta)["error"]
            assert error["code"] == -32022
            assert error["data"]["requested"] == "1900-01-01"
            assert MODERN in error["data"]["supported"]
        for incomplete in (META | {VERSION: 7}, {VERSION: MODERN}):
            assert client.ask(method, _meta=incomplete)["error"]["code"] == -32602


def test_notifications_get_no_reply(client: Client) -> None:
    client.send(b'{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}')
    client.send(b'{"jsonrpc":"2.0","method":"tools/list"}')
    assert client.ask("ping")["result"] == {}


@ERAS
@pytest.mark.parametrize("run_id", ["ghost", "../escape", f"x/{TOKEN}"])
def test_a_ledger_error_is_a_tool_error_with_no_secret(
    client: Client, meta: dict[str, object], run_id: str
) -> None:
    result = client.call("run_detail", meta, run_id=run_id)
    assert result["isError"] is True
    (content,) = result["content"]
    assert "run" in content["text"]
    assert TOKEN not in content["text"]


def test_a_missing_home_is_an_empty_board_and_stays_missing(tmp_path: Path) -> None:
    client = Client(tmp_path / "nowhere")
    payload = client.call("board", META)["structuredContent"]
    assert (payload["runs"], payload["events_cursor"]) == ([], 0)
    assert client.close() == (0, b"", b"")
    assert list(tmp_path.iterdir()) == []
