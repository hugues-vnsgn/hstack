import json
import os
from pathlib import Path
from typing import Any

import pytest
from rig import PR_URL, TOKEN, Rig, StubBuilder, StubVerifier, edit, git, make_rig, review

from factory import engine
from factory.cli import main
from factory.config import SLUG, load_spec_and_repo
from factory.ingest import (
    MAX_BODY_BYTES,
    MAX_TITLE_SLUG_LEN,
    IngestError,
    ingest_github_issue,
    issue_slug,
    render_issue_spec,
    write_spec_file,
)
from factory.safe_output import SafeOutputError, fetch_github_issue
from factory.types import GitHubIssue, RunState

GOOD = ("src/app.txt", "hello world\n")
OPAQUE_TOKEN = "opaque_ingest_secret_token_9876543210"
ISSUE_URL = "https://github.com/acme/widgets/issues/42"
DEFAULT_BODY = "## Problem\r\n\r\nThe greeting in src/app.txt is too short.\r\n"


def issue_payload(**overrides: Any) -> dict[str, Any]:
    payload: dict[str, Any] = {
        "number": 42,
        "title": "Greet the whole world",
        "body": DEFAULT_BODY,
        "state": "open",
        "html_url": ISSUE_URL,
        "updated_at": "2026-12-20T10:00:00Z",
        "user": {"login": "octo"},
    }
    payload.update(overrides)
    return payload


@pytest.fixture
def rig(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Rig:
    return make_rig(tmp_path, monkeypatch)


def test_ingest_gh_cli_happy_path_round_trips_and_isolates_token(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.setenv("GH_CONFIG_DIR", str(rig.forge.toolchain / "gh-config"))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(rig.forge.toolchain / "xdg"))
    payload = issue_payload()
    rig.forge.set_issue("acme/widgets", 42, payload)

    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 0
    captured = capsys.readouterr()
    assert captured.err == ""
    expected_path = rig.home / "specs" / "gh-42-greet-the-whole-world.md"
    assert captured.out == f"{expected_path}\n"
    assert expected_path.is_absolute()
    assert expected_path.is_file()
    assert TOKEN not in expected_path.read_text(encoding="utf-8")

    spec, repo = load_spec_and_repo(expected_path, rig.home)
    assert repo.repo_id == "widgets"
    assert spec.work_item_id == "gh-42-greet-the-whole-world"
    assert spec.repo_id == "widgets"
    assert spec.title == payload["title"]
    assert spec.body == payload["body"]
    assert spec.base_branch == "main"
    assert spec.source == ISSUE_URL

    auth_call, api_call = rig.forge.gh_calls()
    assert auth_call["argv"] == ["auth", "token", "--user", "octo"]
    assert auth_call["gh_token"] is None
    assert auth_call["config_env"] == ["GH_CONFIG_DIR", "XDG_CONFIG_HOME"]
    assert api_call["argv"] == ["api", "repos/acme/widgets/issues/42"]
    assert api_call["gh_token"] == TOKEN
    assert api_call["config_env"] == []
    assert api_call["cwd"] != str(rig.owner)
    assert {token for token, _ in rig.forge.git_calls()} == {"unset"}
    assert "GH_TOKEN" not in os.environ


def test_ingest_gh_supports_ssh_origin_and_home_flag_positions(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    git(rig.owner, "remote", "set-url", "origin", "git@github.com:acme/widgets.git")
    rig.forge.set_issue("acme/widgets", 42, issue_payload())
    expected = f"{rig.home / 'specs' / 'gh-42-greet-the-whole-world.md'}\n"

    for argv in (
        ["--home", str(rig.home), "ingest", "gh", "widgets", "42"],
        ["ingest", "--home", str(rig.home), "gh", "widgets", "42"],
        ["ingest", "gh", "widgets", "42", "--home", str(rig.home)],
    ):
        assert main(argv) == 0
        assert capsys.readouterr().out == expected

    monkeypatch.setenv("HSTACK_HOME", str(rig.home))
    assert main(["ingest", "gh", "widgets", "42"]) == 0
    assert capsys.readouterr().out == expected


def test_ingest_gh_is_idempotent_and_requires_refresh_on_diff(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    rig.forge.set_issue("acme/widgets", 42, issue_payload())
    spec_path = rig.home / "specs" / "gh-42-greet-the-whole-world.md"

    first = ingest_github_issue("widgets", 42, hstack_home=rig.home)
    assert first.status == "written"
    assert first.spec_path == spec_path
    first_stat = spec_path.stat()
    first_bytes = spec_path.read_bytes()

    rig.forge.set_issue(
        "acme/widgets", 42, issue_payload(updated_at="2026-12-20T12:00:00Z")
    )
    second = ingest_github_issue("widgets", 42, hstack_home=rig.home)
    assert second.status == "unchanged"
    assert second.spec_path == spec_path
    second_stat = spec_path.stat()
    assert (second_stat.st_ino, second_stat.st_mtime_ns) == (
        first_stat.st_ino,
        first_stat.st_mtime_ns,
    )

    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 0
    assert capsys.readouterr().out == f"{spec_path}\n"

    updated_body = "## Problem\n\nUpdated body content.\n"
    rig.forge.set_issue("acme/widgets", 42, issue_payload(body=updated_body))
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 1
    assert "--refresh" in capsys.readouterr().err
    assert spec_path.read_bytes() == first_bytes

    assert main(["ingest", "gh", "widgets", "42", "--refresh", "--home", str(rig.home)]) == 0
    assert capsys.readouterr().out == f"{spec_path}\n"
    spec, _ = load_spec_and_repo(spec_path, rig.home)
    assert spec.body == updated_body
    assert [p.name for p in (rig.home / "specs").iterdir()] == [spec_path.name]

    third = ingest_github_issue("widgets", 42, refresh=True, hstack_home=rig.home)
    assert third.status == "unchanged"


def test_ingest_gh_enforces_trusted_authors_from_default_and_intake_table(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    rig.forge.set_issue("acme/widgets", 42, issue_payload(user={"login": "mallory"}))
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 1
    assert "trusted_authors" in capsys.readouterr().err
    assert not (rig.home / "specs").exists()

    rig.forge.set_issue("acme/widgets", 42, issue_payload(user={"login": "Octo"}))
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 0
    capsys.readouterr()

    rig.forge.set_issue("acme/widgets", 42, issue_payload(user={"login": "\u043ecto"}))
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 1
    assert "trusted_authors" in capsys.readouterr().err

    rig.write_repo_config(extra_toml='[intake]\ntrusted_authors = ["alice-dev", "bob"]\n')
    rig.forge.set_issue("acme/widgets", 42, issue_payload(user={"login": "octo"}))
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 1
    assert "trusted_authors" in capsys.readouterr().err

    rig.forge.set_issue("acme/widgets", 42, issue_payload(user={"login": "Alice-Dev"}))
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 0
    capsys.readouterr()

    rig.write_repo_config(extra_toml="[intake]\ntrusted_authors = []\n")
    rig.forge.set_issue("acme/widgets", 42, issue_payload(user={"login": "Alice-Dev"}))
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 1
    assert "trusted_authors" in capsys.readouterr().err


@pytest.mark.parametrize(
    ("overrides", "reason"),
    [
        ({"state": "closed"}, "open"),
        ({"state": "OPEN"}, "open"),
        (
            {
                "html_url": "https://github.com/acme/widgets/pull/42",
                "pull_request": {"url": "https://api.github.com/repos/acme/widgets/pulls/42"},
            },
            "pull request",
        ),
        ({"pull_request": None}, "pull request"),
        ({"html_url": "https://github.com/other/widgets/issues/42"}, "html_url"),
        ({"html_url": "https://github.com/acme/widgets/issues/99"}, "html_url"),
        ({"title": ""}, "title is empty"),
        ({"title": "   \t  "}, "title is empty"),
        ({"title": "Line 1\nLine 2"}, "single line"),
        ({"title": "Line 1\rLine 2"}, "single line"),
        ({"title": "Line 1\n"}, "single line"),
        ({"title": "Line 1\u2028Line 2"}, "single line"),
        ({"title": "Line 1\u2029Line 2"}, "single line"),
        ({"title": "Line 1\x85Line 2"}, "single line"),
        ({"title": "Bad\x00title"}, "NUL"),
        ({"title": "Bad\x01title"}, "C0 control"),
        ({"title": "Bad\x0btitle"}, "C0 control"),
        ({"title": "Bad\x0ctitle"}, "C0 control"),
        ({"title": "Bad\x1btitle"}, "C0 control"),
        ({"body": ""}, "body is empty"),
        ({"body": None}, "body is empty"),
        ({"body": "   \n\t\r\n  "}, "body is empty"),
        ({"body": "a" * (MAX_BODY_BYTES + 1)}, str(MAX_BODY_BYTES)),
        ({"body": "\u00e9" * (MAX_BODY_BYTES // 2 + 1)}, str(MAX_BODY_BYTES)),
        ({"body": "Bad\x00body"}, "NUL"),
        ({"body": "Bad\x07body"}, "C0 control"),
        ({"body": "Bad\x08body"}, "C0 control"),
        ({"body": "Bad\x0bbody"}, "C0 control"),
        ({"body": "Bad\x0cbody"}, "C0 control"),
        ({"body": "Bad\x1bbody"}, "C0 control"),
        ({"body": "Bad\x1fbody"}, "C0 control"),
    ],
)
def test_ingest_gh_trust_gate_fails_closed_with_clear_reason(
    rig: Rig,
    capsys: pytest.CaptureFixture[str],
    overrides: dict[str, Any],
    reason: str,
) -> None:
    rig.forge.set_issue("acme/widgets", 42, issue_payload(**overrides))
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 1
    assert reason in capsys.readouterr().err
    assert not (rig.home / "specs").exists()


@pytest.mark.parametrize(
    "body",
    [
        "a" * MAX_BODY_BYTES,
        "\u00e9" * (MAX_BODY_BYTES // 2),
        "Line 1\tindented\r\nLine 2\nLine 3",
        "---\nBody starting with a horizontal rule.\n",
    ],
)
def test_ingest_gh_allows_exact_64kib_and_valid_whitespace_bodies(rig: Rig, body: str) -> None:
    rig.forge.set_issue("acme/widgets", 42, issue_payload(body=body))
    result = ingest_github_issue("widgets", 42, hstack_home=rig.home)
    spec, _ = load_spec_and_repo(result.spec_path, rig.home)
    assert spec.body == body


@pytest.mark.parametrize(
    "title",
    [
        'Fix "--sha" flag',
        '"npm test" fails on "phase4"',
        "Don't skip 'empty' values'",
        r"Fix C:\temp\foo\nbar",
        "Fix\tindented\ttitle",
        "  padded title  ",
        "Fix: colon [brackets] #hash",
        "Caf\u00e9 na\u00efve r\u00e9sum\u00e9",
        "\u65e5\u672c\u8a9e\u306e\u30d0\u30b0\u4fee\u6b63",
        "???",
    ],
)
def test_ingest_gh_round_trips_tricky_titles_through_load_spec_and_repo(
    rig: Rig, title: str
) -> None:
    rig.forge.set_issue("acme/widgets", 42, issue_payload(title=title))
    result = ingest_github_issue("widgets", 42, hstack_home=rig.home)
    assert SLUG.fullmatch(result.work_item_id)
    assert result.work_item_id.startswith("gh-42-")
    spec, _ = load_spec_and_repo(result.spec_path, rig.home)
    assert spec.work_item_id == result.work_item_id
    assert spec.title == title
    assert spec.body == DEFAULT_BODY
    assert spec.source == ISSUE_URL


def test_issue_slug_is_stable_valid_and_bounded() -> None:
    first = issue_slug(42, "Fix: --sha & `foo_bar` (v2.0)!")
    assert first == "gh-42-fix-sha-foo-bar-v2-0"
    assert issue_slug(42, "Fix: --sha & `foo_bar` (v2.0)!") == first
    assert issue_slug(7, "Caf\u00e9 na\u00efve r\u00e9sum\u00e9") == "gh-7-cafe-naive-resume"
    assert issue_slug(9, "???") == "gh-9-issue"
    assert issue_slug(9, "\u65e5\u672c\u8a9e") == "gh-9-issue"

    long_slug = issue_slug(12, "word " * 30)
    assert SLUG.fullmatch(long_slug)
    assert len(long_slug.removeprefix("gh-12-")) <= MAX_TITLE_SLUG_LEN
    assert not long_slug.endswith("-")

    for bad in (0, -1, True):
        with pytest.raises(IngestError, match="positive integer"):
            issue_slug(bad, "Fix bug")


def test_render_issue_spec_refuses_lone_surrogates(rig: Rig) -> None:
    cfg = rig.config()
    for field_name in ("title", "body"):
        kwargs: dict[str, Any] = {
            "number": 42,
            "title": "Valid title",
            "body": "Valid body",
            "author_login": "octo",
            "state": "open",
            "html_url": ISSUE_URL,
            "updated_at": "2026-12-20T10:00:00Z",
            "is_pull_request": False,
        }
        kwargs[field_name] = "bad \ud800 surrogate"
        with pytest.raises(IngestError, match="not valid UTF-8"):
            render_issue_spec(GitHubIssue(**kwargs), cfg, "acme/widgets")


def test_ingest_gh_fails_closed_on_bad_repo_origin_or_gh_errors_without_token_leak(
    rig: Rig, capsys: pytest.CaptureFixture[str]
) -> None:
    assert main(["ingest", "gh", "missing-repo", "42", "--home", str(rig.home)]) == 1
    assert "cannot read repo config" in capsys.readouterr().err
    assert rig.forge.gh_calls() == []

    git(rig.owner, "remote", "set-url", "origin", "https://gitlab.com/acme/widgets.git")
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 1
    assert "github.com" in capsys.readouterr().err
    assert rig.forge.gh_calls() == []

    git(rig.owner, "remote", "set-url", "origin", "https://github.com/acme/widgets.git")
    rig.forge.plan(auth_token={"stdout": f"{OPAQUE_TOKEN}\n"})
    rig.forge.plan_key(
        "api repos/acme/widgets/issues/42",
        {"stderr": "x" * 1000 + OPAQUE_TOKEN + "y" * 480, "exit": 1},
    )
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 1
    err = capsys.readouterr().err
    assert "gh api repos/acme/widgets/issues/42 failed" in err
    assert OPAQUE_TOKEN[-20:] not in err
    assert "[REDACTED]" in err

    rig.forge.plan_key("api repos/acme/widgets/issues/42", {"stdout": f"not json {OPAQUE_TOKEN}"})
    assert main(["ingest", "gh", "widgets", "42", "--home", str(rig.home)]) == 1
    err_json = capsys.readouterr().err
    assert "malformed JSON" in err_json
    assert OPAQUE_TOKEN not in err_json


@pytest.mark.parametrize(
    ("raw_payload", "match"),
    [
        ([], "non-object"),
        (issue_payload(number=99), "expected #42"),
        (issue_payload(number="42"), "invalid issue number"),
        (issue_payload(title=123), "invalid issue title"),
        (issue_payload(body=123), "invalid issue body"),
        (issue_payload(user=None), "missing issue author"),
        (issue_payload(user="octo"), "invalid issue author"),
        (issue_payload(user={}), "invalid issue author"),
        (issue_payload(state=None), "invalid issue state"),
        (issue_payload(html_url=""), "invalid issue html_url"),
        (issue_payload(updated_at=""), "invalid issue updated_at"),
    ],
)
def test_fetch_github_issue_rejects_malformed_payloads(
    rig: Rig, raw_payload: object, match: str
) -> None:
    rig.forge.plan_key(
        "api repos/acme/widgets/issues/42", {"stdout": json.dumps(raw_payload), "exit": 0}
    )
    with pytest.raises(SafeOutputError, match=match):
        fetch_github_issue("acme/widgets", 42, TOKEN, toolchain_path=rig.forge.toolchain)


def test_write_spec_file_refuses_symlinks_and_directories(tmp_path: Path) -> None:
    target = tmp_path / "outside.md"
    target.write_text("original", encoding="utf-8")

    real_dir = tmp_path / "real-specs"
    real_dir.mkdir()
    sym_dir = tmp_path / "sym-specs"
    sym_dir.symlink_to(real_dir)
    with pytest.raises(IngestError, match="symlink"):
        write_spec_file(sym_dir / "gh-1-a.md", b"data", refresh=True)

    specs = tmp_path / "specs"
    specs.mkdir()
    sym_file = specs / "gh-1-a.md"
    sym_file.symlink_to(target)
    with pytest.raises(IngestError, match="symlink"):
        write_spec_file(sym_file, b"data", refresh=True)
    assert target.read_text(encoding="utf-8") == "original"

    dangling = specs / "gh-2-b.md"
    dangling.symlink_to(tmp_path / "does-not-exist.md")
    with pytest.raises(IngestError, match="symlink"):
        write_spec_file(dangling, b"data", refresh=True)

    as_dir = specs / "gh-3-c.md"
    as_dir.mkdir()
    with pytest.raises(IngestError, match="not a regular file"):
        write_spec_file(as_dir, b"data", refresh=True)


def test_end_to_end_ingest_run_and_publish_links_pr_to_issue(
    rig: Rig, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    rig.forge.set_issue("acme/widgets", 42, issue_payload())
    home = str(rig.home)

    assert main(["ingest", "gh", "widgets", "42", "--home", home]) == 0
    spec_path = Path(capsys.readouterr().out.strip())
    assert spec_path == rig.home / "specs" / "gh-42-greet-the-whole-world.md"

    monkeypatch.setattr(engine, "make_builder_driver", lambda name, **_: StubBuilder([edit(GOOD)]))
    monkeypatch.setattr(engine, "make_verifier_driver", lambda name, **_: StubVerifier([review()]))
    assert main(["run", str(spec_path), "--home", home]) == 0
    capsys.readouterr()

    (record,) = rig.store.list_runs()
    assert record.state is RunState.VERIFIED
    assert record.work_item_id == "gh-42-greet-the-whole-world"

    assert main(["publish", record.run_id, "--sha", str(record.head_sha), "--home", home]) == 0
    assert capsys.readouterr().out == f"opened PR #42 {PR_URL} at {record.head_sha}\n"

    pr_create = next(c for c in rig.forge.gh_calls() if c["argv"][:2] == ["pr", "create"])
    pr_body: str = pr_create["body"]
    assert len(pr_body.splitlines()) <= 40
    why_lines = pr_body.split("## What changed", 1)[0].strip().splitlines()
    assert why_lines[-1] == "Closes acme/widgets#42."
