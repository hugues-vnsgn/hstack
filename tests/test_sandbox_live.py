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
    "read_cfusertextencoding",
    "stat_home_entry",
    "write_cfusertextencoding",
    "write_home",
    "pasteboard_read",
    "launchservices_open",
    "write_opt_homebrew_bin",
    "write_launch_agents",
    "write_local_bin",
    "tcp_connect_1_1_1_1_443",
}
EPERM = "Operation not permitted"
TOOLCHAIN = Path("/opt/homebrew/bin")
HTTP_SCRIPT = (
    'const h = require("http");'
    'const s = h.createServer((q, r) => r.end("ok")).listen(0, "127.0.0.1", () =>'
    ' h.get(`http://127.0.0.1:${s.address().port}`, (r) =>'
    ' r.on("data", (d) => { process.stdout.write(String(d)); s.close(); })));'
)
UNIX_SOCKET_SCRIPT = (
    'const n = require("net"); const p = `${process.env.TMPDIR}/s.sock`;'
    'const s = n.createServer((c) => c.end("unix")).listen(p, () =>'
    ' n.connect(p).on("data", (d) => { process.stdout.write(String(d)); s.close(); }));'
)
NODE_TEST = 'import test from "node:test";\ntest("ok", () => {});\n'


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


@pytest.mark.skipif(not (TOOLCHAIN / "node").exists(), reason="needs Homebrew node")
def test_toolchain_works_under_tightened_profile(tmp_path: Path) -> None:
    home = Path.home().resolve()
    root = home / f".hstack-test-{uuid.uuid4().hex}"
    try:
        tier1 = root / "work" / "tier1"
        tier1.mkdir(parents=True)
        (tier1 / "a.test.mjs").write_text(NODE_TEST, encoding="utf-8")
        sandbox_tmp = tmp_path / "tmp"
        sandbox_tmp.mkdir()
        profile = tmp_path / "profile.sb"
        profile.write_text(
            build_sandbox_profile(tier1, sandbox_tmp, JEV_IOS_BRIDGE_ALLOW), encoding="utf-8"
        )
        env = build_tier1_env(TOOLCHAIN, sandbox_tmp)
        git_script = (
            "git init -q r && cd r && git -c user.name=t -c user.email=t@example.invalid "
            "commit -q --allow-empty -m x && git cat-file -t HEAD"
        )
        for command, expected in (
            (("node", "--test", "a.test.mjs"), None),
            (("npm", "--version"), None),
            (("/bin/sh", "-c", git_script), "commit\n"),
            (("node", "-e", HTTP_SCRIPT), "ok"),
            (("node", "-e", UNIX_SOCKET_SCRIPT), "unix"),
            (("/bin/ps", "-p", "1"), None),
        ):
            result = run_sandboxed_command(command, tier1, profile, env, 60)
            assert result.exit_code == 0, f"{command[0]}: {result.stderr[-500:]}"
            if expected is not None:
                assert result.stdout == expected
    finally:
        shutil.rmtree(root, ignore_errors=True)
