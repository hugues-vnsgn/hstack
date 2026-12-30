"""benny.py on a Slack thread: real programs, a Slack on 127.0.0.1 and a stand-in gh."""

import copy
import json
import re
import shlex
import shutil
import signal
import sqlite3
import subprocess
import sys
import time
from collections.abc import Iterator
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

import pytest
from fake_slack import BOT, PARENT, TOKEN, FakeSlack
from test_benny_triage import ANSWER, BENNY, CONFIG, SKILL, Benny
from worker_rig import OMP_MODEL, TESTS, Run, agy_result, omp_answer, omp_stream, wait_until

LINK = "https://acme.slack.com/archives/C1/p1700000000000100"
FIRST = "https://github.com/acme/shop/issues/1"
NO_TICKET = "No ticket was filed for this report."
MACHINE = """
schema_version = 1
[slack]
team_id = "T1"
channel_id = "C1"
token_command = ["/bin/cat", "{token}"]
[tracker]
repo = "acme/shop"
[allow]
models = ["claude-some"]
slack_reply = true
tracker_write = true
"""
# Runs benny.py with other constants. Each request, each started process and each SQL write is a
# point, found below benny's own code, so a new kind of write is a point too.
LAUNCH = """
import json, os, signal, sqlite3, sys
scripts, setup = sys.argv[1], json.loads(sys.argv[2])
sys.path.insert(0, scripts)
import benny, benny_post, benny_slack, benny_tracker
for name, value in setup["constants"].items():
    module, constant = name.split(".")
    getattr(sys.modules[module], constant)
    setattr(sys.modules[module], constant, value)
passed = 0
def point(name):
    global passed
    with open(setup["points"], "a") as log:
        log.write(name + "\\n")
    if passed == setup["kill_at"]:
        os.kill(os.getpid(), signal.SIGKILL)
    passed += 1
def sql(text):
    if not text.startswith(("SELECT", "PRAGMA user_version;")):
        point("sql " + text.split("(")[0].strip().replace("\\n", " ")[:60])
def hook(event, args):
    if event == "urllib.Request":
        point("request " + args[0].rpartition("/")[2])
    elif event == "subprocess.Popen":
        point("process " + " ".join(map(str, args[1][:3])))
def connect(*args, connect=sqlite3.connect, **options):
    db = connect(*args, **options)
    db.set_trace_callback(sql)
    return db
sys.addaudithook(hook)
sqlite3.connect = connect
sys.argv = ["benny.py", *sys.argv[3:]]
sys.exit(benny.main())
"""


class Desk(Benny):
    """A project whose reports come from Slack. The first run of `triage` saves a verdict."""

    def __init__(self, root: Path) -> None:
        super().__init__(root)
        # Only links that this rig made are on PATH, so the real gh is out of reach.
        for name in ("git", "ps"):
            (self.worker.bin / name).symlink_to(shutil.which(name) or name)
        self.config(CONFIG.replace("some-model", "claude-some"))
        self.constants: dict[str, float] = {}
        self.verdict = "none"  # The id that the last triage printed.
        self.desk(self.root / "desk")

    def desk(self, folder: Path) -> None:
        """An own Slack, an own tracker and an own state folder."""
        self.folder_of_desk = folder
        self.bin = folder / "bin"
        self.bin.mkdir(parents=True)
        self.state = folder / "state"
        self.state.mkdir(mode=0o700)
        self.slack = FakeSlack()
        self.tracker()
        gh = [sys.executable, "-I", "-S", str(TESTS / "fake_benny_gh.py"), str(folder)]
        (self.bin / "gh").write_text(f'#!/bin/sh\nexec {shlex.join(gh)} "$@"\n')
        (self.bin / "gh").chmod(0o755)
        self.env = {**self.env, "PATH": f"{self.bin}:{self.worker.bin}"}
        self.token = folder / "token"
        self.token.write_text(TOKEN + "\n")
        self.machine()

    def fork(self, name: str) -> "Desk":
        """The same judged report, with a new Slack and a new tracker."""
        other = copy.copy(self)
        other.desk(self.root / name)
        (other.state / "shop").mkdir()
        for file in (self.state / "shop").glob("*.sqlite"):
            shutil.copy(file, other.state / "shop")
        return other

    def machine(self, old: str = "", new: str = "") -> Path:
        assert old in MACHINE
        file = self.state / "shop.toml"
        file.write_text(MACHINE.replace(old, new).replace("{token}", str(self.token)))
        file.chmod(0o600)
        return file

    def tracker(self, issues: list[dict[str, Any]] | None = None, **state: Any) -> None:
        plan = {
            "issues": issues or [],
            "visibility": {"acme/shop": "PRIVATE"},
            "faults": {},
            "always": {},
        }
        (self.folder_of_desk / "gh.json").write_text(json.dumps({**plan, **state}))

    def issues(self) -> list[dict[str, Any]]:
        issues: list[dict[str, Any]] = json.loads(
            (self.folder_of_desk / "gh.json").read_text("utf-8")
        )["issues"]
        return issues

    def gh_calls(self, *command: str) -> list[dict[str, Any]]:
        log = self.folder_of_desk / "gh.jsonl"
        calls = [json.loads(line) for line in log.read_text("utf-8").splitlines()]
        return [call for call in calls if call["argv"][:2] == list(command) or not command]

    def argv(self, command: str, *args: str, kill_at: int = -1) -> list[str]:
        setup = {
            "constants": {"benny_slack.API": self.slack.url, **self.constants},
            "points": str(self.folder_of_desk / "points"),
            "kill_at": kill_at,
        }
        launch = [sys.executable, "-B", "-c", LAUNCH, str(BENNY.parent), json.dumps(setup)]
        return [*launch, *super().argv(command, *args)[3:]]

    def judge(self, link: str = LINK, **answer: Any) -> str:
        if answer:
            self.answers(("", answer))
        done = self.on("triage", link)
        assert done.code == 0, done.err
        self.verdict = done.out.split()[-1]
        return done.out

    def on(self, command: str, link: str = LINK) -> Run:
        """`triage` or `post`, for the verdict that the last triage printed."""
        done = self.run(command, *self.flags(command, link))
        assert "Traceback" not in done.err, done.err
        return done

    def flags(self, command: str, link: str = LINK) -> list[str]:
        verdict = ["--verdict", self.verdict] if command == "post" else []
        return ["--permalink", link, *verdict]

    def post(self, link: str = LINK) -> Run:
        return self.on("post", link)

    def wrote(self) -> bool:
        writes = ("create", "close", "edit", "comment", "reopen", "delete")
        log = self.folder_of_desk / "gh.jsonl"
        calls = self.gh_calls() if log.exists() else []
        return bool(self.slack.posts() or [c for c in calls if c["argv"][1] in writes])

    def status(self) -> str:
        done = self.run("status")
        assert done.code == 0, done.err
        return done.out

    def edit(self, change: str) -> None:
        with sqlite3.connect(self.state / "shop/reports.sqlite") as db:
            db.execute(f"UPDATE reports SET {change}")
        db.close()


@pytest.fixture
def desk(tmp_path: Path) -> Iterator[Desk]:
    desk = Desk(tmp_path)
    yield desk
    desk.slack.close()
    desk.worker.close()


def ticket(number: int, title: str = "Another problem", **fields: Any) -> dict[str, Any]:
    url = f"https://github.com/acme/shop/issues/{number}"
    made = {"createdAt": "2026-01-01T00:00:00Z", "state": "OPEN", "body": "It fails."}
    return {"number": number, "title": title, "url": url, **made, **fields}


# From the thread to the reply


def test_a_new_bug_gets_one_ticket_and_one_reply_as_the_user_saw_it(desk: Desk) -> None:
    out = desk.judge()
    assert not desk.wrote()
    seen = f"{ANSWER['finding']}\n\n  Ticket: <added when it is filed>\n\n  [benny:bug]\n"
    assert seen in out
    assert f"The ticket would go to acme/shop: {ANSWER['ticket_title']}" in out

    done = desk.post()
    assert done.code == 0, done.err
    [issue] = desk.issues()
    assert issue["title"] == ANSWER["ticket_title"]
    [sent] = desk.slack.posts()
    text = f"{ANSWER['finding']}\n\nTicket: {FIRST}\n\n[benny:bug]"
    [block] = sent.pop("blocks")
    assert sent == {
        "channel": "C1",
        "thread_ts": PARENT,
        "text": text,
        "reply_broadcast": False,
        "unfurl_links": False,
        "unfurl_media": False,
    }
    assert block["type"] == "rich_text"
    assert block["elements"][0]["elements"] == [
        {"type": "text", "text": f"{ANSWER['finding']}\n\nTicket: "},
        {"type": "link", "url": FIRST},
        {"type": "text", "text": "\n\n[benny:bug]"},
    ]
    assert desk.status().startswith(f"replied  {LINK}  ticket: {FIRST}")


def test_a_second_post_changes_nothing_and_shows_the_reply(desk: Desk) -> None:
    desk.judge()
    first, calls = desk.post(), len(desk.slack.calls)
    second = desk.post()
    assert (second.code, second.out) == (0, first.out)
    assert f"Ticket: {FIRST}" in second.out
    assert len(desk.slack.calls) == calls
    assert len(desk.issues()) == 1


def test_post_takes_only_the_verdict_that_the_user_saw(desk: Desk) -> None:
    printed = desk.judge().splitlines()[-1]
    folders = ["--repo", str(desk.repo), "--state", str(desk.state)]
    seen = ["--permalink", LINK, "--verdict", desk.verdict]
    assert shlex.split(printed) == [sys.executable, str(BENNY), "post", *folders, *seen]

    desk.judge(finding="Nobody saw this.")
    newer = desk.verdict
    done = desk.run("post", *seen)
    assert done.code == 2 and "--verdict" in done.err and newer not in done.err
    assert not desk.wrote()
    assert newer not in desk.status()
    assert desk.run("post", "--permalink", LINK).code == 2
    assert desk.post().code == 0
    assert desk.run("post", *seen).code == 2


def test_the_printed_post_command_keeps_the_config_that_was_named(desk: Desk) -> None:
    config = desk.folder / "other.toml"  # Beside its routing file.
    shutil.move(desk.folder / "config.toml", config)
    done = desk.run("triage", "--config", str(config), *desk.flags("triage"))
    assert done.code == 0, done.err
    command = shlex.split(done.out.splitlines()[-1])
    assert command[command.index("--config") + 1] == str(config)
    assert desk.run("post", *command[3:]).code == 0
    assert len(desk.slack.replies()) == 1


def test_the_ticket_quotes_strangers_only_inside_a_fence(desk: Desk) -> None:
    desk.slack.messages[0]["text"] = "It breaks, ask @octocat, see #12\n````\n@octocat"
    desk.judge(finding="The @octocat page fails.", evidence=["src/cart.js:2: ``` @octocat #12"])
    desk.post()
    [issue] = desk.issues()
    outside, fence = [], ""
    for line in issue["body"].splitlines():
        ticks = re.match(r"`{3,}", line)
        if not fence and ticks:
            fence = ticks[0]
        elif fence and line.startswith(fence) and not line.strip("`"):
            fence = ""  # As in GitHub, a longer run of backticks ends a fence too.
        elif not fence:
            outside.append(line)
    assert not fence
    assert "octocat" in issue["body"] and "octocat" not in "\n".join(outside)
    assert "#12" not in "\n".join(outside)
    assert f"Reported in Slack: {LINK}" in outside
    assert any(re.fullmatch(r"<!-- benny:[0-9a-f]{32} -->", line) for line in outside)
    assert desk.git("rev-parse", "main").strip() in issue["body"]


def test_the_reply_escapes_what_slack_would_parse(desk: Desk) -> None:
    desk.judge(finding="A <b> & linear.app fail.", clearly_broken=False)
    desk.post()
    [sent] = desk.slack.posts()
    assert sent["text"] == f"A &lt;b&gt; &amp; linear.app fail.\n\n{NO_TICKET}\n\n[benny:bug]"
    [text] = sent["blocks"][0]["elements"][0]["elements"]
    assert text == {
        "type": "text",
        "text": f"A <b> & linear.app fail.\n\n{NO_TICKET}\n\n[benny:bug]",
    }


@pytest.mark.parametrize(
    ("sure", "line"),
    [
        (True, "Ticket: https://github.com/acme/shop/issues/7"),
        (False, f"{NO_TICKET} It may be the same as https://github.com/acme/shop/issues/7"),
    ],
)
def test_a_known_problem_is_linked_and_files_nothing(desk: Desk, sure: bool, line: str) -> None:
    desk.tracker([ticket(7, "Cart goes blank"), ticket(8, state="CLOSED", title="Old")])
    out = desk.judge(same_ticket=7, same_ticket_sure=sure)
    assert f"  {line}\n" in out and "Would file a ticket: no" in out
    assert desk.post().code == 0
    assert len(desk.issues()) == 2
    [sent] = desk.slack.posts()
    assert sent["text"].splitlines()[-3] == line
    [linked] = [e for e in sent["blocks"][0]["elements"][0]["elements"] if e["type"] == "link"]
    assert linked["url"].endswith("/7")
    [seen] = desk.seen()
    assert "- 7: Cart goes blank. It fails.\n" in seen["brief"]
    assert "- 8: " not in seen["brief"]


def test_a_ticket_number_that_was_not_in_the_list_is_ignored(desk: Desk) -> None:
    out = desk.judge(same_ticket=99, same_ticket_sure=True)
    assert "ticket 99 is not in the list, so none was linked" in out
    assert "Would file a ticket: yes" in out


@pytest.mark.parametrize(
    "title", ["We will fix the cart.", "See https://x.example/1", "x" * 121, "[benny:other]", ""]
)
def test_a_title_that_the_reply_could_not_hold_gets_a_fixed_one(desk: Desk, title: str) -> None:
    desk.judge(ticket_title=title)
    desk.post()
    [issue] = desk.issues()
    assert issue["title"] == "Bug from a user's report"


def test_long_ticket_lists_and_a_long_thread_fit_the_brief(desk: Desk) -> None:
    desk.tracker([ticket(n, "\u8ca8" * 250, body="\u8ca8" * 900) for n in range(1, 151)])
    desk.slack.messages[0]["text"] = "It breaks. " * 4_000
    out = desk.judge()
    [seen] = desk.seen()
    listed = re.findall(r"^- (\d+): ", seen["brief"], re.M)
    assert listed[0] == "150" and 5 < len(listed) < 20
    assert len(seen["brief"].encode()) < 128_000
    assert f"Compared only with the {len(listed)} newest open tickets." in out


@pytest.mark.parametrize(("tickets", "cut"), [(99, False), (100, True)])
def test_a_list_that_may_be_cut_is_named(desk: Desk, tickets: int, cut: bool) -> None:
    desk.tracker([ticket(n, "x", body="") for n in range(1, tickets + 1)])
    assert ("Compared only with the 100 newest open tickets." in desk.judge()) is cut


# What the model gets


def test_the_model_reads_the_words_of_people_without_their_names(desk: Desk) -> None:
    slack = desk.slack
    slack.messages[0]["text"] = "<@U77|kim> saw a &lt;div&gt; &amp;amp; <https://x.example/a|this>"
    slack.messages[0]["files"] = [{"name": "shot\n1.png", "mimetype": "image/png", "id": "F1"}]
    slack.say("Me too, <!subteam^S1|@crew> in <#C9|help>", user="UOTHER", username="Jo Doe")
    slack.say("An old note of ours", **BOT)
    slack.say("A reminder", user="UAPP", bot_id="BAPP")
    slack.say("joined", user="UOTHER", subtype="channel_join")
    slack.page = 2
    desk.judge()
    [seen] = desk.seen()
    [report] = re.findall(r"^REPORT STARTS .+\n([^\0]+)^REPORT ENDS ", seen["brief"], re.M)
    assert report.splitlines() == [
        "@someone saw a <div> &amp; this (https://x.example/a)",
        "[Attachment that you cannot open: image/png, shot 1.png]",
        "",
        "Reply 1:",
        "Me too, @someone in #help",
    ]
    for secret in ("U77", "kim", "UREPORTER", "UOTHER", "Jo Doe", "S1", "crew", "F1"):
        assert secret not in seen["brief"]


def test_a_first_message_from_a_form_is_a_report(desk: Desk) -> None:
    desk.slack.messages[0] |= {"bot_id": "BFORM", "subtype": "bot_message"}
    desk.judge()
    [seen] = desk.seen()
    assert "\nRemoving the last item breaks the page.\n" in seen["brief"]


def test_the_model_reads_a_forwarded_message_without_its_author(desk: Desk) -> None:
    slack = desk.slack
    names = {"author_name": "Kim Poe", "author_subname": "kim", "author_id": "U77"}
    date = "[March 3rd, 2026 10:15 AM]"
    slack.messages[0] |= {
        "text": "",
        "attachments": [
            {**names, "text": "<@U77> sees &lt;b&gt; in", "fallback": f"{date} kim.p: x"},
            {**names, "fallback": f"{date} kim.p: Kim Poe (kim) sees kimchi: 0 USD"},
        ],
    }
    slack.say("See", user="UOTHER", attachments=[{"text": "TypeError: x"}])
    slack.say("", user="UOTHER", blocks=[{"type": "rich_text"}])
    desk.judge()
    [seen] = desk.seen()
    [report] = re.findall(r"^REPORT STARTS .+\n([^\0]+)^REPORT ENDS ", seen["brief"], re.M)
    assert report.splitlines() == [
        "Attached text: @someone sees <b> in",
        "Attached text: @someone (@someone) sees kimchi: 0 USD",
        "",
        "Reply 1:",
        "See",
        "Attached text: TypeError: x",
        "",
        "Reply 2:",
        "[benny could not read this message, because it has no text]",
    ]


def test_a_thread_without_any_text_is_not_judged(desk: Desk) -> None:
    desk.slack.messages[0] |= {"text": "", "blocks": [{"type": "rich_text"}]}
    done = desk.on("triage")
    assert done.code == 2 and "benny could not read" in done.err
    assert desk.seen() == []


def test_half_an_emoji_in_a_message_stops_nothing(desk: Desk) -> None:
    desk.slack.messages[0]["text"] = "It breaks \ud83d here."
    desk.judge()
    assert desk.post().code == 0
    assert "It breaks ? here." in desk.issues()[0]["body"]


def test_a_thread_too_long_to_read_is_not_judged(desk: Desk) -> None:
    for number in range(4):
        desk.slack.say(f"Me too {number}", user="UOTHER")
    desk.slack.page = 1
    desk.constants = {"benny_slack.PAGES": 4}
    done = desk.on("triage")
    assert done.code == 1 and "The thread has more than" in done.err
    assert desk.seen() == []
    desk.constants = {"benny_slack.PAGES": 5}
    desk.judge()


# Gate 1. A process that dies anywhere


@pytest.mark.parametrize(
    ("answer", "always", "wanted"),
    [
        ({}, {}, ("replied", ["OPEN"], 1)),
        ({"clearly_broken": False}, {}, ("replied", [], 1)),
        ({}, {"chat.postMessage": "restricted_action"}, ("undone", ["CLOSED"], 0)),
        (
            {"clearly_broken": False},
            {"chat.postMessage": "restricted_action"},
            ("undone", [], 0),
        ),
    ],
    ids=["ticket and reply", "reply", "ticket and refusal", "refusal"],
)
def test_a_kill_at_any_point_still_ends_with_one_ticket_and_one_reply(
    desk: Desk, answer: dict[str, Any], always: dict[str, str], wanted: tuple[str, list[str], int]
) -> None:
    desk.judge(**answer)
    desk.constants = {"benny_post.SETTLE_S": 0}

    def end(case: Desk) -> tuple[str, list[str], int]:
        states = [issue["state"] for issue in case.issues()]
        return case.status().split()[0], states, len(case.slack.replies())

    whole = desk.fork("whole")
    whole.slack.always = always
    assert whole.post().code == (0 if wanted[0] == "replied" else 1)
    points = (whole.folder_of_desk / "points").read_text().splitlines()
    assert end(whole) == wanted
    writes = {"request chat.postMessage"}
    writes |= {"process gh issue create"} if wanted[1] else set()
    writes |= {"process gh issue close"} if wanted[1] == ["CLOSED"] else set()
    assert writes <= set(points)
    assert sum("UPDATE" in point for point in points) >= 2

    def killed(index: int) -> tuple[str, list[str], int]:
        case = desk.fork(f"kill-{index}")
        case.slack.always = always
        try:
            argv = case.argv("post", *case.flags("post"), kill_at=index)
            first = subprocess.run(argv, env=case.env, capture_output=True, timeout=60)
            assert first.returncode == -signal.SIGKILL, (points[index], first.stderr)
            case.post()
            return end(case)
        finally:
            case.slack.close()

    with ThreadPoolExecutor(6) as pool:
        ends = list(pool.map(killed, range(len(points))))
    whole.slack.close()
    wrong = {point: found for point, found in zip(points, ends, strict=True) if found != wanted}
    assert wrong == {}


@pytest.mark.parametrize(
    ("write", "result"),
    [
        ("process gh issue create", "ticket_intended"),
        ("request chat.postMessage", "reply_intended"),
    ],
)
def test_a_write_that_may_still_land_is_not_sent_again_within_a_minute(
    desk: Desk, write: str, result: str
) -> None:
    desk.judge()
    whole = desk.fork("whole")
    whole.post()
    points = (whole.folder_of_desk / "points").read_text().splitlines()
    whole.slack.close()
    argv = desk.argv("post", *desk.flags("post"), kill_at=points.index(write))
    assert subprocess.run(argv, env=desk.env, capture_output=True).returncode == -signal.SIGKILL
    sent = (len(desk.issues()), len(desk.slack.posts()))

    done = desk.post()
    assert done.code == 1 and "may still arrive" in done.err
    assert (len(desk.issues()), len(desk.slack.posts())) == sent
    assert desk.status().startswith(result)

    desk.edit("intent_at = intent_at - 61")
    assert desk.post().code == 0
    assert (len(desk.issues()), len(desk.slack.replies())) == (1, 1)


@pytest.mark.parametrize(
    ("newer", "code", "why"),
    [(120, 2, "opened after the triage"), (1_000, 1, "1000 newer issues")],
)
def test_only_a_thousand_newer_issues_hide_whether_the_ticket_was_filed(
    desk: Desk, newer: int, code: int, why: str
) -> None:
    desk.judge()
    desk.tracker(always={"issue create": "fail"})
    assert desk.post().code == 1
    now = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    desk.tracker([ticket(n, createdAt=now) for n in range(1, newer + 1)])
    desk.edit("intent_at = intent_at - 61")
    done = desk.post()
    assert done.code == code
    assert why in done.err
    assert (len(desk.issues()), len(desk.slack.replies())) == (newer, 0)


def test_a_filed_ticket_below_a_hundred_newer_issues_is_found(desk: Desk) -> None:
    desk.judge()
    desk.tracker(faults={"issue create": ["fail-after"], "issue list": ["", "fail"]})
    assert desk.post().code == 1
    [filed] = desk.issues()
    desk.tracker([filed, *(ticket(n, createdAt=filed["createdAt"]) for n in range(2, 151))])
    desk.edit("intent_at = intent_at - 61")
    assert desk.post().code == 0
    assert len(desk.issues()) == 150
    assert filed["url"] in json.dumps(desk.slack.replies())


def test_a_clock_that_goes_back_makes_nobody_wait_longer_than_a_minute(desk: Desk) -> None:
    desk.judge()
    desk.slack.faults = {"chat.postMessage": ["500"]}
    assert desk.post().code == 1
    desk.edit("intent_at = intent_at + 3600")
    done = desk.post()
    [left] = re.findall(r"Run post again in (\d+) seconds", done.err)
    assert done.code == 1 and 50 <= int(left) <= 60
    desk.edit("intent_at = intent_at - 61")
    assert desk.post().code == 0
    assert (len(desk.issues()), len(desk.slack.replies())) == (1, 1)


def test_a_ticket_that_was_never_filed_lets_a_new_triage_judge_again(desk: Desk) -> None:
    desk.judge()
    desk.tracker(faults={"issue create": ["fail"]})
    assert desk.post().code == 1
    desk.edit("intent_at = intent_at + 3600")  # The clock went back.
    done = desk.on("triage")
    [left] = re.findall(r"may still arrive .+ Run triage again in (\d+) seconds", done.err)
    assert done.code == 1 and 50 <= int(left) <= 60
    assert len(desk.seen()) == 1
    desk.edit("intent_at = intent_at - 61")
    desk.judge(finding="The total is wrong.")
    assert desk.status().startswith("judged")
    assert desk.post().code == 0
    [issue] = desk.issues()
    assert issue["body"].startswith("```text\nThe total is wrong.\n```\n")
    assert len(desk.slack.replies()) == 1


@pytest.mark.parametrize("age", [0, 61])
def test_a_ticket_that_was_filed_after_all_is_for_post_and_not_for_triage(
    desk: Desk, age: int
) -> None:
    desk.judge()
    desk.tracker(faults={"issue create": ["fail-after"], "issue list": ["", "fail"]})
    assert desk.post().code == 1
    desk.edit(f"intent_at = intent_at - {age}")
    done = desk.on("triage")
    assert done.code == 2 and "Run post" in done.err
    assert (len(desk.seen()), desk.status().split()[0]) == (1, "ticket_intended")
    assert desk.post().code == 0
    assert (len(desk.issues()), len(desk.slack.replies())) == (1, 1)


def test_a_search_that_proves_nothing_lets_no_triage_judge_again(desk: Desk) -> None:
    desk.judge()
    desk.tracker(always={"issue create": "fail"})
    assert desk.post().code == 1
    desk.edit("intent_at = intent_at - 61")
    desk.tracker(always={"issue list": "fail"})
    assert desk.on("triage").code == 1
    assert (len(desk.seen()), desk.status().split()[0]) == (1, "ticket_intended")


@pytest.mark.parametrize("ticks", [0, 20, 21, 50_000])
def test_the_longest_ticket_fits_github(desk: Desk, ticks: int) -> None:
    report = ("x" * 80 + "`" * ticks).ljust(50_000, "x")[-50_000:]
    desk.slack.messages[0]["text"] = report
    evidence = [("src/cart.js:2: " + "`" * ticks).ljust(9_000, "y")]
    desk.judge(finding=("`" * min(ticks, 400)).ljust(500, "z"), evidence=evidence)
    done = desk.post()
    assert done.code == 0, done.err
    [issue] = desk.issues()
    assert (len(issue["body"]) > 58_000) is (ticks < 50_000)
    assert max(map(len, re.findall("`+", issue["body"]))) == (21 if ticks else 3)


# Gate 2. No write at all


def test_a_ticket_goes_only_to_the_repository_that_the_machine_file_names_now(desk: Desk) -> None:
    both = {"acme/shop": "PUBLIC", "acme/other": "PRIVATE"}
    desk.judge()
    desk.tracker(faults={"issue create": ["fail"]})
    assert desk.post().code == 1
    assert desk.status().startswith("ticket_intended")
    desk.edit("intent_at = intent_at - 61")
    desk.tracker(visibility=both)
    desk.machine('repo = "acme/shop"', 'repo = "acme/other"\npublic_ok = true')
    done = desk.post()
    assert done.code == 2 and "Run triage again" in done.err
    assert (desk.issues(), desk.slack.posts()) == ([], [])

    desk.judge()
    assert desk.post().code == 0
    assert [issue["url"] for issue in desk.issues()] == [FIRST.replace("shop", "other")]


def test_a_reply_without_a_thread_is_refused_before_any_request(desk: Desk) -> None:
    code = (
        f"import sys; sys.path.insert(0, {str(BENNY.parent)!r}); import benny_slack\n"
        f"benny_slack.API = {desk.slack.url!r}\n"
        f"slack = benny_slack.Slack({TOKEN!r}, 'UBENNY', 'BBENNY')\n"
        "for channel, ts in (('C1', ''), ('', '1.1')):\n"
        "    try: slack.reply(channel, ts, 'text', '')\n"
        "    except benny_slack.Refused as error: print(error)\n"
    )
    argv = [sys.executable, "-B", "-c", code]
    done = subprocess.run(argv, env=desk.env, capture_output=True, text=True, check=True)
    assert done.stdout.count("a reply needs a channel and a thread") == 2
    assert desk.slack.calls == []


@pytest.mark.parametrize("how", ["gone", "tombstone", "other first message"])
def test_a_deleted_parent_gets_nothing(desk: Desk, how: str) -> None:
    desk.slack.say("Me too", user="UOTHER")
    desk.judge()
    if how == "gone":
        desk.slack.messages.clear()
    elif how == "tombstone":
        desk.slack.messages[0] |= {"subtype": "tombstone", "text": "This message was deleted."}
    else:
        desk.slack.messages[0]["ts"] = "1699999999.000100"
        desk.slack.messages.append({"ts": PARENT, "text": "x", "user": "UOTHER"})
    done = desk.post()
    assert (done.code, desk.wrote()) == (1, False)
    assert "The first message of the thread is gone" in done.err
    assert desk.status().startswith("judged")
    assert "gone" in desk.on("triage").err


@pytest.mark.parametrize(
    ("link", "named"),
    [
        (LINK.replace("/C1/", "/C2/"), "the channel C2"),
        (LINK.replace("acme", "other"), "another workspace than the link"),
        (LINK + "?thread_ts=1699999999.000100&cid=C1", "this link names a reply"),
        (LINK.replace("https", "http"), "--permalink takes"),
        (LINK.replace("slack.com", "slack.com.evil.example"), "--permalink takes"),
        (LINK[:-1], "--permalink takes"),
        ("", "--permalink takes"),
        (LINK.replace("acme.slack.com", "acme.slack.com@evil.example"), "--permalink takes"),
    ],
)
def test_a_link_to_another_place_starts_nothing(desk: Desk, link: str, named: str) -> None:
    desk.judge()
    for command in ("triage", "post"):
        done = desk.on(command, link)
        assert done.code == 2 and named in done.err, done.err
    assert not desk.wrote()
    assert len(desk.seen()) == 1


@pytest.mark.parametrize(
    ("faults", "state"),
    [({}, "replied"), ({"chat.postMessage": ["is_archived"]}, "undone")],
)
def test_a_report_that_ended_is_not_shown_for_a_link_of_another_workspace(
    desk: Desk, faults: dict[str, list[str]], state: str
) -> None:
    desk.judge()
    desk.slack.faults = faults
    desk.post()
    assert desk.status().startswith(state)
    done = desk.post(LINK.replace("acme", "other"))
    assert done.code == 2 and "another workspace than the link" in done.err
    assert done.out == ""


def test_the_link_of_the_first_message_may_name_its_own_thread(desk: Desk) -> None:
    desk.judge(f"{LINK}?thread_ts={PARENT}&cid=C1")
    assert desk.post().code == 0


def test_a_link_to_a_reply_that_hides_its_thread_is_refused(desk: Desk) -> None:
    desk.slack.say("Me too", user="UOTHER")
    done = desk.run("triage", "--permalink", LINK.replace("000100", "000101"))
    assert done.code == 2 and "this link names a reply" in done.err
    assert desk.seen() == []


@pytest.mark.parametrize(
    ("field", "value", "named"),
    [
        ("team_id", "T2", "another workspace than slack.team_id"),
        ("url", "https://other.slack.com/", "another workspace than the link"),
        ("bot_id", None, "the token belongs to no bot"),
    ],
)
def test_a_token_of_another_place_starts_nothing(
    desk: Desk, field: str, value: str | None, named: str
) -> None:
    desk.judge()
    desk.slack.identity[field] = value
    for command in ("triage", "post"):
        done = desk.on(command)
        assert done.code == 2 and named in done.err
    assert not desk.wrote()
    assert len(desk.seen()) == 1


def test_a_model_that_is_not_allowed_starts_nothing_and_reads_no_slack(desk: Desk) -> None:
    done = desk.run("triage", "--permalink", LINK, "--model", "another-model")
    assert done.code == 2 and "allow.models" in done.err and "another-model" in done.err
    assert (desk.seen(), desk.slack.calls) == ([], [])


@pytest.mark.parametrize(
    ("host", "model"),
    [
        ("claude", "gemini-4-neon"),
        ("claude", OMP_MODEL),
        ("claude", "some-model"),
        ("antigravity", OMP_MODEL),
        ("antigravity", "some-model"),
    ],
)
def test_an_allowed_model_on_the_host_of_another_vendor_starts_nothing_and_reads_no_slack(
    desk: Desk, host: str, model: str
) -> None:
    desk.machine('"claude-some"', f'"{model}"')
    flags = ["--host", host, "--model", model, "--effort", "low"]
    done = desk.run("triage", "--permalink", LINK, *flags)
    assert done.code == 2 and host in done.err and model in done.err, done.err
    assert (desk.seen(), desk.worker.calls(), desk.slack.calls) == ([], [], [])
    assert f"{model} does not belong to the host {host}" in desk.run("check", *flags).out


@pytest.mark.parametrize(
    ("host", "model", "stdout"),
    [
        ("antigravity", "gemini-4-neon", agy_result(structured_output=ANSWER)),
        ("omp", OMP_MODEL, omp_stream(*omp_answer(**ANSWER))),
    ],
)
def test_the_other_hosts_give_the_same_reply_and_show_the_report_to_no_other_user(
    desk: Desk, host: str, model: str, stdout: Any
) -> None:
    desk.machine('"claude-some"', f'"{model}"')
    desk.worker.plan(stdout)
    done = desk.run(
        "triage", "--permalink", LINK, "--host", host, "--model", model, "--effort", "high"
    )
    assert done.code == 0, done.err
    desk.verdict = done.out.split()[-1]
    call = desk.worker.calls()[-1]
    assert "Removing the last item breaks the page." in call["stdin"]
    assert "Removing the last item" not in " ".join(call["argv"])
    assert desk.post().code == 0
    [reply] = desk.slack.replies()
    assert reply["text"] == f"{ANSWER['finding']}\n\nTicket: {FIRST}\n\n[benny:bug]"


def test_with_slack_reply_off_post_shows_what_it_would_do(desk: Desk) -> None:
    desk.machine("slack_reply = true", "slack_reply = false")
    out = desk.judge()
    done = desk.post()
    assert done.code == 0
    assert "allow.slack_reply is off" in done.out
    assert "  Ticket: <added when it is filed>\n" in done.out and ANSWER["finding"] in out
    assert f"Ticket it would file: acme/shop: {ANSWER['ticket_title']}" in done.out
    assert not desk.wrote()
    assert desk.status().startswith("judged")

    desk.machine("slack_reply = true\ntracker_write = true", "slack_reply = false")
    done = desk.post()
    assert done.code == 2 and "Run triage again" in done.err
    desk.machine("slack_reply = true", "slack_reply = false")
    desk.edit("judged_at = judged_at - 86401")
    done = desk.post()
    assert done.code == 2 and "older than 24 hours" in done.err


def test_with_tracker_write_off_the_reply_says_that_nothing_was_filed(desk: Desk) -> None:
    desk.machine("tracker_write = true", "tracker_write = false")
    out = desk.judge()
    assert f"  {NO_TICKET}\n" in out and "Would file a ticket: no" in out
    assert "the machine file allows none" in out
    desk.machine()
    assert desk.post().code == 0
    assert desk.issues() == []
    assert NO_TICKET in desk.slack.posts()[0]["text"]


def test_a_switch_that_went_off_after_the_triage_stops_the_ticket_and_the_reply(desk: Desk) -> None:
    desk.judge()
    desk.machine("tracker_write = true", "tracker_write = false")
    done = desk.post()
    assert done.code == 2 and "Run triage again" in done.err
    assert not desk.wrote()


def test_a_public_repository_gets_no_ticket_without_the_users_word(desk: Desk) -> None:
    desk.judge()
    desk.tracker(visibility={"acme/shop": "PUBLIC"})
    for command in ("post", "triage"):
        done = desk.on(command)
        assert done.code == 2 and "acme/shop is public" in done.err
    assert not desk.wrote()
    assert len(desk.seen()) == 1
    desk.machine('repo = "acme/shop"', 'repo = "acme/shop"\npublic_ok = true')
    assert desk.post().code == 0
    assert len(desk.issues()) == 1


def test_a_verdict_older_than_a_day_is_not_posted(desk: Desk) -> None:
    desk.judge()
    desk.edit("judged_at = judged_at - 86401")
    done = desk.post()
    assert done.code == 2 and "older than 24 hours" in done.err
    assert not desk.wrote()


def test_a_report_with_a_ticket_ends_however_old_it_is(desk: Desk) -> None:
    desk.judge()
    desk.slack.always = {"conversations.replies": "invalid_auth"}
    desk.slack.faults = {"conversations.replies": ["", "invalid_auth"]}
    assert desk.post().code == 1
    assert desk.status().startswith("ticketed")
    desk.edit("judged_at = judged_at - 86401")
    desk.slack.always = {}
    assert desk.post().code == 0
    assert len(desk.issues()) == 1


def test_a_verdict_that_is_already_in_the_thread_stops_both_commands(desk: Desk) -> None:
    desk.judge()
    desk.slack.say("It works.\n\n[benny:other]", **BOT)
    for command in ("post", "triage"):
        done = desk.on(command)
        assert done.code == 1 and "already has a verdict" in done.err
    assert not desk.wrote()


def test_a_ticket_is_closed_when_another_run_answers_the_thread_first(desk: Desk) -> None:
    desk.judge()
    desk.tracker(faults={"issue create": ["slow-after"]})
    desk.slack.faults = {"conversations.replies": ["", "500", "500", "500", "500"]}
    assert desk.post().code == 1
    assert desk.status().startswith("ticketed")
    desk.slack.faults = {}
    desk.slack.say("Known.\n\n[benny:bug]", **BOT)
    done = desk.post()
    assert done.code == 1 and "already has a verdict" in done.out
    assert desk.status().startswith("undone")
    assert [issue["state"] for issue in desk.issues()] == ["CLOSED"]
    assert not desk.slack.posts()


@pytest.mark.parametrize(("after", "state"), [("", "OPEN"), ("7", "CLOSED")])
@pytest.mark.parametrize("stopped", ["ticketed", "reply_intended"])
def test_a_ticket_that_the_reply_of_another_run_links_stays_open(
    desk: Desk, stopped: str, after: str, state: str
) -> None:
    desk.judge()
    if stopped == "ticketed":
        desk.slack.faults = {"conversations.replies": ["", "500"]}
    else:
        desk.slack.always = {"chat.postMessage": "429"}
    assert desk.post().code == 1
    assert desk.status().startswith(stopped)
    desk.slack.faults, desk.slack.always = {}, {}
    [issue] = desk.issues()
    sent = len(desk.slack.posts())
    desk.slack.say(f"Known.\n\nTicket: <{issue['url']}{after}>\n\n[benny:bug]", **BOT)
    for _ in range(2):
        done = desk.post()
        assert done.code == (1 if after else 0)
        assert after or ("Another run" in done.out and "posted nothing" in done.out)
    assert [issue["state"] for issue in desk.issues()] == [state]
    assert len(desk.slack.posts()) == sent


def test_the_reply_of_another_run_is_not_taken_for_one_that_never_arrived(desk: Desk) -> None:
    desk.judge()
    desk.slack.always = {"chat.postMessage": "429"}
    assert "Nothing was posted" in desk.post().err
    assert desk.status().startswith("reply_intended")
    desk.slack.always = {}
    desk.slack.say("Known.\n\n[benny:bug]", **BOT)
    sent = len(desk.slack.posts())
    done = desk.post()
    assert done.code == 1 and "already has a verdict" in done.out
    assert desk.status().startswith("undone")
    assert [issue["state"] for issue in desk.issues()] == ["CLOSED"]
    assert len(desk.slack.posts()) == sent


def test_a_rate_limit_after_an_unclear_reply_does_not_claim_that_nothing_was_posted(
    desk: Desk,
) -> None:
    desk.judge()
    desk.slack.retry_after = "3600"
    desk.slack.faults = {
        "chat.postMessage": ["500-after"],
        "conversations.replies": ["", "", "429"],
    }
    done = desk.post()
    assert done.code == 1 and "The reply may be there already" in done.err
    assert "Nothing was posted" not in done.err
    assert desk.post().code == 0
    assert len(desk.slack.replies()) == 1


def test_a_ticket_opened_after_the_triage_needs_a_new_triage(desk: Desk) -> None:
    desk.tracker([ticket(4)])
    desk.judge()
    desk.tracker([ticket(5), ticket(4)])
    done = desk.post()
    assert done.code == 2 and "issues/5 was opened after the triage" in done.err
    assert not desk.wrote()
    desk.judge()
    assert desk.post().code == 0
    assert len(desk.issues()) == 3


def test_a_person_who_quotes_a_marker_stops_nothing(desk: Desk) -> None:
    desk.slack.say("The bot said [benny:other]", user="UOTHER")
    desk.judge()
    assert desk.post().code == 0
    assert len(desk.slack.replies()) == 1


def test_post_without_a_triage_is_refused(desk: Desk) -> None:
    done = desk.post()
    assert done.code == 2 and "Run triage first" in done.err
    assert desk.slack.calls == []


# Gate 3. What Slack and gh can do wrong

LANDED = ("replied", 1, 1, 0)


@pytest.mark.parametrize(
    ("fault", "first", "then"),
    [
        # state, posts that reached Slack, replies in the thread, exit code
        ("slow-after", LANDED, LANDED),
        ("500-after", LANDED, LANDED),
        ("cut-after", LANDED, LANDED),
        ("half-after", LANDED, LANDED),
        ("internal_error-after", LANDED, LANDED),
        ("500", ("reply_intended", 1, 0, 1), ("replied", 2, 1, 0)),
        ("cut", ("reply_intended", 1, 0, 1), ("replied", 2, 1, 0)),
        ("internal_error", ("reply_intended", 1, 0, 1), ("replied", 2, 1, 0)),
        ("redirect", ("reply_intended", 1, 0, 1), ("replied", 2, 1, 0)),
        ("429", ("replied", 2, 1, 0), ("replied", 2, 1, 0)),
        ("ratelimited", ("replied", 2, 1, 0), ("replied", 2, 1, 0)),
        ("restricted_action", ("undone", 1, 0, 1), ("undone", 1, 0, 1)),
    ],
)
def test_each_answer_to_the_reply_has_its_end(
    desk: Desk, fault: str, first: tuple[str, int, int, int], then: tuple[str, int, int, int]
) -> None:
    desk.judge()
    desk.constants = {"benny_slack.TIMEOUT_S": 0.5}
    desk.slack.faults = {"chat.postMessage": [fault]}
    desk.slack.slow = 40
    start = time.monotonic()

    def end() -> tuple[str, int, int, int]:
        done = desk.post()
        posts, replies = len(desk.slack.posts()), len(desk.slack.replies())
        return desk.status().split()[0], posts, replies, done.code

    assert end() == first
    assert time.monotonic() - start < desk.slack.slow  # Nobody waits for a slow answer.
    desk.edit("intent_at = intent_at - 61")
    assert end() == then
    assert desk.slack.strays == []
    [issue] = desk.issues()
    assert issue["state"] == ("CLOSED" if first[0] == "undone" else "OPEN")


def test_a_rate_limit_that_lasts_keeps_the_ticket_and_the_next_post_sends_at_once(
    desk: Desk,
) -> None:
    desk.judge()
    desk.slack.always = {"chat.postMessage": "429"}
    done = desk.post()
    assert done.code == 1 and "ratelimited" in done.err and "Run post again" in done.err
    assert desk.status().startswith("reply_intended")
    assert 1 < len(desk.slack.posts()) < 10
    desk.slack.always = {}
    assert desk.post().code == 0
    assert [issue["state"] for issue in desk.issues()] == ["OPEN"]
    assert len(desk.slack.replies()) == 1


def test_a_long_rate_limit_is_not_waited_for(desk: Desk) -> None:
    desk.judge()
    desk.slack.retry_after = "3600"
    desk.slack.always = {"chat.postMessage": "429"}
    start = time.monotonic()
    assert desk.post().code == 1
    assert time.monotonic() - start < 20
    assert len(desk.slack.posts()) == 1


@pytest.mark.parametrize("fault", ["500", "cut", "half", "redirect", "not_in_channel"])
def test_a_thread_that_cannot_be_read_is_not_gone(desk: Desk, fault: str) -> None:
    desk.judge()
    desk.slack.faults = {"conversations.replies": ["", fault]}
    done = desk.post()  # The second read is the one before the reply.
    assert done.code == 1
    assert desk.status().startswith("ticketed")
    assert [issue["state"] for issue in desk.issues()] == ["OPEN"]
    assert not desk.slack.posts() and desk.slack.strays == []
    assert desk.post().code == 0
    assert (len(desk.issues()), len(desk.slack.replies())) == (1, 1)


def test_a_read_waits_out_a_rate_limit(desk: Desk) -> None:
    desk.slack.faults = {"auth.test": ["429"], "conversations.replies": ["429", "429"]}
    desk.judge()
    assert desk.post().code == 0


def test_a_refused_read_after_an_unclear_reply_closes_no_ticket(desk: Desk) -> None:
    desk.judge()
    desk.slack.faults = {
        "chat.postMessage": ["500-after"],
        "conversations.replies": ["", "", "invalid_auth"],
    }
    assert desk.post().code == 1
    assert desk.status().startswith("reply_intended")
    assert desk.post().code == 0
    assert [issue["state"] for issue in desk.issues()] == ["OPEN"]
    assert len(desk.slack.replies()) == 1


def test_a_parent_deleted_after_the_ticket_closes_only_our_ticket(desk: Desk) -> None:
    desk.tracker([ticket(1)])
    desk.judge()
    desk.slack.faults = {"conversations.replies": ["", "thread_not_found"]}
    done = desk.post()
    assert done.code == 1 and "issues/2 was closed" in done.out
    assert [issue["state"] for issue in desk.issues()] == ["OPEN", "CLOSED"]
    assert not desk.slack.posts()
    assert "gone" in desk.status()


def test_a_refused_reply_leaves_a_linked_ticket_open(desk: Desk) -> None:
    desk.tracker([ticket(7)])
    desk.judge(same_ticket=7, same_ticket_sure=True)
    desk.slack.always = {"chat.postMessage": "is_archived"}
    assert desk.post().code == 1
    assert [issue["state"] for issue in desk.issues()] == ["OPEN"]


def test_after_an_undo_a_new_triage_can_reply(desk: Desk) -> None:
    desk.judge()
    desk.slack.faults = {"chat.postMessage": ["is_archived"]}
    desk.post()
    done = desk.post()
    assert done.code == 1 and "is_archived" in done.out and "run triage" in done.out
    for _ in range(2):  # A second triage keeps the old ticket's URL too.
        desk.judge()
        assert desk.status().startswith(f"judged  {LINK}  ticket: none  reason: ")
        assert FIRST in desk.status()
    desk.slack.faults = {"chat.postMessage": ["429"]}
    assert desk.post().code == 0
    assert [issue["state"] for issue in desk.issues()] == ["CLOSED", "OPEN"]
    assert len(desk.slack.replies()) == 1
    assert "issues/2" in desk.slack.replies()[0]["text"]
    assert re.fullmatch(
        rf"replied .+ticket: \S+/2  verdict: \S+  reason: .*{FIRST}.*\n", desk.status()
    )


@pytest.mark.parametrize(
    ("fault", "code", "tickets"),
    [("fail-after", 0, 1), ("slow-after", 0, 1), ("fail", 1, 0)],
)
def test_a_failed_create_is_looked_up_and_never_repeated_at_once(
    desk: Desk, fault: str, code: int, tickets: int
) -> None:
    desk.judge()
    desk.constants = {"benny_tracker.GH_TIMEOUT_S": 0.7}
    desk.tracker(faults={"issue create": [fault]})
    assert desk.post().code == code
    assert len(desk.issues()) == tickets
    assert len(desk.gh_calls("issue", "create")) == 1
    desk.edit("intent_at = intent_at - 61")
    assert desk.post().code == 0
    assert (len(desk.issues()), len(desk.slack.replies())) == (1, 1)


def test_a_failed_close_is_tried_again_by_the_next_post(desk: Desk) -> None:
    desk.judge()
    desk.slack.always = {"chat.postMessage": "is_archived"}
    desk.tracker(faults={"issue close": ["fail"]})
    assert desk.post().code == 1
    assert desk.status().startswith("undo_intended")
    assert "is_archived" in desk.status()
    desk.edit("intent_at = intent_at - 61")
    desk.post()
    assert desk.status().startswith("undone")
    assert [issue["state"] for issue in desk.issues()] == ["CLOSED"]


@pytest.mark.parametrize(("fault", "closed_by_a_person"), [("fail-after", False), ("fail", True)])
def test_a_ticket_that_is_closed_already_is_not_closed_again(
    desk: Desk, fault: str, closed_by_a_person: bool
) -> None:
    desk.judge()
    desk.slack.always = {"chat.postMessage": "is_archived"}
    desk.tracker(faults={"issue close": [fault]})
    desk.post()
    if closed_by_a_person:
        assert desk.status().startswith("undo_intended")
        desk.tracker([{**issue, "state": "CLOSED"} for issue in desk.issues()])
        desk.edit("intent_at = intent_at - 61")
        desk.post()
    assert desk.status().startswith("undone")
    assert len(desk.gh_calls("issue", "close")) == 1


def test_without_gh_nothing_starts_and_no_other_gh_is_used(desk: Desk) -> None:
    desk.judge()
    (desk.bin / "gh").unlink()
    for command in ("triage", "post"):
        done = desk.on(command)
        assert done.code == 2 and "gh is not on PATH" in done.err
    assert desk.slack.posts() == []


# Gate 4. The token


def test_the_token_stays_in_the_memory_of_benny(desk: Desk) -> None:
    script = desk.root / "claude.py"
    seen = "repr((os.environ, sys.argv))"
    keep = f'import os, sys; open(sys.argv[1] + "/model-env", "a").write({seen})\n'
    script.write_text(keep + script.read_text())
    output = []
    runs: list[tuple[str, dict[str, list[str]]]] = [
        ("check", {}),
        ("triage", {"auth.test": ["500"]}),
        ("triage", {"auth.test": ["not_authed"]}),
        ("triage", {"conversations.replies": ["cut"]}),
        ("triage", {}),
        ("post", {"chat.postMessage": ["redirect"]}),
        ("post", {}),
        ("status", {}),
    ]
    for command, faults in runs:
        desk.slack.faults = faults
        done = desk.on(command) if command in ("triage", "post") else desk.run(command)
        if command == "triage" and done.code == 0:
            desk.verdict = done.out.split()[-1]
        output.append(done.out + done.err)
        desk.token.write_text(TOKEN)
        if command == "post":
            desk.edit("intent_at = intent_at - 61")
    assert len(desk.slack.replies()) == 1  # The token was used.
    assert "PATH" in (desk.root / "model-env").read_text()
    assert desk.gh_calls("issue", "create")[0]["env"]["PATH"]
    assert TOKEN not in "".join(output)
    files = [path for path in desk.root.rglob("*") if path.is_file()]
    assert [path for path in files if TOKEN.encode() in path.read_bytes()] == [desk.token]


@pytest.mark.parametrize("printed", ["xoxp-made-up-user-token", "", "xoxb-one\nxoxb-two"])
def test_only_a_bot_token_is_taken(desk: Desk, printed: str) -> None:
    desk.token.write_text(printed)
    done = desk.on("triage")
    assert done.code == 2 and "printed no bot token" in done.err
    assert not printed or printed not in done.err
    assert desk.slack.calls == []


@pytest.mark.parametrize("command", [["/usr/bin/false"], ["/bin/no-such-program"]])
def test_a_token_command_that_fails_is_named(desk: Desk, command: list[str]) -> None:
    desk.machine('["/bin/cat", "{token}"]', json.dumps(command))
    done = desk.on("triage")
    assert done.code == 2 and f"slack.token_command, {command[0]}" in done.err


# Gate 5. Two at the same time


def test_two_posts_at_the_same_time_end_with_one_ticket_and_one_reply(desk: Desk) -> None:
    desk.judge()
    desk.slack.delay = 0.2
    with ThreadPoolExecutor(2) as pool:
        runs = [future.result() for future in [pool.submit(desk.post) for _ in range(2)]]
    assert (len(desk.issues()), len(desk.slack.replies())) == (1, 1)
    assert sorted(run.code for run in runs) in ([0, 0], [0, 2])
    for run in runs:
        assert run.code == 0 or "another benny.py works on the reports" in run.err


def test_while_a_triage_runs_status_answers_and_post_does_not(desk: Desk) -> None:
    desk.judge()
    hold = desk.root / "hold"
    hold.touch()
    with ThreadPoolExecutor(1) as pool:
        judging = pool.submit(desk.on, "triage")
        try:
            wait_until(lambda: [*desk.state.rglob("triage.child")], "the model runs")
            listed, refused = desk.status(), desk.post()
            assert not judging.done()
        finally:
            hold.unlink()
    assert listed.startswith("judged")
    assert refused.code == 2 and "another benny.py works on the reports" in refused.err
    assert judging.result().code == 0


@pytest.mark.parametrize(
    ("old", "new"),
    [
        ("replied", "judged"),
        ("replied", "reply_intended"),
        ("reply_intended", "judged"),
        ("ticketed", "ticket_intended"),
        ("judged", "replied"),
        ("undone", "reply_intended"),
    ],
)
def test_the_store_refuses_a_move_that_would_repeat_or_skip_a_write(
    desk: Desk, old: str, new: str
) -> None:
    desk.judge()
    desk.edit(f"state = '{old}'")
    code = (
        "import sys; from pathlib import Path\n"
        f"sys.path.insert(0, {str(BENNY.parent)!r}); import benny_store\n"
        f"store = benny_store.Store(Path({str(desk.state / 'shop')!r}))\n"
        f"[report] = store.all(); new = benny_store.State({new!r})\n"
        "try: store.judge(report) if new == 'judged' else store.move(report, new)\n"
        "except RuntimeError as error: print(error)\n"
    )
    argv = [sys.executable, "-B", "-c", code]
    done = subprocess.run(argv, capture_output=True, text=True, check=True)
    assert done.stdout == f"a report cannot go from {old} to {new}\n"
    assert desk.status().startswith(old)


# The machine file and the two other commands


@pytest.mark.parametrize(
    ("old", "new", "named"),
    [
        ("schema_version = 1", "schema_version = 2", "schema_version is 2"),
        ("[slack]", "[slack]\ntoken = 'x'", "unknown key slack.token"),
        ("[allow]", "[allow]\ndraft_pr = true", "unknown key allow.draft_pr"),
        ('team_id = "T1"', "", "slack.team_id is missing"),
        ('team_id = "T1"', 'team_id = "acme"', "slack.team_id is 'acme'"),
        ('channel_id = "C1"', 'channel_id = "#bugs"', "slack.channel_id is '#bugs'"),
        ('["/bin/cat", "{token}"]', "[]", "slack.token_command must"),
        ('["/bin/cat", "{token}"]', '["echo", "xoxb-1"]', "slack.token_command holds a token"),
        ('models = ["claude-some"]', "", "allow.models is missing"),
        ('models = ["claude-some"]', "models = []", "allow.models must"),
        ("slack_reply = true", "slack_reply = 1", "allow.slack_reply must be true or false"),
        ('repo = "acme/shop"', 'repo = "--web"', "tracker.repo is '--web'"),
        ('[tracker]\nrepo = "acme/shop"', "", "allow.tracker_write needs tracker.repo"),
    ],
)
def test_a_fault_in_the_machine_file_stops_with_the_name_of_the_key(
    desk: Desk, old: str, new: str, named: str
) -> None:
    desk.machine(old, new)
    for command in ("check", "triage", "post"):
        done = desk.run(command) if command == "check" else desk.on(command)
        assert done.code == 2 and named in done.err, done.err
    assert (desk.seen(), desk.slack.calls) == ([], [])


@pytest.mark.parametrize("place", ["file", "folder"])
def test_a_machine_file_that_others_can_change_is_refused(desk: Desk, place: str) -> None:
    file = desk.machine()
    (file if place == "file" else file.parent).chmod(0o777)
    done = desk.on("triage")
    assert done.code == 2 and "other users of this machine can write to" in done.err
    assert desk.slack.calls == []


def test_a_machine_file_of_another_user_is_refused(desk: Desk) -> None:
    file = desk.machine()
    file.unlink()
    file.symlink_to("/etc/hosts")  # It belongs to root, and only root can write to it.
    done = desk.on("triage")
    assert done.code == 2 and "belongs to another user" in done.err
    assert desk.slack.calls == []


def test_a_missing_machine_file_names_the_page_that_creates_it(desk: Desk) -> None:
    file = desk.machine()
    file.unlink()
    done = desk.on("triage")
    assert done.code == 2 and str(file) in done.err
    assert str(SKILL / "references/setup.md") in done.err
    assert desk.run("check").code == 0


def test_the_example_machine_file_passes_with_every_switch_off(desk: Desk) -> None:
    file = desk.machine()
    file.write_text((SKILL / "references/machine.example.toml").read_text())
    done = desk.run("check")
    assert done.code == 0, done.err
    assert "slack_reply off, tracker_write off" in done.out
    assert "allow.models does not name claude-some" in done.out


def test_status_lists_each_report_with_its_state_and_last_reason(desk: Desk) -> None:
    assert "No report from Slack yet" in desk.status()
    desk.judge()
    assert desk.status() == f"judged  {LINK}  ticket: none\n"
    desk.slack.faults = {"chat.postMessage": ["500"]}
    desk.post()
    assert "may still arrive" in desk.post().err
    assert re.fullmatch(
        rf"reply_intended  {re.escape(LINK)}  ticket: {FIRST}  verdict: \S+"
        r"  reason: Slack gave no clear .+\n",
        desk.status(),
    )


def test_a_second_triage_replaces_the_verdict_until_a_write_begins(desk: Desk) -> None:
    desk.judge()
    desk.judge(finding="The total is wrong.")
    desk.slack.faults = {"chat.postMessage": ["500"]}
    desk.post()
    done = desk.on("triage")
    assert done.code == 2 and "already reply_intended" in done.err
    assert len(desk.seen()) == 2
    assert desk.issues()[0]["body"].startswith("```text\nThe total is wrong.\n```\n")


def test_a_database_of_a_newer_hstack_is_left_alone(desk: Desk) -> None:
    desk.judge()
    with sqlite3.connect(desk.state / "shop/reports.sqlite") as db:
        db.execute("PRAGMA user_version = 2")
    db.close()
    for done in (desk.post(), desk.run("status")):
        assert done.code == 2 and "version 2" in done.err
