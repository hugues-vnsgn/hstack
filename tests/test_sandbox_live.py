import shutil
import sys
import uuid
from pathlib import Path

import pytest

from factory.gates import (
    build_sandbox_profile,
    build_tier1_env,
    run_sandboxed_command,
    verify_sandbox_hard_gate,
)
from factory.types import SandboxAllow

pytestmark = pytest.mark.skipif(sys.platform != "darwin", reason="macOS sandbox-exec only")

JEV_IOS_BRIDGE_ALLOW: tuple[SandboxAllow, ...] = (
    "localhost",
    "tmpdir_unix_sockets",
    "private_tmp_write",
    "bin_ps_no_sandbox",
)
REQUIRED_CHECKS = {
    "sandbox_control",
    "keychain_gh_default",
    "keychain_claude_code",
    "keychain_git_credential",
    "read_npmrc",
    "read_ssh",
    "write_opt_homebrew_bin",
    "write_launch_agents",
    "write_local_bin",
    "tcp_connect_1_1_1_1_443",
}
EPERM = "Operation not permitted"


@pytest.mark.parametrize("allow", [JEV_IOS_BRIDGE_ALLOW, ()], ids=["jev-ios-bridge", "zero-allow"])
def test_sandbox_hard_exit_gate(allow: tuple[SandboxAllow, ...]) -> None:
    checks = verify_sandbox_hard_gate(allow)
    names = {check.name for check in checks}
    assert names >= REQUIRED_CHECKS
    assert ("loopback_bind_connect" in names) == ("localhost" in allow)
    assert ("write_private_tmp" in names) == ("private_tmp_write" not in allow)
    failed = [f"{check.name}: {check.detail}" for check in checks if not check.passed]
    assert failed == []


def test_tier1_dir_inside_home_is_usable_while_home_stays_denied(tmp_path: Path) -> None:
    home = Path.home().resolve()
    root = home / f".hstack-test-{uuid.uuid4().hex}"
    try:
        tier1 = root / "work" / "tier1"
        tier1.mkdir(parents=True)
        (tier1 / "input.txt").write_text("hello\n", encoding="utf-8")
        sandbox_tmp = tmp_path / "tmp"
        sandbox_tmp.mkdir()
        profile = tmp_path / "profile.sb"
        profile.write_text(
            build_sandbox_profile(tier1, sandbox_tmp, JEV_IOS_BRIDGE_ALLOW), encoding="utf-8"
        )
        env = build_tier1_env(Path("/opt/homebrew/bin"), sandbox_tmp.resolve())
        env["HOME"] = str(home)
        script = (
            'cat input.txt > copy.txt && '
            '/bin/pwd -P && echo t > "$TMPDIR/t" && cat "$TMPDIR/t"'
        )
        ok = run_sandboxed_command(("/bin/sh", "-c", script), tier1, profile, env, 30)
        assert ok.exit_code == 0, ok.stderr
        assert ok.stdout == f"{tier1}\nt\n"
        assert (tier1 / "copy.txt").read_text(encoding="utf-8") == "hello\n"
        for reader, target in (
            ("/bin/cat", home / ".npmrc"),
            ("/bin/ls", home / ".ssh"),
            ("/bin/ls", root),
        ):
            denied = run_sandboxed_command((reader, str(target)), tier1, profile, env, 30)
            stdout_bytes = len(denied.stdout)
            assert stdout_bytes == 0
            assert denied.exit_code not in (0, None)
            if target.exists():
                eperm = EPERM in denied.stderr
                assert eperm, f"{target.name}: expected EPERM"
    finally:
        shutil.rmtree(root, ignore_errors=True)
