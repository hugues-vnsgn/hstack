"""A Slack that answers on 127.0.0.1 and does wrong what a test asks for."""

import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any
from urllib.parse import parse_qs

TOKEN = "xoxb-made-up-token-for-tests"
BOT = {"user": "UBENNY", "bot_id": "BBENNY"}
CHANNEL = "C1"
PARENT = "1700000000.000100"


class FakeSlack:
    """`faults` holds what each method does wrong, one entry per call. After that it answers well.

    An entry is a Slack error code, or one of: 429, 500, 500-after, cut, cut-after, half-after,
    slow-after and redirect. `-after` means that a message was posted before the answer broke.
    """

    def __init__(self) -> None:
        self.identity: dict[str, Any] = {
            "url": "https://acme.slack.com/",
            "team_id": "T1",
            "user_id": BOT["user"],
            "bot_id": BOT["bot_id"],
        }
        self.messages: list[dict[str, Any]] = []
        self.faults: dict[str, list[str]] = {}
        self.always: dict[str, str] = {}
        self.calls: list[tuple[str, dict[str, Any]]] = []
        self.strays: list[str] = []
        self.page = 1000
        self.delay = 0.0
        self.slow = 1.0
        self.retry_after = "0"
        self.lock = threading.Lock()
        self.say("Removing the last item breaks the page.", user="UREPORTER")
        self.server = self._listen(self._api)
        self.elsewhere = self._listen(self._stray)
        self.url = f"http://127.0.0.1:{self.server.server_port}/api/"

    def say(self, text: str, **fields: Any) -> dict[str, Any]:
        ts = f"1700000000.{100 + len(self.messages):06d}"
        message = {"type": "message", "ts": ts, "thread_ts": PARENT, "text": text, **fields}
        self.messages.append(message)
        return message

    def replies(self) -> list[dict[str, Any]]:
        return [m for m in self.messages if m.get("bot_id") == BOT["bot_id"]]

    def posts(self) -> list[dict[str, Any]]:
        return [fields for method, fields in self.calls if method == "chat.postMessage"]

    def close(self) -> None:
        for server in (self.server, self.elsewhere):
            server.shutdown()
            server.server_close()

    def _listen(self, answer: Any) -> ThreadingHTTPServer:
        class Handler(BaseHTTPRequestHandler):
            def do_POST(self) -> None:
                answer(self)

            do_GET = do_POST

            def log_message(self, *_: Any) -> None:
                pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, args=(0.01,), daemon=True).start()
        return server

    def _stray(self, request: BaseHTTPRequestHandler) -> None:
        self.strays.append(str(request.headers.get("Authorization")))
        self._answer(request, 200, {"ok": True, "ts": "1.1", "messages": []})

    def _api(self, request: BaseHTTPRequestHandler) -> None:
        raw = request.rfile.read(int(request.headers.get("Content-Length") or 0)).decode()
        if "json" in str(request.headers.get("Content-Type")):
            fields = json.loads(raw)
        else:
            fields = {name: values[0] for name, values in parse_qs(raw).items()}
        method = request.path.removeprefix("/api/")
        with self.lock:
            self.calls.append((method, fields))
            queue = self.faults.get(method) or []
            fault = queue.pop(0) if queue else self.always.get(method, "")
        if request.headers.get("Authorization") != f"Bearer {TOKEN}":
            return self._answer(request, 200, {"ok": False, "error": "invalid_auth"})
        time.sleep(self.delay)
        answer: dict[str, Any] = {"ok": True}
        if not fault or fault.endswith("-after"):
            with self.lock:
                answer |= self._do(method, fields)
        match fault.removesuffix("-after"):
            case "":
                self._answer(request, 200, answer)
            case "slow":
                time.sleep(self.slow)
                self._answer(request, 200, answer)
            case "429":
                limited = {"ok": False, "error": "ratelimited"}
                self._answer(request, 429, limited, {"Retry-After": self.retry_after})
            case "500":
                self._answer(request, 500, {"ok": False, "error": "server_error"})
            case "cut":
                request.close_connection = True
            case "half":
                self._answer(request, 200, json.dumps(answer)[:-5])
            case "redirect":
                place = f"http://127.0.0.1:{self.elsewhere.server_port}/api/{method}"
                # urllib follows a 302 after a POST, with the same Authorization header.
                self._answer(request, 302, "", {"Location": place})
            case code:
                self._answer(request, 200, {"ok": False, "error": code})

    def _do(self, method: str, fields: dict[str, Any]) -> dict[str, Any]:
        match method:
            case "auth.test":
                return self.identity
            case "conversations.replies" | "chat.postMessage" if fields["channel"] != CHANNEL:
                return {"ok": False, "error": "channel_not_found"}
            case "conversations.replies":
                known = [m for m in self.messages if m["ts"] == fields["ts"]]
                if not known:
                    return {"ok": False, "error": "thread_not_found"}
                thread = self.messages if fields["ts"] == PARENT else known
                if len(self.messages) == 1:  # Slack names the thread only once it has a reply.
                    thread = [{k: v for k, v in thread[0].items() if k != "thread_ts"}]
                start = int(fields.get("cursor") or 0)
                end = start + self.page
                more = {"next_cursor": str(end)} if end < len(thread) else {"next_cursor": ""}
                shown = thread[:1] * bool(start) + thread[start:end]
                return {"messages": shown, "response_metadata": more}
            case "chat.postMessage":
                if fields["thread_ts"] not in [m["ts"] for m in self.messages]:
                    return {"ok": False, "error": "thread_not_found"}
                message = self.say(fields["text"], blocks=fields["blocks"], **BOT)
                return {"channel": fields["channel"], "ts": message["ts"], "message": message}
        return {"ok": False, "error": "unknown_method"}

    @staticmethod
    def _answer(
        request: BaseHTTPRequestHandler,
        status: int,
        body: dict[str, Any] | str,
        headers: dict[str, str] | None = None,
    ) -> None:
        raw = (body if isinstance(body, str) else json.dumps(body)).encode()
        try:
            request.send_response(status)
            for name, value in {"Content-Length": str(len(raw)), **(headers or {})}.items():
                request.send_header(name, value)
            request.end_headers()
            request.wfile.write(raw)
        except OSError:
            pass  # The caller did not wait for this answer.
