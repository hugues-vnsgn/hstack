import json
from pathlib import Path

import pytest
from rig import SPEC_BODY, Rig, StubBuilder, StubVerifier, edit, git, make_rig, review

from factory.cli import main
from factory.config import load_work_item_spec, resolve_repo_config
from factory.drivers import redact_secrets
from factory.engine import (
    EngineError,
    _finding_line,
    build_pr_draft,
    close_run,
    override_verifier,
    publish_verified_run,
    resume_run,
    run_work_item,
)
from factory.private_paths import hide_private_paths
from factory.safe_output import SafeOutputError, verify_publish_preconditions
from factory.types import (
    AllowedBaseFailure,
    RunRecord,
    RunState,
    VerifierFinding,
    VerifierResult,
)

GOOD = ("src/app.txt", "hello world\n")
SCRATCH = "/srv/scratch"

PRIVATE = [
    "/Users/someone",
    "/Users/someone/private/spec.md",
    "(/Users/someone/private/spec.md)",
    "`/Users/someone/private/spec.md`",
    "**/Users/someone/private/spec.md**",
    "**/Users/someone/spec.md (draft)**",
    "***/Users/someone/spec.md***",
    "*/Users/someone/spec.md*.",
    "file:///Users/someone/private/spec.md",
    "/System/Volumes/Data/Users/someone/spec.md",
    "/mnt/c/Users/someone/spec.md",
    "HOME=/Users/someone",
    "host:/home/someone/spec.md",
    "clang -I/Users/someone/include",
    "in /home/someone.",
    "/root/spec.md",
    r"C:\Users\someone\spec.md",
    r"c:\\users\\someone\\spec.md",
    "C:/Users/someone/spec.md",
    "~/notes/spec.md",
    "~/.ssh",
    "**~/notes/**",
    "$HOME/notes",
    "${HOME}/notes",
    "/tmp/probe",
    "check >/tmp/probe.log 2>&1",
    "cat log>/tmp/probe.log",
    "/private/tmp/probe",
    "/var/folders/ab/cd/T/probe",
    "/private/var/folders/ab/cd/T/probe",
    f"{SCRATCH}/probe",
    "/tmp//probe",
    "/Users//someone/spec.md",
    "//Users/someone/spec.md",
    "~//notes/spec.md",
    "$HOME//notes",
    "/srv//scratch//probe",
]

ALLOWED = [
    "src/cli.ts",
    "./src/cli.ts and ../lib/cli.ts",
    "src/home/page.tsx",
    "app/Users/List.tsx",
    "./home/page and ../tmp/cache",
    "packages/web/tmp/cache",
    "**/tmp/cache and **/home/page.tsx",
    "**/home/page*.tsx",
    "**/tmp/cache/test*.ts",
    "**/home/page* and **/tmp/cache/**",
    "*/tmp/cache/test*.{ts,tsx}",
    '["**/tmp/cache","**/home/page"]',
    "`**/tmp/cache`, `**/home/page` and **more**",
    "src//tmp/cache",
    "s3://tmp/cache",
    "<repo>/tmp/cache",
    "$ROOT/tmp and ${ROOT}/tmp/cache",
    "@/home/page",
    "https://example.com/home/page",
    "https://example.com:8080/home/page",
    "https://example.com/login?next=/home/page",
    "https://example.com/~/page",
    "/homepage",
    "/home",
    "/home/",
    "/Users",
    "/Users/{id} and /Users/:id",
    "/Users/<name> or /Users/...",
    "GET /users/42",
    "/rootless and /root-cause",
    "/tmp",
    "/tmpfs/cache",
    "/tmp/<run> and /tmp/...",
    "/var/log/app.log",
    "/usr/local/bin and /opt/homebrew/bin",
    "/srv/scratchpad/x",
    "~5 seconds, ~ and ~/",
    "HEAD~1",
    "$HOME",
    r"C:\temp\foo",
    "either/or, 1/2, a / b",
]

AFTER_A_TAG_OR_AN_AT = [
    ("<code>/Users/someone/private/spec.md</code>", "<code>[path]</code>"),
    ("<br>/Users/someone/x", "<br>[path]"),
    ("<BR>/Users/someone/x", "<BR>[path]"),
    ("<br/>/Users/someone/x", "<br/>[path]"),
    ("</p>/tmp/probe", "</p>[path]"),
    ('<a href="x">/tmp/probe</a>', '<a href="x">[path]</a>'),
    ("<li>/tmp/probe, <b>new</b>", "<li>[path], <b>new</b>"),
    ("<file>/tmp/probe</file>", "<file>[path]</file>"),
    ("<Path>/Users/other/x and more</path>", "<Path>[path] and more</path>"),
    ("<path>/home/someone/x", "<path>[path]"),
    ("@/Users/other/private/spec.md", "@[path]"),
    ("@~/notes/x", "@[path]"),
    ("@/tmp/probe", "@[path]"),
    ("@/home/someone/x", "@[path]"),
    ("@file:///home/other/x", "@[path]"),
    ("x@/tmp/probe", "x@[path]"),
]

PLACEHOLDER_OR_ALIAS = [
    "<repo>/tmp/x",
    "<repo>/home/page and <repo>/Users/List.tsx",
    "<repo>/tmp/x or <code>src/x</code>",
    "<code><repo>/tmp/x</code>",
    "<code>/homepage</code>",
    "@/home/page",
    "@/home/someone-else",
    "@/root/layout",
    "@/users/list",
    "@/Users",
    "@scope/tmp/x",
]


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    monkeypatch.setenv("TMPDIR", f"{SCRATCH}/")
    return make_rig(tmp_path, monkeypatch)


def write_spec(rig: Rig, *, title: str = "Greet the whole world", body: str = SPEC_BODY) -> Path:
    path = rig.spec(title=title)
    head = path.read_text(encoding="utf-8").removesuffix(SPEC_BODY)
    path.write_text(head + body, encoding="utf-8")
    return path


def run(rig: Rig, spec: Path, *findings: VerifierFinding, passing: bool = True) -> RunRecord:
    verdict = review("PASS", *findings) if passing else review(None, status="blocked")
    return run_work_item(
        spec,
        hstack_home=rig.home,
        builder_driver=StubBuilder([edit(GOOD)]),
        verifier_driver=StubVerifier([verdict]),
    )


def refused(rig: Rig, spec: Path) -> str:
    builder = StubBuilder([])
    with pytest.raises(EngineError) as caught:
        run_work_item(
            spec,
            hstack_home=rig.home,
            builder_driver=builder,
            verifier_driver=StubVerifier([]),
        )
    assert builder.requests == []
    assert rig.store.list_runs() == ()
    assert rig.tier1_shas() == []
    assert rig.forge.gh_calls() == []
    return str(caught.value)


def ingest(rig: Rig, *, title: str = "Greet the whole world", body: str = SPEC_BODY) -> int:
    rig.forge.set_issue(
        "acme/widgets",
        42,
        {
            "number": 42,
            "title": title,
            "body": body,
            "state": "open",
            "html_url": "https://github.com/acme/widgets/issues/42",
            "updated_at": "2026-12-20T10:00:00Z",
            "user": {"login": "octo"},
        },
    )
    return main(["ingest", "gh", "widgets", "42", "--refresh", "--home", str(rig.home)])


def edit_draft(rig: Rig, run_id: str, **changes: str) -> None:
    path = rig.home / "runs" / run_id / "pr-draft.json"
    draft = json.loads(path.read_text(encoding="utf-8"))
    path.write_text(json.dumps({**draft, **changes}), encoding="utf-8")


def test_run_refuses_a_private_path_in_the_title_before_any_work(rig: Rig) -> None:
    spec = write_spec(rig, title="Move /Users/someone/private/spec.md")
    message = refused(rig, spec)
    assert f"{spec}: title holds a private path" in message
    assert "someone" not in message.replace(str(spec), "")


def test_run_refuses_a_private_path_in_the_first_paragraph_and_names_the_line(rig: Rig) -> None:
    spec = write_spec(
        rig, body="\n## Problem\n\nThe greeting is too short.\nSee /home/someone/notes.md for it.\n"
    )
    lines = spec.read_text(encoding="utf-8").splitlines()
    number = lines.index("See /home/someone/notes.md for it.") + 1
    message = refused(rig, spec)
    assert f"{spec}: line {number} holds a private path" in message
    assert "See [path] for it." in message


def test_text_that_is_not_copied_may_hold_a_private_path(rig: Rig) -> None:
    body = (
        "# Notes from ~/notes\n\nThe greeting in src/app.txt is too short.\n\n"
        "Compare it with /Users/someone/private/spec.md.\n"
    )
    record = run(rig, write_spec(rig, body=body))
    assert record.state is RunState.VERIFIED
    title, draft = rig.store.load_pr_draft(record.run_id)
    assert "The greeting in src/app.txt is too short." in draft
    assert "someone" not in title + draft
    assert publish_verified_run(
        record.run_id, str(record.head_sha), hstack_home=rig.home
    ).pr_number == 42


def test_ingest_refuses_a_private_path_in_the_title_or_the_first_paragraph(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    assert ingest(rig, title="Move /Users/someone/private/spec.md") == 1
    assert "issue #42: title holds a private path" in capsys.readouterr().err
    assert ingest(rig, body="## Problem\r\n\r\nSee /home/someone/notes.md.\r\n") == 1
    assert "issue #42: line 3 holds a private path" in capsys.readouterr().err
    assert not (rig.home / "specs").exists()
    assert ingest(rig, body="Too short.\n\nSee /home/someone/notes.md.\n") == 0


def test_intake_refuses_every_private_path_and_no_other_text(rig: Rig) -> None:
    assert [text for text in PRIVATE if ingest(rig, body=f"See {text}\n") == 0] == []
    assert [text for text in ALLOWED if ingest(rig, body=f"See {text}\n") != 0] == []


def test_a_private_path_after_a_tag_or_an_at_sign_is_hidden(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.setenv("HOME", "/home/someone")
    texts = [text for text, _ in AFTER_A_TAG_OR_AN_AT]
    assert [hide_private_paths(text) for text in texts] == [
        hidden for _, hidden in AFTER_A_TAG_OR_AN_AT
    ]


def test_a_path_after_a_placeholder_or_an_import_alias_stays(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.setenv("HOME", "/home/someone")
    texts = PLACEHOLDER_OR_ALIAS
    assert [hide_private_paths(text) for text in texts] == texts


def test_resume_refuses_an_accepted_spec_that_now_holds_a_private_path(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.delenv("TMPDIR")
    record = run(rig, write_spec(rig, title=f"Move {SCRATCH}/probe"), passing=False)
    assert record.state is RunState.BLOCKED_VERIFIER_UNAVAILABLE
    monkeypatch.setenv("TMPDIR", SCRATCH)
    verifier = StubVerifier([review("PASS")])
    with pytest.raises(EngineError, match="title holds a private path") as caught:
        resume_run(
            record.run_id,
            hstack_home=rig.home,
            builder_driver=StubBuilder([]),
            verifier_driver=verifier,
        )
    assert f"hstack close {record.run_id}" in str(caught.value)
    assert verifier.requests == []
    assert rig.store.get_run(record.run_id) == record


def test_a_finding_shows_a_placeholder_in_the_draft_and_the_ledger_keeps_the_path(
    rig: Rig,
) -> None:
    finding = VerifierFinding(
        "non-blocking",
        "/Users/someone/clone/src/app.txt",
        f"compare {rig.home}/work/x with '/Users/someone/Application Support/app/a b.md', ok",
        3,
    )
    record = run(rig, write_spec(rig), finding)
    _, body = rig.store.load_pr_draft(record.run_id)
    assert "  - [non-blocking] `[path]:3` compare [path] with '[path] b.md', ok" in body
    assert "someone" not in body and str(rig.home) not in body
    assert "someone" in json.dumps(rig.store.get_events(record.run_id))


def test_an_odd_character_does_not_show_a_private_path_in_the_draft(rig: Rig) -> None:
    finding = VerifierFinding(
        "nit", "/Us\x00ers/someone/a.txt", "x\x00/Users/someone/b.txt, https://a.example/\ufffdc", 3
    )
    record = run(rig, write_spec(rig), finding)
    _, body = rig.store.load_pr_draft(record.run_id)
    assert "\n[path]" in body and "someone" not in body.replace("\ufffd", "")


@pytest.mark.parametrize("before", ["x", "x*", "src/", "@", "x\ufffd", "URL=https://a.example"])
@pytest.mark.parametrize(
    "path",
    [
        "/Users/someone/a.txt",
        "/home/someone/a.txt",
        "/private/tmp/someone",
        "file:///Users/someone/a.txt",
        r"C:\Users\someone\a.txt",
        "~/someone/a.txt",
        "$HOME/someone/a.txt",
    ],
)
def test_a_private_path_between_two_odd_characters_is_hidden(before: str, path: str) -> None:
    for cut in range(len(path)):
        text = f"{before}\ufffd{path[:cut]}\ufffd{path[cut:]}"
        hidden = hide_private_paths(f"see\n{text}\nend")
        assert "someone" not in hidden.replace("\ufffd", "") and "[path]" in hidden
        assert hidden.startswith("see\n") and hidden.endswith("\nend")
        assert hide_private_paths(hidden) == hidden


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("URL=https://a.example\ufffdHOME=/Users/x/y", "URL=https://a.example\ufffdHOME=[path]"),
        ("HOME=/Users/x\ufffdURL=file:///Users/x/y", "[path]"),
        ("s\ufffdrc/Users/x.ts", "s\ufffdrc/Users/x.ts"),
        ("https://a.exam\ufffdple/Users/x", "https://a.exam\ufffdple/Users/x"),
    ],
    ids=["address-before", "path-before", "repo-path", "address"],
)
def test_an_odd_character_ends_a_web_address_but_not_a_repo_path(text: str, expected: str) -> None:
    assert hide_private_paths(text) == expected


# `~` stands for the odd character.
@pytest.mark.parametrize(
    "text",
    [
        "x~ghp_efgh~hunter2~C:\\Users\\client\\a.txt",
        "x~ghp_efghhunter2~C:\\Users\\client\\a.txt",
        "x~ghp_efghhunter2~file:///Users/client/a.txt",
        "x~ghp_abcdefgh1234~PASS~WORD=hunter2",
        "x~sk-abcdefgh1234~API_~KEY=hunter2",
        "x~ghp_abcdefgh1234~sk-ab~cdhunter2",
        "ghp_abcdefgh1234~sk-ab~cdhunter2",
        "x~ghp_abcd~hunter2",
        "x~/Us~ers/client/a.txt",
        "PASS~WORD:\nhunter2",
        "sk-ab~cdhunter2 token:\nhunter2 /Users/client/a.txt",
        "<x>/Users/client/a\n</x> sk-ab~cdhunter2",
        "*/Users/client/a\nb* sk-ab~cdhunter2",
        "GH_TOKEN=hunter2~DIR=/Users/a/Application Support/client~PATH=/bin",
    ],
)
def test_masks_that_run_one_after_the_other_show_no_secret_and_no_path(text: str) -> None:
    said = text.replace("~", "\x00")
    line = _finding_line(VerifierFinding("nit", "src/a.txt", said, 3))
    once = redact_secrets(said)
    twice = redact_secrets(once)
    again = _finding_line(VerifierFinding("nit", "src/a.txt", twice, 3))
    outputs = [redact_secrets(line), redact_secrets(again), once, twice]
    for output in (*outputs, *map(hide_private_paths, (line, again, *outputs))):
        assert "hunter2" not in output.replace("\ufffd", "")
    for output in map(hide_private_paths, (line, again, *outputs)):
        assert "client" not in output.replace("\ufffd", "")
        assert hide_private_paths(output) == output


def test_an_override_reason_shows_a_placeholder_in_the_draft(rig: Rig) -> None:
    blocked = run(rig, write_spec(rig), passing=False)
    reason = "owner read /Users/someone/review.md"
    override_verifier(blocked.run_id, str(blocked.head_sha), reason, hstack_home=rig.home)
    _, body = rig.store.load_pr_draft(blocked.run_id)
    assert "owner read [path].\n" in body
    assert reason in json.dumps(rig.store.get_events(blocked.run_id))


def test_tier1_text_shows_a_placeholder_in_the_draft(rig: Rig) -> None:
    record = run(rig, write_spec(rig))
    spec = load_work_item_spec(rig.spec())
    result = VerifierResult("done", "PASS", (), "ok", 1.0, (), None, Path("/x"))
    failure = AllowedBaseFailure("sh /home/someone/check.sh --all", "boom")
    _, body = build_pr_draft(
        spec, record, "Tier 1 PASS in /private/tmp/t1-x", result, base_failures=(failure,)
    )
    assert "- Tier 1 PASS in [path], run in a sandboxed" in body
    assert "`sh [path] --all`" in body


@pytest.mark.parametrize(
    ("changes", "where"),
    [
        ({"title": "Move /Users/someone/private/spec.md"}, "title"),
        ({"body": "## Why\n\nBecause.\n\n- nit in ~/notes/spec.md\n"}, "body line 5"),
    ],
)
def test_publish_refuses_an_edited_draft_before_any_push(
    rig: Rig, changes: dict[str, str], where: str
) -> None:
    record = run(rig, write_spec(rig))
    calls = rig.forge.gh_calls()
    edit_draft(rig, record.run_id, **changes)
    with pytest.raises(SafeOutputError, match=f"{where} holds a private path"):
        publish_verified_run(record.run_id, str(record.head_sha), hstack_home=rig.home)
    assert rig.forge.gh_calls() == calls
    assert list(rig.origin_branches()) == ["main"]
    assert rig.store.get_run(record.run_id) == record


def refuse_pending_push(rig: Rig, **changes: str) -> RunRecord:
    record = run(rig, write_spec(rig))
    rig.store.set_pending_action(record.run_id, "push", head_sha=record.head_sha)
    edit_draft(rig, record.run_id, **changes)
    with pytest.raises(SafeOutputError, match="holds a private path"):
        resume_run(record.run_id, hstack_home=rig.home)
    assert list(rig.origin_branches()) == ["main"]
    after = rig.store.get_run(record.run_id)
    assert (after.state, after.pending_action) == (RunState.VERIFIED, None)
    return after


def test_a_run_whose_pending_push_is_refused_can_be_closed(rig: Rig) -> None:
    record = refuse_pending_push(rig, title="Move /Users/someone/private/spec.md")
    closed = close_run(record.run_id, "private title", hstack_home=rig.home)
    assert closed.state is RunState.ABORTED


def test_a_run_whose_pending_push_is_refused_publishes_after_the_draft_is_fixed(rig: Rig) -> None:
    record = refuse_pending_push(rig, body="## Why\n\nSee /Users/someone/spec.md.\n")
    edit_draft(rig, record.run_id, body="## Why\n\nSee src/app.txt.\n")
    published = publish_verified_run(record.run_id, str(record.head_sha), hstack_home=rig.home)
    assert published.pr_number == 42
    assert rig.origin_branches()[record.branch_name] == record.head_sha


@pytest.mark.parametrize("pending", [False, True])
def test_a_private_path_in_a_commit_message_is_never_pushed(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, pending: bool
) -> None:
    monkeypatch.delenv("TMPDIR")
    record = run(rig, write_spec(rig, title=f"Move {SCRATCH}/probe"))
    monkeypatch.setenv("TMPDIR", SCRATCH)
    edit_draft(rig, record.run_id, title="Move the probe")
    if pending:
        rig.store.set_pending_action(record.run_id, "push", head_sha=record.head_sha)
    with pytest.raises(SafeOutputError, match="commit message holds a private path") as caught:
        if pending:
            resume_run(record.run_id, hstack_home=rig.home)
        else:
            publish_verified_run(record.run_id, str(record.head_sha), hstack_home=rig.home)
    assert f"hstack close {record.run_id}" in str(caught.value)
    assert list(rig.origin_branches()) == ["main"]
    closed = close_run(record.run_id, "private commit message", hstack_home=rig.home)
    assert closed.state is RunState.ABORTED


def test_a_path_under_the_hstack_home_is_private_wherever_that_home_is(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    record = run(rig, write_spec(rig))
    monkeypatch.setenv("HSTACK_HOME", "/srv/hstack")
    result = VerifierResult("done", "PASS", (), "ok", 1.0, (), None, Path("/x"))
    tier1 = "Tier 1 PASS in /srv/hstack/work/x and /srv/hstack-docs/x"
    title, body = build_pr_draft(load_work_item_spec(rig.spec()), record, tier1, result)
    assert "- Tier 1 PASS in [path] and /srv/hstack-docs/x, run" in body
    repo = resolve_repo_config("widgets", rig.home)
    with pytest.raises(SafeOutputError, match="body line 1 holds a private path"):
        verify_publish_preconditions(
            record, repo, rig.mirror, str(record.head_sha), title, "See /srv/hstack/ledger.db"
        )


def test_the_commit_message_keeps_a_normal_repo_path(rig: Rig) -> None:
    record = run(rig, write_spec(rig, title="Fix src/cli.ts for /homepage"))
    message = git(rig.mirror, "show", "-s", "--format=%s", str(record.head_sha))
    assert message == "Fix src/cli.ts for /homepage"
