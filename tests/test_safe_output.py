import json
import os
import subprocess
import sys
from collections.abc import Callable
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Any

import pytest
from rig import (
    GITHUB_URL,
    PR_URL,
    REAL_GIT,
    TOKEN,
    TOO_DEEP,
    Forge,
    commit_all,
    git,
    make_forge,
    write,
)

from factory.clone import CloneError, push_branch
from factory.safe_output import (
    PrDriftedError,
    SafeOutputError,
    SafeOutputUnknownError,
    check_pr_checks,
    find_pr_for_branch,
    inspect_pr,
    merge_pr,
    open_verified_pr,
    parse_github_repo,
    publish_run,
    push_verified_branch,
    read_forge_token,
    verify_publish_preconditions,
)
from factory.types import (
    BudgetsConfig,
    DriversConfig,
    MergeResult,
    PrInfo,
    PublishResult,
    RepoConfig,
    RunRecord,
    RunState,
    SetupConfig,
    VerificationConfig,
)

BRANCH = "hstack/wi-1-run00001"
PATTERN_SECRET = "ghp_CutPushSecret0123456789abcdefghijklm"
OPAQUE_TOKEN = "opaque_custom_secret_token_9876543210"
KEPT = 20
TITLE = "Greet the whole world"
BODY = "## Why\n\nThe greeting is too short.\n"


@pytest.mark.parametrize(
    ("url", "expected"),
    [
        ("https://github.com/acme/widgets", "acme/widgets"),
        ("https://github.com/acme/widgets.git", "acme/widgets"),
        ("https://github.com/acme/widgets/", "acme/widgets"),
        ("https://github.com/acme/widgets.git/", "acme/widgets"),
        ("git@github.com:acme/widgets.git", "acme/widgets"),
        ("git@github.com:acme/widgets", "acme/widgets"),
        ("https://github.com/Acme-Co/my.repo_v2.git", "Acme-Co/my.repo_v2"),
        ("https://github.com/acme/.github", "acme/.github"),
        ("https://GITHUB.COM/acme/widgets", "acme/widgets"),
        ("https://GitHub.com/acme/widgets.git/", "acme/widgets"),
        ("git@GitHub.com:acme/widgets.git/", "acme/widgets"),
        ("git@github.com:acme/widgets/", "acme/widgets"),
        ("git@github.com:Acme-Co/my.repo_v2.git", "Acme-Co/my.repo_v2"),
    ],
)
def test_parse_github_repo_accepts_github_remotes(url: str, expected: str) -> None:
    assert parse_github_repo(url) == expected


@pytest.mark.parametrize(
    "url",
    [
        "",
        "http://github.com/acme/widgets",
        "https://gitlab.com/acme/widgets",
        "https://github.com.evil.example/acme/widgets",
        "https://evil.example/github.com/acme/widgets",
        "ssh://git@github.com/acme/widgets.git",
        "https://github.com/acme",
        "https://github.com/acme/widgets/tree/main",
        "https://github.com/acme//widgets",
        "https://github.com/../widgets",
        "https://github.com/acme/..",
        "https://github.com/acme/.",
        "https://github.com/-acme/widgets",
        "https://github.com/acme/widgets?tab=1",
        "https://github.com/acme/widgets.git\n",
        "/srv/git/widgets.git",
        "git@github.com:acme/widgets.git:extra",
        "https://github.com/acme/.git",
        "https://github.com/acme/repo.git.git",
        "https://github.com/acme/widgets.GIT",
        "git@github.com:acme/.git",
        "https://github.com/acme/a..b",
        "https://github.com/acme/..github",
        "https://github.com/acme/widgets.",
        "https://github.com/acme/widgets//",
        "https://github.com/acme/widgets.git//",
        "https://github.com/acme/",
        "https://github.com//widgets",
        "git@github.com:-acme/widgets",
        "https://user:pass@github.com/acme/widgets",
        "https://github.com/acme/widgets#readme",
        "https://github.com/acme\\widgets",
        "https://github.com/acme/wid gets",
        "https://github.com/acme/widgets\t",
        "https://github.com/acme/wid\x00gets",
        " https://github.com/acme/widgets",
    ],
)
def test_parse_github_repo_rejects_everything_else(url: str) -> None:
    with pytest.raises(SafeOutputError, match=r"is not https://github\.com"):
        parse_github_repo(url)


@pytest.mark.parametrize(
    ("url", "secret"),
    [
        (f"https://x-access-token:{TOKEN}@github.com/acme/widgets.git", TOKEN),
        ("https://octo:hunter2-password@github.com/acme/widgets", "hunter2-password"),
    ],
)
def test_parse_github_repo_never_echoes_credentials(url: str, secret: str) -> None:
    with pytest.raises(SafeOutputError) as caught:
        parse_github_repo(url)
    assert secret not in str(caught.value)


@pytest.fixture
def forge(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Forge:
    monkeypatch.delenv("GH_TOKEN", raising=False)
    return make_forge(tmp_path / "forge")


def test_read_forge_token_reads_one_account_with_a_clean_env(
    forge: Forge, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("GH_TOKEN", "parent-shell-token")
    monkeypatch.setenv("GITHUB_TOKEN", "parent-shell-token")
    assert read_forge_token("octo", toolchain_path=forge.toolchain) == TOKEN
    (call,) = forge.gh_calls()
    assert call["argv"] == ["auth", "token", "--user", "octo"]
    assert call["gh_token"] is None


@pytest.mark.parametrize(
    "stdout",
    [
        "",
        "\n",
        f"{TOKEN}\nsecond-line\n",
        f"{TOKEN}\r\n",
        f"{TOKEN[:8]}\x00{TOKEN[8:]}\n",
        f" {TOKEN}\n",
        f"{TOKEN}é\n",
    ],
)
def test_read_forge_token_rejects_malformed_tokens(forge: Forge, stdout: str) -> None:
    forge.plan(auth_token={"stdout": stdout})
    with pytest.raises(SafeOutputError) as caught:
        read_forge_token("octo", toolchain_path=forge.toolchain)
    assert TOKEN[4:] not in str(caught.value)


def test_read_forge_token_failure_never_leaks_the_token(forge: Forge) -> None:
    forge.plan(auth_token={"stdout": f"{TOKEN}\n", "stderr": f"boom {TOKEN}", "exit": 4})
    with pytest.raises(SafeOutputError, match="exit 4") as caught:
        read_forge_token("octo", toolchain_path=forge.toolchain)
    assert TOKEN not in str(caught.value)


def test_read_forge_token_refuses_a_flag_like_account(forge: Forge) -> None:
    with pytest.raises(SafeOutputError, match="not a GitHub login"):
        read_forge_token("--hostname", toolchain_path=forge.toolchain)
    assert forge.gh_calls() == []


@dataclass
class Site:
    forge: Forge
    origin: Path
    mirror: Path
    base_sha: str
    head_sha: str
    cfg: RepoConfig
    run: RunRecord
    hook_canary: Path


@pytest.fixture(params=[GITHUB_URL, "git@github.com:acme/widgets.git"])
def site(request: pytest.FixtureRequest, tmp_path: Path, forge: Forge) -> Site:
    tmp = tmp_path.resolve()
    origin = tmp / "origin.git"
    git(tmp, "init", "-q", "--bare", "-b", "main", str(origin))
    forge.use_origin(origin)
    work = tmp / "work"
    git(tmp, "init", "-q", "-b", "main", str(work))
    write(work, "src/app.txt", "hello\n")
    base_sha = commit_all(work, "base")
    git(origin, "fetch", "-q", str(work), "+HEAD:refs/heads/main")
    write(work, "src/app.txt", "hello world\n")
    head_sha = commit_all(work, "greet the world")
    mirror = tmp / "mirror.git"
    git(tmp, "init", "-q", "--bare", str(mirror))
    git(mirror, "config", "remote.origin.url", request.param)
    git(mirror, "config", f"url.{origin}.insteadOf", GITHUB_URL)
    git(mirror, "fetch", "-q", str(work), f"+HEAD:refs/heads/{BRANCH}")
    cfg = RepoConfig(
        repo_id="widgets",
        repo_path=work,
        default_base_branch="main",
        forge_account="octo",
        toolchain_path=forge.toolchain,
        drivers=DriversConfig("claude", "claude-opus-5-5", "high", "agy", "gemini-4-neon", "high"),
        budgets=BudgetsConfig(2, 30, 5.0, 120),
        setup=SetupConfig(tmp / "deps", (), ()),
        verification=VerificationConfig((("true",),), (), (), (), ()),
        trusted_authors=("octo",),
    )
    run = RunRecord(
        run_id="run00001",
        work_item_id="wi-1",
        repo_id="widgets",
        spec_path="/specs/wi-1.md",
        spec_sha256="0" * 64,
        base_branch="main",
        base_sha=base_sha,
        branch_name=BRANCH,
        clone_path=str(tmp / "clone"),
        head_sha=head_sha,
        builder_vendor="anthropic",
        verifier_vendor="google",
        state=RunState.VERIFIED,
        block_reason=None,
        pending_action=None,
        fix_rounds_used=0,
        override_sha=None,
        pr_number=None,
        pr_url=None,
        created_at="2026-12-18T10:00:00.000000+00:00",
        updated_at="2026-12-18T10:05:00.000000+00:00",
    )
    hook_canary = tmp / "pre-push-ran"
    hook = mirror / "hooks" / "pre-push"
    hook.write_text(f'#!/bin/sh\necho ran >> "{hook_canary}"\nexit 1\n', encoding="utf-8")
    hook.chmod(0o755)
    return Site(forge, origin, mirror, base_sha, head_sha, cfg, run, hook_canary)


def publish(
    site: Site,
    *,
    run: RunRecord | None = None,
    cfg: RepoConfig | None = None,
    expected_sha: str | None = None,
    pr_title: str = TITLE,
    pr_body: str = BODY,
) -> PublishResult:
    return publish_run(
        run or site.run,
        cfg or site.cfg,
        site.mirror,
        expected_sha or site.head_sha,
        pr_title,
        pr_body,
    )


def origin_branch(site: Site) -> str | None:
    out = git(site.origin, "for-each-ref", "--format=%(objectname)", f"refs/heads/{BRANCH}")
    return out or None


def test_publish_pushes_the_pinned_sha_and_opens_the_pr(
    site: Site, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("GH_CONFIG_DIR", str(site.forge.toolchain / "gh-config"))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(site.forge.toolchain / "xdg"))
    result = publish(site)

    assert result == PublishResult(42, PR_URL, site.head_sha, BRANCH)
    assert origin_branch(site) == site.head_sha
    auth, create = site.forge.gh_calls()
    assert auth["argv"] == ["auth", "token", "--user", "octo"]
    assert auth["gh_token"] is None
    assert create["argv"] == [
        "pr",
        "create",
        "--repo=acme/widgets",
        "--base=main",
        f"--head={BRANCH}",
        f"--title={TITLE}",
        f"--body-file={create['body_file']}",
    ]
    assert create["gh_token"] == TOKEN
    assert create["body"] == BODY
    assert create["body_mode"] == 0o600
    assert not Path(create["body_file"]).exists()
    assert auth["config_env"] == ["GH_CONFIG_DIR", "XDG_CONFIG_HOME"]
    assert create["config_env"] == []
    assert not site.hook_canary.exists()
    git_calls = site.forge.git_calls()
    with_token = [args for token, args in git_calls if token != "unset"]
    assert len(with_token) == 1
    assert " push " in f" {with_token[0]} "
    assert (
        f"https://github.com/acme/widgets.git {site.head_sha}:refs/heads/{BRANCH}"
        in (with_token[0])
    )
    assert {token for token, _ in git_calls} == {"unset", TOKEN}
    every_argv = [args for _, args in git_calls] + [" ".join(c["argv"]) for c in (auth, create)]
    assert all(TOKEN not in argv for argv in every_argv)
    assert all("switch" not in call["argv"] for call in (auth, create))
    assert "GH_TOKEN" not in os.environ


@pytest.mark.parametrize(
    ("change", "message"),
    [
        (lambda s: {"run": replace(s.run, state=RunState.TIER3_REVIEWING)}, "not VERIFIED"),
        (lambda s: {"run": replace(s.run, state=RunState.PR_OPENED)}, "not VERIFIED"),
        (lambda s: {"run": replace(s.run, head_sha=None)}, "does not match"),
        (lambda s: {"expected_sha": "f" * 40}, "does not match"),
        (lambda s: {"pr_title": "  "}, "non-empty title and body"),
        (lambda s: {"pr_body": "\n"}, "non-empty title and body"),
        (lambda s: {"pr_title": "Greet\nthe world"}, "one line"),
        (lambda s: {"pr_title": "Greet\rthe world"}, "one line"),
        (lambda s: {"pr_title": "Greet\x00"}, "one line"),
        (lambda s: {"pr_body": "## Why\n\x00\n"}, "NUL"),
        (lambda s: {"expected_sha": s.head_sha.upper()}, "full lowercase hex"),
        (lambda s: {"expected_sha": s.head_sha[:12]}, "full lowercase hex"),
        (lambda s: {"expected_sha": f"{s.head_sha}\n"}, "full lowercase hex"),
        (lambda s: {"cfg": replace(s.cfg, repo_id="gadgets")}, "belongs to repo widgets"),
    ],
)
def test_publish_refuses_before_touching_the_forge(
    site: Site, change: Callable[[Site], dict[str, Any]], message: str
) -> None:
    with pytest.raises(SafeOutputError, match=message):
        publish(site, **change(site))
    assert site.forge.gh_calls() == []
    assert site.forge.git_calls() == []
    assert origin_branch(site) is None


@pytest.mark.parametrize("base_branch", ["-main", "main..x", "main.lock", "ma in", "main~1"])
def test_publish_checks_the_base_branch_like_the_head_branch(site: Site, base_branch: str) -> None:
    with pytest.raises(SafeOutputError, match="invalid branch name"):
        publish(site, run=replace(site.run, base_branch=base_branch))
    assert site.forge.gh_calls() == []
    assert origin_branch(site) is None


def test_publish_refuses_a_drifted_mirror_branch(site: Site) -> None:
    git(site.mirror, "update-ref", f"refs/heads/{BRANCH}", site.base_sha)
    with pytest.raises(SafeOutputError, match="drifted"):
        publish(site)
    git(site.mirror, "update-ref", "-d", f"refs/heads/{BRANCH}")
    with pytest.raises(SafeOutputError, match="has no branch"):
        publish(site)
    assert site.forge.gh_calls() == []
    assert origin_branch(site) is None


def test_publish_refuses_a_non_github_origin(site: Site) -> None:
    git(site.mirror, "config", "remote.origin.url", "https://gitlab.com/acme/widgets.git")
    with pytest.raises(SafeOutputError, match=r"is not https://github\.com"):
        publish(site)
    assert site.forge.gh_calls() == []


def test_publish_pr_failure_never_leaks_the_token(site: Site) -> None:
    site.forge.plan(pr_create={"stderr": f"HTTP 422 for token {TOKEN}", "exit": 1})
    with pytest.raises(SafeOutputError, match="gh pr create failed") as caught:
        publish(site)
    assert TOKEN not in str(caught.value)
    assert caught.value.__cause__ is None


def test_publish_rejects_a_pr_url_for_another_repo(site: Site) -> None:
    site.forge.plan(pr_create={"stdout": "https://github.com/evil/widgets/pull/1\n"})
    with pytest.raises(SafeOutputError, match="no acme/widgets pull request URL"):
        publish(site)


def test_publish_push_failure_never_leaks_the_token(site: Site) -> None:
    write(site.cfg.repo_path, "other.txt", "diverged\n")
    diverged = commit_all(site.cfg.repo_path, "diverge")
    git(site.origin, "fetch", "-q", str(site.cfg.repo_path), f"+{diverged}:refs/heads/{BRANCH}")
    with pytest.raises(SafeOutputError, match="push of") as caught:
        publish(site)
    assert TOKEN not in str(caught.value)
    assert [call["argv"][:2] for call in site.forge.gh_calls()] == [["auth", "token"]]
    assert origin_branch(site) == diverged


def test_publish_never_runs_mirror_hooks(site: Site) -> None:
    git(site.mirror, "config", "core.hooksPath", str(site.mirror / "hooks"))
    publish(site)
    assert origin_branch(site) == site.head_sha
    assert not site.hook_canary.exists()


def test_an_unstartable_gh_is_a_scrubbed_safe_output_error(
    site: Site, monkeypatch: pytest.MonkeyPatch
) -> None:
    real_run = subprocess.run

    def run(argv: list[str], **kwargs: Any) -> object:
        if argv[1:3] == ["pr", "create"]:
            raise ValueError(f"embedded null byte near {kwargs['env']['GH_TOKEN']}")
        return real_run(argv, **kwargs)

    monkeypatch.setattr(subprocess, "run", run)
    with pytest.raises(SafeOutputError, match="cannot start gh pr create") as caught:
        publish(site)
    assert TOKEN not in str(caught.value)


def fail_push(forge: Forge, stderr_head: int, secret: str | None, stderr_tail: int) -> None:
    script = (
        f"#!{sys.executable} -I\n"
        "import os, sys\n"
        "if 'push' in sys.argv[1:]:\n"
        f"    secret = {secret!r} or os.environ['GH_TOKEN']\n"
        f"    sys.stderr.write('x' * {stderr_head} + ' ' + secret + ' ' + 'y' * {stderr_tail})\n"
        "    sys.exit(1)\n"
        f"os.execv({REAL_GIT!r}, [{REAL_GIT!r}, *sys.argv[1:]])\n"
    )
    (forge.toolchain / "git").write_text(script, encoding="utf-8")


@pytest.mark.parametrize(
    ("auth_token", "printed"),
    [(TOKEN, PATTERN_SECRET), (OPAQUE_TOKEN, None)],
    ids=["ghp-pattern", "opaque-gh-token"],
)
def test_a_long_push_error_never_leaks_a_cut_secret(
    site: Site, auth_token: str, printed: str | None
) -> None:
    secret = printed or auth_token
    site.forge.plan(auth_token={"stdout": f"{auth_token}\n"})
    fail_push(site.forge, 3000, printed, 2000 - KEPT - 1)
    with pytest.raises(SafeOutputError, match="push of") as caught:
        publish(site)
    assert secret[-KEPT:] not in str(caught.value)
    assert "[REDACTED]" in str(caught.value)


@pytest.mark.parametrize("secret", [PATTERN_SECRET, None], ids=["ghp-pattern", "gh-token"])
def test_push_branch_errors_never_carry_a_secret(site: Site, secret: str | None) -> None:
    fail_push(site.forge, 10, secret, 10)
    with pytest.raises(CloneError) as caught:
        push_branch(
            site.mirror,
            site.head_sha,
            BRANCH,
            GITHUB_URL,
            OPAQUE_TOKEN,
            toolchain_path=site.forge.toolchain,
        )
    assert (secret or OPAQUE_TOKEN) not in str(caught.value)
    assert "[REDACTED]" in str(caught.value)


def test_a_long_pr_create_error_never_leaks_a_cut_token(site: Site) -> None:
    site.forge.plan(
        auth_token={"stdout": f"{OPAQUE_TOKEN}\n"},
        pr_create={"stderr": "x" * 1000 + OPAQUE_TOKEN + "y" * (500 - KEPT), "exit": 1},
    )
    with pytest.raises(SafeOutputError, match="gh pr create failed") as caught:
        publish(site)
    assert OPAQUE_TOKEN[-KEPT:] not in str(caught.value)
    assert "[REDACTED]" in str(caught.value)


def test_a_toolchain_path_with_a_colon_is_refused_before_gh_runs(
    site: Site, tmp_path: Path
) -> None:
    joined = Path(f"{site.forge.toolchain}:{tmp_path}")
    with pytest.raises(SafeOutputError, match="must not contain ':'"):
        read_forge_token("octo", toolchain_path=joined)
    with pytest.raises(SafeOutputError, match="must not contain ':'"):
        publish(site, cfg=replace(site.cfg, toolchain_path=joined))
    assert site.forge.gh_calls() == []
    assert origin_branch(site) is None


def test_split_publish_primitives_push_and_open_pr(site: Site) -> None:
    owner_repo = verify_publish_preconditions(
        site.run, site.cfg, site.mirror, site.head_sha, TITLE, BODY
    )
    assert owner_repo == "acme/widgets"
    token = read_forge_token("octo", toolchain_path=site.forge.toolchain)
    push_verified_branch(site.run, site.cfg, site.mirror, site.head_sha, owner_repo, token)
    assert origin_branch(site) == site.head_sha
    result = open_verified_pr(
        site.run, site.cfg, site.head_sha, owner_repo, TITLE, BODY, token
    )
    assert result == PublishResult(42, PR_URL, site.head_sha, BRANCH)


def test_find_pr_for_branch_passes_state_all_and_parses_info(
    site: Site, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("GH_CONFIG_DIR", str(site.forge.toolchain / "gh-config"))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(site.forge.toolchain / "xdg"))
    payload = [{"number": 42, "url": PR_URL, "state": "MERGED", "headRefOid": site.head_sha}]
    site.forge.plan(pr_list={"stdout": json.dumps(payload)})
    info = find_pr_for_branch("acme/widgets", BRANCH, TOKEN, toolchain_path=site.forge.toolchain)
    assert info == PrInfo(42, PR_URL, "MERGED", site.head_sha)
    (call,) = site.forge.gh_calls()
    assert call["argv"] == [
        "pr",
        "list",
        "--repo=acme/widgets",
        f"--head={BRANCH}",
        "--state=all",
        "--json=number,url,state,headRefOid",
    ]
    assert call["gh_token"] == TOKEN
    assert call["config_env"] == []

    site.forge.plan(pr_list={"stdout": "[]"})
    assert (
        find_pr_for_branch("acme/widgets", BRANCH, TOKEN, toolchain_path=site.forge.toolchain)
        is None
    )

    site.forge.plan(pr_list={"stdout": json.dumps([payload[0], payload[0]])})
    with pytest.raises(SafeOutputError, match="2 pull requests"):
        find_pr_for_branch("acme/widgets", BRANCH, TOKEN, toolchain_path=site.forge.toolchain)


def test_inspect_pr_and_check_pr_checks_enforce_clean_env_and_redaction(
    site: Site, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("GH_CONFIG_DIR", str(site.forge.toolchain / "gh-config"))
    payload = {"number": 42, "url": PR_URL, "state": "OPEN", "headRefOid": site.head_sha}
    site.forge.plan(pr_view={"stdout": json.dumps(payload)}, pr_checks={"exit": 0})
    info = inspect_pr("acme/widgets", 42, TOKEN, toolchain_path=site.forge.toolchain)
    assert info == PrInfo(42, PR_URL, "OPEN", site.head_sha)
    check_pr_checks("acme/widgets", 42, TOKEN, toolchain_path=site.forge.toolchain)
    view_call, checks_call = site.forge.gh_calls()
    assert view_call["argv"] == [
        "pr",
        "view",
        "42",
        "--repo=acme/widgets",
        "--json=number,url,state,headRefOid",
    ]
    assert checks_call["argv"] == ["pr", "checks", "42", "--repo=acme/widgets"]
    assert view_call["config_env"] == [] and checks_call["config_env"] == []
    assert view_call["gh_token"] == TOKEN and checks_call["gh_token"] == TOKEN

    site.forge.plan(
        pr_checks={"stderr": "x" * 1000 + OPAQUE_TOKEN + "y" * (500 - KEPT), "exit": 1}
    )
    with pytest.raises(SafeOutputError, match="gh pr checks failed") as caught:
        check_pr_checks("acme/widgets", 42, OPAQUE_TOKEN, toolchain_path=site.forge.toolchain)
    assert OPAQUE_TOKEN[-KEPT:] not in str(caught.value)
    assert "[REDACTED]" in str(caught.value)


def test_inspect_pr_refuses_json_nested_too_deeply(site: Site) -> None:
    site.forge.plan(pr_view={"stdout": f'{{"number":{TOO_DEEP}}}'})
    with pytest.raises(SafeOutputError, match="malformed JSON"):
        inspect_pr("acme/widgets", 42, TOKEN, toolchain_path=site.forge.toolchain)


def test_merge_pr_happy_path_idempotent_merged_closed_checks_and_drift(site: Site) -> None:
    opened = replace(site.run, state=RunState.PR_OPENED, pr_number=42, pr_url=PR_URL)
    site.forge.plan(
        pr_view={
            "stdout": json.dumps(
                {"number": 42, "url": PR_URL, "state": "OPEN", "headRefOid": site.head_sha}
            )
        },
        pr_checks={"exit": 0},
        pr_merge={"exit": 0},
    )
    merged = merge_pr(opened, site.cfg, site.mirror, site.head_sha)
    assert merged == MergeResult(42, PR_URL, site.head_sha, BRANCH)
    merge_call = site.forge.gh_calls()[-1]
    assert merge_call["argv"] == [
        "pr",
        "merge",
        "42",
        "--repo=acme/widgets",
        "--squash",
        f"--match-head-commit={site.head_sha}",
    ]
    assert merge_call["gh_token"] == TOKEN

    site.forge.plan(
        pr_view={
            "stdout": json.dumps(
                {"number": 42, "url": PR_URL, "state": "MERGED", "headRefOid": site.head_sha}
            )
        },
        pr_checks={"exit": 1},
        pr_merge={"exit": 1},
    )
    assert merge_pr(opened, site.cfg, site.mirror, site.head_sha) == merged

    drifted_sha = "f" * 40
    site.forge.plan(
        pr_view={
            "stdout": json.dumps(
                {"number": 42, "url": PR_URL, "state": "MERGED", "headRefOid": drifted_sha}
            )
        }
    )
    with pytest.raises(PrDriftedError) as drifted:
        merge_pr(opened, site.cfg, site.mirror, site.head_sha)
    assert (drifted.value.expected_sha, drifted.value.actual_sha) == (site.head_sha, drifted_sha)

    site.forge.plan(
        pr_view={
            "stdout": json.dumps(
                {"number": 42, "url": PR_URL, "state": "CLOSED", "headRefOid": site.head_sha}
            )
        }
    )
    with pytest.raises(SafeOutputError, match="CLOSED"):
        merge_pr(opened, site.cfg, site.mirror, site.head_sha)

    site.forge.plan(
        pr_view={
            "stdout": json.dumps(
                {"number": 42, "url": PR_URL, "state": "OPEN", "headRefOid": site.head_sha}
            )
        },
        pr_checks={"stderr": "CI failed", "exit": 1},
    )
    with pytest.raises(SafeOutputError, match="gh pr checks failed"):
        merge_pr(opened, site.cfg, site.mirror, site.head_sha)


@pytest.mark.parametrize(
    ("bad_run", "bad_cfg", "match"),
    [
        (lambda r: replace(r, state=RunState.FAILED_WORKER), lambda c: c, "not VERIFIED"),
        (lambda r: r, lambda c: replace(c, repo_id="other"), "belongs to repo"),
    ],
)
def test_standalone_publish_primitives_enforce_state_and_repo_before_io(
    site: Site,
    bad_run: Callable[[RunRecord], RunRecord],
    bad_cfg: Callable[[RepoConfig], RepoConfig],
    match: str,
) -> None:
    run = bad_run(site.run)
    cfg = bad_cfg(site.cfg)
    with pytest.raises(SafeOutputError, match=match) as push_err:
        push_verified_branch(run, cfg, site.mirror, site.head_sha, "acme/widgets", TOKEN)
    assert not isinstance(push_err.value, SafeOutputUnknownError)
    with pytest.raises(SafeOutputError, match=match) as open_err:
        open_verified_pr(run, cfg, site.head_sha, "acme/widgets", TITLE, BODY, TOKEN)
    assert not isinstance(open_err.value, SafeOutputUnknownError)
    assert site.forge.git_calls() == []
    assert site.forge.gh_calls() == []


def test_open_verified_pr_rejects_invalid_branch_names_before_gh(site: Site) -> None:
    for bad in (
        replace(site.run, base_branch="main..evil"),
        replace(site.run, branch_name="main..evil"),
    ):
        with pytest.raises(SafeOutputError, match="invalid branch name") as err:
            open_verified_pr(bad, site.cfg, site.head_sha, "acme/widgets", TITLE, BODY, TOKEN)
        assert not isinstance(err.value, SafeOutputUnknownError)
    with pytest.raises(SafeOutputError, match="invalid branch name") as err:
        push_verified_branch(
            replace(site.run, branch_name="main..evil"),
            site.cfg,
            site.mirror,
            site.head_sha,
            "acme/widgets",
            TOKEN,
        )
    assert not isinstance(err.value, SafeOutputUnknownError)
    assert not [args for _, args in site.forge.git_calls() if " push " in f" {args} "]
    assert site.forge.gh_calls() == []


def test_ambiguous_write_outcomes_raise_safe_output_unknown_error(
    site: Site, monkeypatch: pytest.MonkeyPatch
) -> None:
    site.forge.plan(pr_create={"stderr": f"HTTP 502 {TOKEN}", "exit": 1})
    with pytest.raises(SafeOutputUnknownError, match="gh pr create failed") as caught:
        open_verified_pr(site.run, site.cfg, site.head_sha, "acme/widgets", TITLE, BODY, TOKEN)
    assert TOKEN not in str(caught.value)

    site.forge.plan(pr_create={"stdout": "not a pr url\n", "exit": 0})
    with pytest.raises(SafeOutputUnknownError, match="no acme/widgets pull request URL"):
        open_verified_pr(site.run, site.cfg, site.head_sha, "acme/widgets", TITLE, BODY, TOKEN)

    real_run = subprocess.run

    def timeout_on_write(argv: list[str], **kwargs: Any) -> object:
        if argv[1:3] == ["pr", "create"]:
            raise subprocess.TimeoutExpired(argv, kwargs["timeout"])
        return real_run(argv, **kwargs)

    monkeypatch.setattr(subprocess, "run", timeout_on_write)
    with pytest.raises(SafeOutputUnknownError, match="timed out"):
        open_verified_pr(site.run, site.cfg, site.head_sha, "acme/widgets", TITLE, BODY, TOKEN)
