"""The only file of benny that talks to Slack. It reads one thread and can write one thing: a reply in that thread."""
from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass, field
import http.client
import json
import re
import time
from typing import TypeVar
import urllib.error
import urllib.parse
import urllib.request

from benny_store import Refused, Unfinished

API = "https://slack.com/api/"  # It receives the token, so no option and no variable changes it.
TIMEOUT_S = 30
RATE_TRIES = 4
RATE_WAIT_S = 60
PAGE = 200
PAGES = 20
MARKER_START = "[benny:"
# After one of these, Slack may have done a part of the work.
MAYBE_DONE = {"internal_error", "fatal_error", "service_unavailable", "request_timeout"}
RATE_LIMIT = "ratelimited"
RATE_LIMITS = {RATE_LIMIT, "rate_limited"}
FROM_PEOPLE = {None, "file_share", "me_message", "thread_broadcast"}  # The subtypes of a person's message.
PERMALINK = re.compile(r"https://([a-z0-9][a-z0-9-]*\.slack\.com)/archives/([CG][A-Z0-9]+)/p(\d{10})(\d{6})")
# How the fallback of a forwarded message starts: its date and its author.
FORWARDED = re.compile(r"^\[[^\]\n]*\d:\d\d [AP]M\] [^:\n]*: ")
UNREADABLE = "[benny could not read this message, because it has no text]"
REPLY_LINK = "this link names a reply. Copy the link of the first message of its thread"

T = TypeVar("T")


class SlackUnclear(Unfinished):
    """No answer that proves anything. A write may have landed."""


class SlackRefused(Unfinished):
    """Slack said no, so nothing was written."""

    def __init__(self, method: str, code: str) -> None:
        super().__init__(f"Slack answered {method} with {code}")
        self.method, self.code = method, code


class RateLimited(SlackRefused):
    """Slack said not now."""

    def __init__(self, method: str, wait_s: int) -> None:
        super().__init__(method, RATE_LIMIT)
        self.wait_s = wait_s


class ReplyRefused(SlackRefused):
    """Slack said no to the reply itself, and not because of a rate limit."""


@dataclass(frozen=True)
class Place:
    """The first message of a thread."""
    host: str
    channel: str
    ts: str
    permalink: str


@dataclass(frozen=True)
class Thread:
    gone: bool  # The first message was deleted.
    messages: tuple[dict, ...] = ()


def read_permalink(url: str) -> Place:
    link, _, query = url.strip().partition("?")
    found = PERMALINK.fullmatch(link)
    if not found:
        raise Refused("--permalink takes the link of one Slack message, such as "
                      "https://<workspace>.slack.com/archives/<channel>/p<16 digits>")
    host, channel, seconds, micros = found.groups()
    ts = f"{seconds}.{micros}"
    if urllib.parse.parse_qs(query).get("thread_ts", [ts]) != [ts]:
        raise Refused(REPLY_LINK)
    return Place(host, channel, ts, link)


def patiently(attempt: Callable[[], T]) -> T:
    """Repeat an attempt after a rate limit, a few times and within RATE_WAIT_S."""
    tries, waited = 0, 0
    while True:
        try:
            return attempt()
        except RateLimited as limit:
            tries, waited = tries + 1, waited + limit.wait_s
            if tries == RATE_TRIES or waited > RATE_WAIT_S:
                raise SlackRefused(limit.method, limit.code) from None
            time.sleep(limit.wait_s)


class NoRedirect(urllib.request.HTTPRedirectHandler):
    """urllib would send the token on to the new address."""

    def redirect_request(self, *_: object) -> None:
        return None


OPENER = urllib.request.build_opener(NoRedirect)


@dataclass(frozen=True)
class Slack:
    token: str = field(repr=False)
    user_id: str = ""
    bot_id: str = ""

    def call(self, method: str, data: bytes, content_type: str) -> dict:
        request = urllib.request.Request(API + method, data, {
            "Authorization": f"Bearer {self.token}", "Content-Type": f"{content_type}; charset=utf-8"})
        try:
            try:
                response = OPENER.open(request, timeout=TIMEOUT_S)
            except urllib.error.HTTPError as error:
                response = error
            with response:
                status, wait, raw = response.status, response.headers.get("Retry-After") or "", response.read()
        except (OSError, http.client.HTTPException):
            raise SlackUnclear(f"Slack gave no complete answer to {method}") from None
        if status == 429:
            raise RateLimited(method, int(wait) if wait.isdecimal() else 1)
        try:
            answer = json.loads(raw)
        except ValueError:
            answer = None
        if not isinstance(answer, dict) or 300 <= status < 400 or status >= 500:
            raise SlackUnclear(f"Slack gave no clear answer to {method}: HTTP {status}")
        code = answer.get("error")
        if answer.get("ok") is True:
            return answer
        if answer.get("ok") is not False or not isinstance(code, str) or code in MAYBE_DONE:
            raise SlackUnclear(f"Slack gave no clear answer to {method}: {code}")
        raise RateLimited(method, 1) if code in RATE_LIMITS else SlackRefused(method, code)

    def read(self, method: str, **fields: str | int) -> dict:
        data = urllib.parse.urlencode(fields).encode()
        return patiently(lambda: self.call(method, data, "application/x-www-form-urlencoded"))

    def thread(self, place: Place) -> Thread:
        messages: dict[str, dict] = {}  # By ts, because Slack can repeat the first message on each page.
        cursor = ""
        for _ in range(PAGES):
            try:
                page = self.read("conversations.replies", channel=place.channel, ts=place.ts, limit=PAGE,
                                 **({"cursor": cursor} if cursor else {}))
            except SlackRefused as error:
                if error.code == "thread_not_found":
                    return Thread(gone=True)
                raise
            if not isinstance(page.get("messages"), list):
                raise SlackUnclear("Slack answered conversations.replies without messages")
            messages.update((message["ts"], message) for message in page["messages"])
            cursor = (page.get("response_metadata") or {}).get("next_cursor") or ""
            if not cursor:
                break
        else:
            raise Unfinished(f"The thread has more than {PAGE * PAGES} messages, so benny cannot read all of it")
        first = next(iter(messages.values()), {})
        if place.ts in messages and messages[place.ts].get("thread_ts", place.ts) != place.ts:
            raise Refused(REPLY_LINK)
        return Thread(first.get("ts") != place.ts or first.get("subtype") == "tombstone", tuple(messages.values()))

    def is_ours(self, message: dict) -> bool:
        return message.get("bot_id") == self.bot_id or message.get("user") == self.user_id

    def verdict_in(self, thread: Thread) -> str:
        """The ts of our own verdict, or nothing. A person who quotes a marker does not count."""
        return next((message["ts"] for message in thread.messages
                     if self.is_ours(message) and MARKER_START in message.get("text", "")), "")

    def reply(self, channel: str, thread_ts: str, text: str, link: str) -> str:
        """Post text in the thread, and return its ts. Of the whole text, only link becomes a link."""
        if not channel or not thread_ts:
            raise Refused("a reply needs a channel and a thread, because benny never posts in the channel itself")
        try:
            answer = self.call("chat.postMessage", json.dumps({
                "channel": channel, "thread_ts": thread_ts, "reply_broadcast": False, "unfurl_links": False,
                "unfurl_media": False, "blocks": rich_text(text, link), "text": escape(text)}).encode(),
                "application/json")
        except RateLimited:
            raise
        except SlackRefused as error:
            raise ReplyRefused(error.method, error.code) from None
        if not isinstance(answer.get("ts"), str):
            raise SlackUnclear("Slack answered chat.postMessage without a ts")
        return answer["ts"]


def connect(token: str, team_id: str, host: str) -> Slack:
    """Slack with this token, after a check that it is a bot in the workspace of the link."""
    identity = Slack(token).read("auth.test")
    if identity.get("team_id") != team_id:
        raise Refused("the token belongs to another workspace than slack.team_id")
    if urllib.parse.urlsplit(identity.get("url") or "").hostname != host:
        raise Refused(f"the token belongs to another workspace than the link, {host}")
    if not (identity.get("user_id") and identity.get("bot_id")):
        raise Refused("the token belongs to no bot")
    return Slack(token, identity["user_id"], identity["bot_id"])


def rich_text(text: str, link: str) -> list[dict]:
    """Slack shows a text element as it is, so a name such as linear.app or @here stays plain text."""
    before, found, after = text.rpartition(link) if link else ("", "", text)
    elements = [{"type": "text", "text": before}, {"type": "link", "url": found}, {"type": "text", "text": after}]
    return [{"type": "rich_text", "elements": [{
        "type": "rich_text_section", "elements": [part for part in elements if part.get("text") or part.get("url")]}]}]


def escape(text: str) -> str:
    return text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


def show_reference(found: re.Match[str]) -> str:
    """What <...> in a message stands for, without a name or an id of a person."""
    target, _, label = found[1].partition("|")
    if target.startswith(("@", "!subteam^")):
        return "@someone"
    if target.startswith("#"):
        return f"#{label or 'a-channel'}"
    if target.startswith("!"):
        return f"@{target[1:]}" if target in ("!here", "!channel", "!everyone") else label
    return f"{label} ({target})" if label and label != target else target


def unescape(text: str) -> str:
    text = re.sub(r"<([^<>]*)>", show_reference, text)
    return text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")


def read_attachment(attachment: dict) -> str:
    """The words of a forwarded message. Only the fallback names its author."""
    text = attachment.get("text") or ""
    if not text.strip():
        text = FORWARDED.sub("", attachment.get("fallback") or "")
        for name in filter(None, map(attachment.get, ("author_name", "author_subname"))):
            text = re.sub(rf"(?<!\w){re.escape(name)}(?!\w)", "@someone", text)
    return f"Attached text: {unescape(text)}" if text.strip() else ""


def read_text(message: dict) -> str:
    """What a person wrote or forwarded, and the names of the files that came with it."""
    files = [f"[Attachment that you cannot open: {file.get('mimetype') or 'unknown type'}, "
             f"{' '.join((file.get('name') or 'no name').split())}]" for file in message.get("files") or ()]
    # JSON can hold half of a surrogate pair, which no file takes.
    parts = (unescape(message.get("text") or ""), *map(read_attachment, message.get("attachments") or ()), *files)
    return "\n".join(part for part in parts if part.strip()).encode("utf-8", "replace").decode()


def read_report(slack: Slack, thread: Thread) -> str:
    """The first message and the replies of people, in order, without their names."""
    first, *replies = thread.messages
    people = [message for message in replies
              if "bot_id" not in message and message.get("subtype") in FROM_PEOPLE and not slack.is_ours(message)]
    texts = [read_text(message) for message in (first, *people)]
    if not any(texts):
        raise Refused("benny could not read the report, because no message of the thread has text")
    first_text, *others = [text or UNREADABLE for text in texts]
    return "\n\n".join((first_text, *(f"Reply {number}:\n{text}" for number, text in enumerate(others, 1))))
