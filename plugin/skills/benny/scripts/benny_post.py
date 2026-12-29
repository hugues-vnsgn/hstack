"""Bring one judged report to its end: a ticket if the bug is new, and one reply in its thread. No model runs here.

Each outside write has the same shape. Save the intent, write, save the result. A run that finds an intent looks for
the result first, because the run before it may have died in between.
"""
from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass
import json
import re
import time

import benny_slack
from benny_slack import (RATE_LIMIT, Place, RateLimited, ReplyRefused, Slack, SlackRefused, SlackUnclear,
                         Thread)
from benny_store import Refused, Report, State, Store, Unfinished
import benny_tracker
from benny_tracker import GhUnclear

SETTLE_S = 60  # A slow request can still land this long after its intent.
MAX_AGE_S = 24 * 3600
ADDED_LATER = "<added when it is filed>"
BY_ANOTHER_RUN = "Another run's reply links the ticket of this report"


class Gone(Unfinished):
    """The first message of the thread was deleted."""


class Answered(Unfinished):
    """The thread holds a verdict that this report did not send, such as one from a second state folder."""

    def __init__(self, verdicts: list[dict]) -> None:
        super().__init__("The thread already has a verdict of benny")
        self.verdicts = verdicts

    def linking(self, url: str) -> str:
        """The ts of the verdict that links the ticket at url, or nothing."""
        link = re.compile(re.escape(url) + r"(?!\d)")
        return next((message["ts"] for message in self.verdicts if url and link.search(message["text"])), "")


class TooEarly(Unfinished):
    """The last write may still land, so the row keeps the reason of that write."""


@dataclass(frozen=True)
class Allowed:
    """What the machine file says about tickets."""
    tracker_write: bool
    repo: str  # Where a new ticket goes, or nothing.
    public_ok: bool


@dataclass(frozen=True)
class Write:
    name: str
    intended: State
    done: State
    look: Callable[[], dict | None]  # What an earlier try left there, as changes to the row.
    check: Callable[[], None]  # Raises when the write must not happen now.
    send: Callable[[], dict]


def settle(store: Store, report: Report) -> tuple[Report, float]:
    """The seconds in which the last write may still land. After a clock that went back, they start again."""
    now = time.time()
    if report.intent_at > now:
        report = store.move(report, report.state, intent_at=int(now))
    return report, 0 if report.certain else report.intent_at + SETTLE_S - now


def check_never_filed(store: Store, report: Report) -> None:
    """Raise unless the ticket that an earlier post began is not there and can no longer arrive."""
    report, left = settle(store, report)
    if benny_tracker.find(json.loads(report.verdict)["repo"], report.key, report.intent_at):
        raise Refused("the ticket of this report was filed. Run post, which ends the report")
    if left > 0:
        raise TooEarly(f"The ticket may still arrive from the run before. Run triage again in {left:.0f} seconds")


def finished_reply(report: Report) -> tuple[str, str]:
    """The reply with the ticket in it, and the one link in it."""
    verdict = json.loads(report.verdict)
    before, found, after = verdict["reply"].rpartition(ADDED_LATER)
    if verdict["repo"] and found:
        return before + report.ticket_url + after, report.ticket_url
    return verdict["reply"], verdict["link"]


@dataclass
class Posting:
    store: Store
    slack: Slack
    place: Place
    allowed: Allowed
    report: Report

    def run(self) -> Report:
        steps = {State.JUDGED: self.start, State.TICKET_INTENDED: self.file, State.TICKETED: self.answer,
                 State.REPLY_INTENDED: self.answer, State.UNDO_INTENDED: self.undo}
        try:
            while step := steps.get(self.report.state):
                step()
        except TooEarly:
            raise
        except (Refused, Unfinished) as error:
            if self.report.state != State.UNDO_INTENDED:  # There the row keeps the reason of the undo.
                self.report = self.store.note(self.report, str(error))
            raise
        return self.report

    def start(self) -> None:
        self.check_age()
        self.file() if json.loads(self.report.verdict)["repo"] else self.answer()

    def check_age(self) -> None:
        """Only before the first write, because a report with a write behind it must end, however old it is."""
        if time.time() - self.report.judged_at > MAX_AGE_S:
            raise Refused("the verdict is older than 24 hours. Run triage again")

    def check_repo(self) -> None:
        """public_ok speaks only of the repository that the machine file names now."""
        if json.loads(self.report.verdict)["repo"] not in ("", self.allowed.repo):
            raise Refused("the machine file no longer allows the ticket that this verdict shows. Run triage again")

    def file(self) -> None:
        verdict = json.loads(self.report.verdict)

        def look() -> dict | None:
            url = benny_tracker.find(verdict["repo"], self.report.key, self.report.intent_at)
            return {"ticket_url": url, "reason": verdict["earlier"]} if url else None

        def check() -> None:
            self.check_repo()
            if not (self.allowed.public_ok or benny_tracker.is_private(verdict["repo"])):
                raise Refused(public(verdict["repo"]))
            newer = benny_tracker.opened_after(verdict["repo"], verdict["newest"])
            if newer:
                raise Refused(f"{newer[0]} was opened after the triage, and it may be about the same problem. "
                              "Run triage again")
            self.check_thread()

        self.write(Write(
            "The ticket", State.TICKET_INTENDED, State.TICKETED, look, check,
            lambda: {"ticket_url": benny_tracker.create(verdict["repo"], verdict["title"], verdict["body"]),
                     "reason": verdict["earlier"]}))

    def answer(self) -> None:
        text, link = finished_reply(self.report)
        earlier = json.loads(self.report.verdict)["earlier"]

        def look() -> dict | None:
            if self.report.certain:  # The own reply never arrived, so a verdict there is another run's.
                return None
            found = self.slack.verdicts_in(self.slack.thread(self.place))
            return {"reply_ts": found[0]["ts"], "reason": earlier} if found else None

        try:
            self.write(Write(
                "The reply", State.REPLY_INTENDED, State.REPLIED, look, self.check_thread,
                lambda: {"reply_ts": self.slack.reply(self.report.channel, self.report.ts, text, link),
                         "reason": earlier}))
        except (Gone, ReplyRefused, Answered) as error:
            # A verdict that arrives while the own reply is still unclear can be that reply. The next run looks.
            if self.report.state == State.JUDGED or isinstance(error, Answered) and not self.report.certain:
                raise
            ts = error.linking(self.report.ticket_url) if isinstance(error, Answered) else ""
            if ts:
                self.report = self.store.move(self.report, State.REPLIED, certain=1, reply_ts=ts, reason=BY_ANOTHER_RUN)
            else:
                self.report = self.store.move(self.report, State.UNDO_INTENDED, certain=1, reason=str(error))

    def undo(self) -> None:
        url = self.report.ticket_url
        if not url:
            self.report = self.store.move(self.report, State.UNDONE)
            return

        def send() -> dict:
            benny_tracker.close(url)
            return {}

        self.write(Write("The end of the ticket", State.UNDO_INTENDED, State.UNDONE,
                         lambda: {} if benny_tracker.is_closed(url) else None, self.check_tracker, send))

    def write(self, write: Write) -> None:
        if self.report.state == write.intended:
            self.report, left = settle(self.store, self.report)
            found = write.look()
            if found is not None:
                self.report = self.store.move(self.report, write.done, certain=1, **found)
                return
            if left > 0:
                raise TooEarly(f"{write.name} may still arrive from the run before. Run post again in "
                               f"{left:.0f} seconds")

        def attempt() -> dict:
            write.check()
            self.report = self.store.move(self.report, write.intended, intent_at=int(time.time()), certain=0)
            try:
                return write.send()
            except RateLimited:
                self.report = self.store.move(self.report, write.intended, certain=1)
                raise
            except (SlackUnclear, GhUnclear) as error:
                found = write.look()
                if found is None:
                    raise Unfinished(f"{error}. {write.name} is not there yet. Run post again in {SETTLE_S} "
                                     "seconds") from None
                return found

        try:
            changes = benny_slack.patiently(attempt)
        except SlackRefused as error:
            if error.code == RATE_LIMIT:
                state = "Nothing was posted" if self.report.certain else f"{write.name} may be there already"
                raise Unfinished(f"{error}. {state}. Run post again later") from None
            raise
        self.report = self.store.move(self.report, write.done, certain=1, **changes)

    def check_tracker(self) -> None:
        if not self.allowed.tracker_write:
            raise Refused("allow.tracker_write is off in the machine file")

    def check_thread(self) -> None:
        read_unanswered(self.slack, self.place)


def read_unanswered(slack: Slack, place: Place) -> Thread:
    """The thread, if a reply still belongs there."""
    thread = slack.thread(place)
    if thread.gone:
        raise Gone("The first message of the thread is gone")
    verdicts = slack.verdicts_in(thread)
    if verdicts:
        raise Answered(verdicts)
    return thread


def public(repo: str) -> str:
    return (f"{repo} is public, and a ticket there would publish the Slack report. Use a private repository, or set "
            "tracker.public_ok in the machine file")
