"""Read one GitHub issue, and post one reply in it. `gh` makes every request, as the user who is signed in.

No model runs here. A reply carries a hidden key, so a later run finds it and never posts it twice.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass, replace
import hashlib
import json
from pathlib import Path
import re
import time

from benny_store import Refused, Unfinished
from benny_tracker import GhRefused, GhUnclear, read

SETTLE_S = 60  # A slow request can still land this long after its intent.
MAX_AGE_S = 24 * 3600
PAGE = 100
PAGES = 10
PULLS = 30
PULL_BODY_CHARS = 300
PULL_FILES = 10
MARK = "<!-- benny:reply "
TRUSTED = {"OWNER", "MEMBER", "COLLABORATOR"}
ATTACHMENT = re.compile(r"https://(?:github\.com/(?:user-attachments/|[\w.-]+/[\w.-]+/(?:assets|files)/)|"
                        r"[\w-]+\.githubusercontent\.com/)")


@dataclass(frozen=True)
class Reply:
    key: str
    url: str


@dataclass(frozen=True)
class Issue:
    repo: str
    number: int
    url: str
    locked: bool
    report: str  # The title, the text and what people wrote below it.
    attachments: int
    replies: tuple[Reply, ...]  # What benny posted there before.

    @property
    def digest(self) -> str:
        return hashlib.sha256(self.report.encode(errors="replace")).hexdigest()


@dataclass(frozen=True)
class Fix:
    """A pull request that may fix the report."""
    number: int
    title: str
    body: str
    files: tuple[str, ...]
    merged_on: str  # A date, or nothing while it is open.

    @property
    def sentence(self) -> str:
        if self.merged_on:
            return f"#{self.number}, merged on {self.merged_on}, may already fix this."
        return f"#{self.number} is open and may fix this."


@dataclass(frozen=True)
class Draft:
    """The reply that the user saw, and how far its post is."""
    repo: str
    number: int
    url: str
    digest: str
    reply: str
    key: str
    judged_at: int
    author: str  # Who would post it.
    everyone: bool  # Everyone can read it there.
    intent_at: int = 0
    certain: bool = True  # False while the reply may still land.
    reply_url: str = ""


def find_repo(folder: Path) -> tuple[str, bool]:
    """The repository that `gh` uses in this folder, and whether everyone can read it."""
    found = read("repo", "view", "--json", "nameWithOwner,visibility,url", cwd=folder)
    if not found["url"].startswith("https://github.com/"):  # gh api would ask github.com for the same name.
        raise Refused(f"benny answers only issues on github.com, and this project is at {found['url']}")
    return found["nameWithOwner"], found["visibility"] == "PUBLIC"


def who() -> str:
    return read("api", "user")["login"]


def read_issue(repo: str, number: int, me: str) -> Issue:
    path = f"repos/{repo}/issues/{number}"
    try:
        issue = read("api", path)
    except GhRefused as error:
        raise Refused(f"cannot read issue {number} of {repo}. {error}") from None
    if issue.get("pull_request"):
        raise Refused(f"{number} is a pull request in {repo}, and benny answers only issues")
    comments: list[dict] = []
    for page in range(1, PAGES + 1):
        found = read("api", f"{path}/comments?per_page={PAGE}&page={page}")
        comments += found
        if len(found) < PAGE:
            break
    else:
        raise Refused(f"issue {number} has more than {PAGE * PAGES} comments")
    author = name_of(issue)
    replies, texts = [], [f"Title: {issue['title']}", f"State: {issue['state']}", "", quote(clean(issue["body"]))]
    for comment in comments:
        body = clean(comment["body"])
        trusted = comment["author_association"] in TRUSTED
        # A stranger who copies the mark must not keep benny silent.
        if MARK in body and (trusted or name_of(comment) == me):
            replies.append(Reply(body.rpartition(MARK)[2].partition(" ")[0], comment["html_url"]))
        elif (comment["user"] or {}).get("type") != "Bot":
            speaker = "the reporter" if name_of(comment) == author else "a maintainer" if trusted else "another person"
            texts += ["", f"Reply by {speaker}:", quote(body)]
    report = "\n".join(texts)
    return Issue(repo, number, issue["html_url"], bool(issue["locked"]), report, len(ATTACHMENT.findall(report)),
                 tuple(replies))


def name_of(post: dict) -> str:
    """The login, or nothing for a deleted account."""
    return (post["user"] or {}).get("login", "")


def clean(text: str | None) -> str:
    return (text or "").replace("\r\n", "\n").replace("\r", "\n").replace("\0", "").strip()


def quote(text: str) -> str:
    """The text without a line that looks like the start of somebody else's reply."""
    return re.sub(r"^(?=[^\S\n]*Reply by )", "> ", text, flags=re.I | re.M)


def read_fixes(repo: str) -> tuple[Fix, ...]:
    """The newest open and merged pull requests."""
    return tuple(
        Fix(pull["number"], pull["title"], pull["body"] or "", tuple(file["path"] for file in pull["files"]),
            (pull["mergedAt"] or "")[:10])
        for state in ("open", "merged")
        for pull in read("pr", "list", "--repo", repo, "--state", state, "--limit", str(PULLS), "--json",
                         "number,title,body,files,mergedAt"))


def markdown(text: str) -> str:
    """One line of plain text for GitHub. It keeps `code`, and names no person, issue or pull request.

    GitHub still sees a mention behind a backslash or an entity. Only something between the sign and the name stops it,
    and between two dollar signs, which mean math, not even that. So each dollar sign gets its own element.
    """
    parts = re.split(r"(?<![`\\])(`[^`\\]+`)(?!`)", text)
    for at in range(0, len(parts), 2):
        part = parts[at].replace("`", "'").replace("&", "&amp;")
        part = re.sub(r"([\\*_\[\]<>~|])", r"\\\1", part).replace("$", "<span>$</span>")
        parts[at] = re.sub(r"@(?=\w)|#(?=\w)|\bGH-(?=\d)", r"\g<0><!-- -->", part, flags=re.I)
    return "".join(parts)


def look(issue: Issue, draft: Draft) -> str:
    return next((reply.url for reply in issue.replies if reply.key == draft.key), "")


def save(file: Path, draft: Draft) -> Draft:
    part = file.with_suffix(".part")
    part.write_text(json.dumps(asdict(draft), indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    part.replace(file)
    return draft


def load(file: Path) -> Draft:
    try:
        return Draft(**json.loads(file.read_text(encoding="utf-8")))
    except (OSError, ValueError, TypeError):
        raise Refused(f"there is no saved reply in {file.parent}. Run triage first") from None


def post(file: Path) -> Draft:
    """Post the saved reply, or find it where an earlier run left it. The caller holds the project's lock.

    `file` is `<run>/issue.json`, next to the other runs of the project.
    """
    draft = load(file)
    if draft.reply_url:
        return draft
    now = int(time.time())  # Before the look, so a reply that lands during a slow look is not missed.
    try:
        me = who()
        issue = read_issue(draft.repo, draft.number, me)
    except (Refused, Unfinished) as error:
        if draft.certain:
            raise
        raise Unfinished(f"{error}. The reply may be there already. Run post again in {SETTLE_S} seconds") from None
    landed = look(issue, draft)
    if landed:
        return save(file, replace(draft, certain=True, reply_url=landed))
    for other in file.parent.parent.glob(f"*/{file.name}"):  # Another verdict's reply can still land here too.
        try:
            sent = load(other)
        except Refused:  # Another version of benny wrote it.
            continue
        if sent.certain or (sent.repo, sent.number) != (draft.repo, draft.number):
            continue
        if sent.intent_at > now:  # The clock went back.
            sent = save(other, replace(sent, intent_at=now))
        left = sent.intent_at + SETTLE_S - now
        if left > 0:
            raise Unfinished(f"A reply may still arrive from the run before. Run post again in {left} seconds")
    check(issue, draft, now)
    if me != draft.author:
        raise Refused(f"gh is signed in as {me} now, and the user saw a reply by {draft.author}. Run triage again")
    if not draft.everyone and read("repo", "view", draft.repo, "--json", "visibility")["visibility"] == "PUBLIC":
        raise Refused("everyone can read this repository now. Run triage again")
    draft = save(file, replace(draft, intent_at=int(time.time()), certain=False))
    try:
        url = read("api", f"repos/{draft.repo}/issues/{draft.number}/comments", "--method", "POST", "--input", "-",
                   stdin=json.dumps({"body": f"{draft.reply}\n\n{MARK}{draft.key} -->"}))["html_url"]
    except GhRefused as error:
        save(file, replace(draft, certain=True))
        raise Unfinished(f"{error}. Nothing was posted") from None
    except GhUnclear as error:
        try:
            url = look(read_issue(draft.repo, draft.number, me), draft)
        except (Refused, Unfinished):
            url = ""
        if not url:
            raise Unfinished(f"{error}. The reply may still arrive. Run post again in {SETTLE_S} seconds") from None
    return save(file, replace(draft, certain=True, reply_url=url))


def check(issue: Issue, draft: Draft, now: int) -> None:
    """Raise when the reply no longer belongs there."""
    if issue.replies:
        raise Refused(answered(issue))
    if issue.digest != draft.digest:
        raise Refused("the issue changed after the triage. Run triage again")
    if issue.locked:
        raise Refused("the issue is locked")
    if now - draft.judged_at > MAX_AGE_S:
        raise Refused("the verdict is older than 24 hours. Run triage again")


def answered(issue: Issue) -> str:
    return f"benny already answered this issue: {issue.replies[0].url}"
