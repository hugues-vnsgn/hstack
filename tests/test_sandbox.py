import os
import re
from dataclasses import dataclass
from pathlib import Path

import pytest

from factory.sandbox import build_worker_profile, sandbox_argv
from factory.types import DriverName

FILTER = re.compile(r'\((literal|subpath) "([^"]*)"\)')
FORBIDDEN = (".gemini", "/.claude/projects", "/tmp/claude-", "/.ssh", "/.config")
CLAUDE_LOCKS = (".oauth_refresh.lock", ".storage-write.lock")


@dataclass(frozen=True)
class Layout:
    owner: Path
    clone: Path
    attempt: Path
    binary: Path
    target: Path

    @property
    def tmp(self) -> Path:
        return self.attempt / "tmp"

    @property
    def home(self) -> Path:
        return self.attempt / "home"


def _layout(tmp_path: Path, clone_name: str = "run-1") -> Layout:
    owner = tmp_path.resolve() / "Users" / "owner"
    clone = owner / ".hstack" / "work" / clone_name
    attempt = owner / ".hstack" / "runs" / "run-1" / "attempts" / "builder-1"
    target = owner / ".local" / "share" / "cli" / "versions" / "9.9.9"
    binary = owner / ".local" / "bin" / "cli"
    for folder in (clone, attempt / "tmp", attempt / "home", target.parent, binary.parent):
        folder.mkdir(parents=True)
    target.write_text("binary")
    binary.symlink_to(target)
    return Layout(owner, clone, attempt, binary, target)


def _render(layout: Layout, cli: DriverName, read_files: tuple[Path, ...] = ()) -> str:
    return build_worker_profile(
        cli,
        workspace_dir=layout.clone,
        tmp_dir=layout.tmp,
        home_dir=layout.home if cli == "agy" else layout.owner,
        binaries=(layout.binary,),
        read_files=read_files,
    )


def _rules(profile: str) -> list[tuple[str, str, Path]]:
    found: list[tuple[str, str, Path]] = []
    for line in profile.splitlines():
        head = line.split(" (", 1)[0].removeprefix("(")
        found += [(head, kind, Path(path)) for kind, path in FILTER.findall(line)]
    return found


def _owner_paths(profile: str, owner: Path) -> set[tuple[str, str, Path]]:
    return {
        (head, kind, path)
        for head, kind, path in _rules(profile)
        if path.is_relative_to(owner) and head != "allow file-read-metadata"
    }


def test_agy_profile_grants_exactly_its_workspace_attempt_dirs_and_binary(
    tmp_path: Path,
) -> None:
    layout = _layout(tmp_path)
    profile = _render(layout, "agy")
    lines = profile.splitlines()
    assert lines[:3] == ["(version 1)", "(deny default)", '(import "system.sb")']
    assert (
        f'(allow process-exec (literal "{layout.binary}") (literal "{layout.target}"))' in lines
    )
    assert (
        f'(allow file-read* file-write* (subpath "{layout.clone}") (subpath "{layout.tmp}")'
        f' (subpath "{layout.home}"))'
    ) in lines
    assert f'(allow file-read* (literal "{layout.binary}") (literal "{layout.target}"))' in lines
    for line in (
        '(deny mach-lookup (global-name "com.apple.SecurityServer"))',
        '(allow network-bind (local ip "localhost:*"))',
        '(allow network-inbound (local ip "localhost:*"))',
        '(allow network-outbound (remote tcp "*:443"))',
        "(allow network-outbound (remote unix-socket"
        ' (path-literal "/private/var/run/mDNSResponder")))',
        "(allow process-fork)",
        "(allow system-socket)",
        "(allow system-info)",
    ):
        assert line in lines
    assert _owner_paths(profile, layout.owner) == {
        ("allow process-exec", "literal", layout.binary),
        ("allow process-exec", "literal", layout.target),
        ("allow file-read*", "literal", layout.binary),
        ("allow file-read*", "literal", layout.target),
        ("allow file-read* file-write*", "subpath", layout.clone),
        ("deny file-write*", "literal", layout.clone),
        ("allow file-read* file-write*", "subpath", layout.home),
        ("allow file-read* file-write*", "subpath", layout.tmp),
    }
    assert "remote ip" not in profile
    assert "user-preference-read" not in profile
    assert "Keychains" not in profile
    assert "(allow file-read*)" not in profile
    assert "(allow process-exec)" not in profile


def test_claude_profile_adds_only_keychain_config_and_lock_paths_from_the_owner_home(
    tmp_path: Path,
) -> None:
    layout = _layout(tmp_path)
    profile = _render(layout, "claude")
    lines = profile.splitlines()
    keychains, config = layout.owner / "Library" / "Keychains", layout.owner / ".claude.json"
    encoding = layout.owner / ".CFUserTextEncoding"
    locks = [layout.owner / ".claude" / name for name in CLAUDE_LOCKS]
    assert (
        f'(allow process-exec (literal "{layout.binary}") (literal "{layout.target}")'
        ' (literal "/usr/bin/security"))'
    ) in lines
    assert (
        f'(allow file-read* file-write* (subpath "{layout.clone}") (subpath "{layout.tmp}"))'
        in lines
    )
    for line in (
        '(allow mach-lookup (global-name "com.apple.SecurityServer")'
        ' (global-name "com.apple.securityd.xpc"))',
        "(allow user-preference-read)",
        f'(allow file-read* (subpath "/Library/Keychains") (subpath "/private/var/db/mds")'
        f' (subpath "{keychains}") (literal "/private/var/run/systemkeychaincheck.done"))',
        f'(allow file-read* file-write* (literal "{locks[0]}") (literal "{locks[1]}"))',
        f'(allow file-write* (subpath "/private/var/db/mds/messages/{os.getuid()}"))',
        f'(allow network-bind network-inbound (local unix-socket (subpath "{layout.tmp}")))',
        f'(allow network-outbound (remote unix-socket (subpath "{layout.tmp}")))',
    ):
        assert line in lines
    assert _owner_paths(profile, layout.owner) == {
        ("allow process-exec", "literal", layout.binary),
        ("allow process-exec", "literal", layout.target),
        ("allow file-read*", "literal", layout.binary),
        ("allow file-read*", "literal", layout.target),
        ("allow file-read*", "literal", config),
        ("allow file-read*", "literal", encoding),
        ("allow file-read*", "subpath", keychains),
        ("allow file-read* file-write*", "literal", locks[0]),
        ("allow file-read* file-write*", "literal", locks[1]),
        ("allow file-read* file-write*", "subpath", layout.clone),
        ("deny file-write*", "literal", layout.clone),
        ("allow file-read* file-write*", "subpath", layout.tmp),
        ("allow network-bind network-inbound", "subpath", layout.tmp),
        ("allow network-outbound", "subpath", layout.tmp),
    }
    metadata = {path for head, _, path in _rules(profile) if head == "allow file-read-metadata"}
    assert layout.owner / ".claude" in metadata
    assert "localhost" not in profile
    assert "deny mach-lookup" not in profile


@pytest.mark.parametrize("cli", ["agy", "claude"])
def test_no_later_rule_opens_what_the_git_folder_rules_close(
    tmp_path: Path, cli: DriverName
) -> None:
    lines = _render(_layout(tmp_path), cli).splitlines()
    first = next(n for n, line in enumerate(lines) if line.startswith("(deny file-write*"))
    assert [line for line in lines[first:] if line.startswith("(allow")] == []


def test_a_read_only_workspace_is_readable_and_never_writable(tmp_path: Path) -> None:
    layout = _layout(tmp_path)
    profile = build_worker_profile(
        "claude",
        workspace_dir=layout.clone,
        tmp_dir=layout.tmp,
        home_dir=layout.owner,
        binaries=(layout.binary,),
        read_only_workspace=True,
    )
    grants = {
        (head, kind) for head, kind, path in _rules(profile) if path.is_relative_to(layout.clone)
    }
    assert grants == {("allow file-read*", "subpath"), ("deny file-write*", "literal")}
    assert ("allow file-read* file-write*", "subpath", layout.tmp) in _rules(profile)


@pytest.mark.parametrize("read_only_workspace", [False, True], ids=["builder", "verifier"])
def test_read_dirs_add_one_read_grant_and_nothing_else(
    tmp_path: Path, read_only_workspace: bool
) -> None:
    layout = _layout(tmp_path)
    crate = layout.owner / ".cargo" / "registry" / "src" / "index" / "axum-0.8.1"
    crate.mkdir(parents=True)

    def render(*read_dirs: Path) -> str:
        return build_worker_profile(
            "claude",
            workspace_dir=layout.clone,
            tmp_dir=layout.tmp,
            home_dir=layout.owner,
            binaries=(layout.binary,),
            read_dirs=read_dirs,
            read_only_workspace=read_only_workspace,
        )

    closed, opened = set(_rules(render())), set(_rules(render(crate)))
    assert closed < opened
    assert opened - closed == {
        ("allow file-read*", "subpath", crate),
        *(
            ("allow file-read-metadata", "literal", parent)
            for parent in crate.parents
            if parent.is_relative_to(layout.owner / ".cargo")
        ),
    }
    with pytest.raises(ValueError, match="would expose the home directory"):
        render(layout.owner)


@pytest.mark.parametrize("cli", ["agy", "claude"])
def test_worker_profiles_never_name_cli_state_or_the_owner_home_tree(
    tmp_path: Path, cli: DriverName
) -> None:
    layout = _layout(tmp_path)
    profile = _render(layout, cli)
    for fragment in FORBIDDEN:
        assert fragment not in profile
    allowed = {layout.clone, layout.tmp, layout.home, layout.binary, layout.target}
    allowed |= {layout.owner / "Library" / "Keychains", layout.owner / ".claude.json"}
    allowed |= {layout.owner / ".CFUserTextEncoding"}
    allowed |= {layout.owner / ".claude" / name for name in CLAUDE_LOCKS}
    for head, _, path in _rules(profile):
        if head == "allow file-read-metadata" and path.is_relative_to(layout.owner):
            assert any(path in target.parents for target in allowed), path
    metadata = {path for head, _, path in _rules(profile) if head == "allow file-read-metadata"}
    assert {layout.owner, layout.owner / ".hstack", layout.clone.parent, Path("/")} <= metadata
    assert layout.clone not in metadata
    assert all(kind == "literal" for head, kind, _ in _rules(profile) if "metadata" in head)


@pytest.mark.parametrize("cli", ["agy", "claude"])
def test_worker_profiles_grant_no_read_that_reaches_the_holdout_root(
    tmp_path: Path, cli: DriverName
) -> None:
    layout = _layout(tmp_path)
    holdouts = layout.owner / ".hstack" / "holdouts"
    schema = layout.attempt / "verdict.schema.json"
    profile = _render(layout, cli, (schema, layout.attempt / "brief.md"))
    reaching = [
        (head, kind, path)
        for head, kind, path in _rules(profile)
        if path.is_relative_to(holdouts) or (kind == "subpath" and holdouts.is_relative_to(path))
    ]
    assert reaching == []


def test_verifier_read_files_are_literal_reads_only(tmp_path: Path) -> None:
    layout = _layout(tmp_path)
    schema = layout.attempt / "verdict.schema.json"
    brief = layout.attempt / "brief.md"
    profile = _render(layout, "agy", (schema, brief))
    assert ("allow file-read*", "literal", schema) in _rules(profile)
    assert ("allow file-read*", "literal", brief) in _rules(profile)
    reads = _owner_paths(profile, layout.owner)
    assert all(path != layout.attempt for _, _, path in reads)


def test_odd_but_safe_paths_render_inside_quotes(tmp_path: Path) -> None:
    layout = _layout(tmp_path, "run 1 (x) it's; ü $HOME #|")
    profile = _render(layout, "agy")
    assert f'(subpath "{layout.clone}")' in profile
    assert ("allow file-read* file-write*", "subpath", layout.clone) in _rules(profile)


@pytest.mark.parametrize(
    "bad", ['q"uote', "back\\slash", "new\nline", "carriage\rreturn", "nul\x00byte"]
)
def test_paths_that_could_break_out_of_a_profile_string_are_refused(
    tmp_path: Path, bad: str
) -> None:
    layout = _layout(tmp_path)
    with pytest.raises(ValueError, match="unsafe in a sandbox profile"):
        build_worker_profile(
            "agy",
            workspace_dir=tmp_path / bad,
            tmp_dir=layout.tmp,
            home_dir=layout.home,
            binaries=(layout.binary,),
        )


@pytest.mark.parametrize("cli", ["agy", "claude"])
def test_a_writable_root_that_holds_the_worker_home_is_refused(
    tmp_path: Path, cli: DriverName
) -> None:
    layout = _layout(tmp_path)
    home = layout.home if cli == "agy" else layout.owner
    for workspace, tmp in ((home.parent, layout.tmp), (layout.clone, home)):
        with pytest.raises(ValueError, match="would expose the home directory"):
            build_worker_profile(
                cli,
                workspace_dir=workspace,
                tmp_dir=tmp,
                home_dir=home,
                binaries=(layout.binary,),
            )


@pytest.mark.parametrize("cli", ["agy", "claude"])
def test_a_profile_without_a_binary_is_refused(tmp_path: Path, cli: DriverName) -> None:
    layout = _layout(tmp_path)
    with pytest.raises(ValueError, match="at least one binary"):
        build_worker_profile(
            cli,
            workspace_dir=layout.clone,
            tmp_dir=layout.tmp,
            home_dir=layout.home,
            binaries=(),
        )


@pytest.mark.parametrize("in_binary", [True, False], ids=["binary", "read-file"])
def test_a_nul_byte_in_a_binary_or_read_file_is_refused(tmp_path: Path, in_binary: bool) -> None:
    layout = _layout(tmp_path)
    bad = layout.clone / "a\x00b"
    with pytest.raises(ValueError, match="unsafe in a sandbox profile"):
        build_worker_profile(
            "agy",
            workspace_dir=layout.clone,
            tmp_dir=layout.tmp,
            home_dir=layout.home,
            binaries=(bad,) if in_binary else (layout.binary,),
            read_files=() if in_binary else (bad,),
        )


def test_sandbox_argv_wraps_the_command_after_a_double_dash() -> None:
    assert sandbox_argv(Path("/a/worker.sb"), ["/bin/agy", "-p", "--x"]) == [
        "sandbox-exec",
        "-f",
        "/a/worker.sb",
        "--",
        "/bin/agy",
        "-p",
        "--x",
    ]
