"""The only file of benny that starts gh. For reports from Slack it lists, creates and closes issues."""
from __future__ import annotations

from dataclasses import dataclass
from datetime import datetime
import json
from pathlib import Path
import re
import subprocess

from benny_store import Refused, Unfinished

GH_TIMEOUT_S = 30
LISTED = 100
DEEPEST = 1_000  # Ten requests, only when the newest hundred cannot tell.
CLOCK_SLACK_S = 300  # How far this machine's clock may be from GitHub's.
LONGEST_TICKS = 20
EVIDENCE_CHARS = 8_000  # GitHub takes 65,536 characters, and a report has up to 50,000.
ISSUE_URL = re.compile(r"https://[^\s<>|&]+/issues/\d+")


class GhUnclear(Unfinished):
    """gh proved nothing. A write may have landed, because gh can fail after it created the issue."""


class GhRefused(GhUnclear):
    """GitHub answered with an error of the 4xx kind, so nothing landed."""


@dataclass(frozen=True)
class Ticket:
    number: int
    title: str
    body: str
    url: str


def gh(*args: str, stdin: str = "", cwd: Path | None = None) -> str:
    name = f"gh {args[0]} {args[1]}"
    try:
        done = subprocess.run(["gh", *args], input=stdin, capture_output=True, encoding="utf-8", errors="replace",
                              timeout=GH_TIMEOUT_S, cwd=cwd)
    except FileNotFoundError:
        raise Refused("benny needs gh for GitHub, and gh is not on PATH") from None
    except subprocess.TimeoutExpired:
        raise GhUnclear(f"{name} did not end in {GH_TIMEOUT_S} seconds") from None
    if done.returncode:
        kind = GhRefused if re.search(r"\(HTTP 4(?!08)\d\d\)", done.stderr) else GhUnclear
        raise kind(f"{name} ended with exit code {done.returncode}. {done.stderr.strip()[:500]}")
    return done.stdout.strip()


def read(*args: str, **options: str | Path) -> object:
    try:
        return json.loads(gh(*args, **options))
    except ValueError:
        raise GhUnclear(f"gh {args[0]} {args[1]} printed no JSON") from None


def newest(repo: str, state: str, fields: str, limit: int = LISTED) -> list[dict]:
    return read("issue", "list", "--repo", repo, "--state", state, "--limit", str(limit), "--json", fields)


def open_tickets(repo: str) -> list[Ticket]:
    return [Ticket(**issue) for issue in newest(repo, "open", "number,title,body,url")]


def opened_after(repo: str, number: int) -> list[str]:
    """The URLs of the open tickets that are newer than the ticket with this number."""
    return [issue["url"] for issue in newest(repo, "open", "number,url") if issue["number"] > number]


def is_private(repo: str) -> bool:
    return read("repo", "view", repo, "--json", "visibility")["visibility"] in ("PRIVATE", "INTERNAL")


def hidden(key: str) -> str:
    return f"<!-- benny:{key} -->"


def find(repo: str, key: str, since: int) -> str:
    """The URL of the ticket that holds key, or nothing when none was created after since."""
    # Without --search, because GitHub's search index lags behind the issues.
    for limit in (LISTED, DEEPEST):
        issues = newest(repo, "all", "url,body,createdAt", limit)
        found = [issue["url"] for issue in issues if hidden(key) in issue["body"]]
        if found:
            return found[-1]
        if len(issues) < limit or created_at(issues[-1]) <= since - CLOCK_SLACK_S:
            return ""
    raise Unfinished(f"{repo} has {DEEPEST} newer issues, so benny cannot tell whether it filed the ticket. "
                     f"Look for {hidden(key)} in the text of its issues")


def created_at(issue: dict) -> float:
    return datetime.fromisoformat(issue["createdAt"]).timestamp()


def create(repo: str, title: str, body: str) -> str:
    out = gh("issue", "create", "--repo", repo, "--title", title, "--body-file", "-", stdin=body)
    url = out.splitlines()[-1] if out else ""
    if not ISSUE_URL.fullmatch(url):
        raise GhUnclear("gh issue create printed no URL of an issue")
    return url


def is_closed(url: str) -> bool:
    return read("issue", "view", url, "--json", "state")["state"] == "CLOSED"


def close(url: str) -> None:
    gh("issue", "close", url, "--reason", "not planned")


def block(text: str) -> str:
    """Text in a code fence that it cannot end, so that @name and #12 in it notify nobody.

    A fence as long as a stranger's longest run of backticks could make the ticket too long for GitHub.
    """
    text = re.sub("`{%d,}" % LONGEST_TICKS, "`" * LONGEST_TICKS, text)
    ticks = "`" * max(3, 1 + max(map(len, re.findall(r"`+", text)), default=0))
    return f"{ticks}text\n{text}\n{ticks}"


def write_body(finding: str, evidence: tuple[str, ...], revision: str, report: str, permalink: str, key: str) -> str:
    listed = "\n".join(evidence)[:EVIDENCE_CHARS]
    return "\n\n".join((
        block(finding), f"Reported in Slack: {permalink}", f"Evidence, at revision {revision}:",
        block(listed or "none"), "The report:", block(report), hidden(key))) + "\n"
