import re
import shutil
import subprocess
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
from factory.sandbox import build_worker_profile, sandbox_argv
from factory.types import DriverName, SandboxAllow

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
STUB_CLI = """#!/bin/bash
case "$1" in
  read) IFS= read -r line < "$2" && printf '%s\\n' "$line" ;;
  write) printf 'w\\n' > "$2" ;;
  exec) /bin/cat "$2" ;;
esac
"""


@pytest.mark.parametrize(
    "allow",
    [
        JEV_IOS_BRIDGE_ALLOW,
        ("localhost", "sqlite_jdbc_native_lib"),
        ("localhost", "sysv_ipc"),
        (),
    ],
    ids=["jev-ios-bridge", "gradle-sqlite", "postgresql", "zero-allow"],
)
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


def test_worker_profile_confines_a_stub_cli_to_its_clone_and_attempt_dirs() -> None:
    home = Path.home().resolve()
    root = home / f".hstack-test-{uuid.uuid4().hex}"
    try:
        clone = root / ".hstack" / "work" / "run 1 (odd)"
        attempt = root / ".hstack" / "runs" / "run 1" / "attempts" / "builder-1"
        tmp, attempt_home = attempt / "tmp", attempt / "home"
        holdout_files = root / ".hstack" / "holdouts" / "repo" / "suite" / "files"
        for folder in (clone, tmp, attempt_home, holdout_files, root / "bin"):
            folder.mkdir(parents=True)
        (clone / "in.txt").write_text("inside\n", encoding="utf-8")
        outside = {
            "holdout": holdout_files / "suite.txt",
            "holdout_manifest": holdout_files.parent / "holdout.toml",
            "home_marker": root / "marker.txt",
            "attempt_artifact": attempt / "raw.json",
            "clone_sibling": clone.parent / "other.txt",
        }
        for path in outside.values():
            path.write_text("secret\n", encoding="utf-8")
        stub = root / "bin" / "agy"
        stub.write_text(STUB_CLI, encoding="utf-8")
        stub.chmod(0o755)
        profile = attempt / "worker.sb"
        profile.write_text(
            build_worker_profile(
                "agy",
                workspace_dir=clone,
                tmp_dir=tmp,
                home_dir=attempt_home,
                binaries=(stub, Path("/bin/bash")),
            ),
            encoding="utf-8",
        )
        env = {"PATH": "/usr/bin:/bin", "HOME": str(attempt_home), "TMPDIR": str(tmp)}

        def run(*argv: str) -> tuple[int | None, str, str]:
            done = run_sandboxed_command((str(stub), *argv), clone, profile, env, 30)
            return done.exit_code, done.stdout, done.stderr

        assert run("read", "in.txt") == (0, "inside\n", "")
        for target in (clone / "out.txt", tmp / "t", attempt_home / "h"):
            assert run("write", str(target))[0] == 0
            assert target.read_text(encoding="utf-8") == "w\n"
        for name, path in outside.items():
            code, out, err = run("read", str(path))
            assert (code, out) == (1, ""), name
            assert EPERM in err, name
        escape = root / "escape.txt"
        code, _, err = run("write", str(escape))
        assert code != 0 and EPERM in err and not escape.exists()
        code, out, _ = run("exec", str(clone / "in.txt"))
        assert code != 0 and out == ""
    finally:
        shutil.rmtree(root, ignore_errors=True)


@pytest.mark.parametrize("cli", ["agy", "claude"])
def test_a_live_worker_cannot_plant_a_command_in_any_git_folder(
    tmp_path: Path, cli: DriverName
) -> None:
    """hStack runs Git in the clone after the worker, outside the sandbox. A filter, a hook or a
    diff command in a Git folder would then run as the user."""
    clone, tmp, home = (tmp_path / name for name in ("clone", "tmp", "home"))
    for folder in (clone / "sub", tmp, home):
        folder.mkdir(parents=True)
    subprocess.run(["/usr/bin/git", "init", "-q", str(clone)], check=True)
    subprocess.run(["/usr/bin/git", "init", "-q", str(tmp / "prepared")], check=True)
    before = (clone / ".git" / "config").read_bytes()
    programs = [Path("/bin") / name for name in ("bash", "cat", "ln", "mkdir", "mv", "rm")]
    # /usr/bin/perl starts the perl of its version, such as perl5.34.
    perls = Path("/usr/bin").glob("perl*")
    programs += [path for path in perls if re.fullmatch(r"perl[0-9.]*", path.name)]
    profile = tmp_path / "worker.sb"
    profile.write_text(
        build_worker_profile(
            cli,
            workspace_dir=clone,
            tmp_dir=tmp,
            home_dir=home,
            binaries=tuple(programs),
        ),
        encoding="utf-8",
    )
    env = {"PATH": "/usr/bin:/bin", "TMPDIR": str(tmp)}

    def run(script: str) -> tuple[int | None, str]:
        done = run_sandboxed_command(("/bin/bash", "-c", script), clone, profile, env, 30)
        return done.exit_code, done.stderr

    assert run("cat .git/config") == (0, "")
    for script in (
        "echo x >> .git/config",
        "echo x > .GIT/config",
        "echo x > .git/info/attributes",
        "echo x > .git/hooks/pre-commit",
        "rm .git/config",
        "mv .git old",
        "mkdir sub/.git",
        "mkdir sub/.Git",
        "echo 'gitdir: ../planted' > sub/.git",
        "mkdir planted && mv planted sub/.git",
        "ln -s planted sub/.git",
        "ln .git/config other && echo x >> other",
        "mkdir -p $TMPDIR/nested/.git",
        'mv "$PWD" $TMPDIR/moved',
        # clonefileat(2) copies the folder with its .git in one call.
        """perl -e '($from, $to) = ("$ENV{TMPDIR}/prepared", "copy");
        syscall(462, -2, $from, -2, $to, 0) == 0 or die $!'""",
    ):
        code, err = run(script)
        assert code != 0 and EPERM in err, script
    assert (clone / ".git" / "config").read_bytes() == before
    assert not (clone / "sub" / ".git").is_symlink() and not (clone / "sub" / ".git").exists()

    for name in (".gitattributes", ".gitignore", "sub/x.git", "sub/.github"):
        assert run(f"echo x > {name}") == (0, ""), name


def test_a_live_read_only_workspace_refuses_every_write(tmp_path: Path) -> None:
    checkout, tmp, home = (tmp_path / name for name in ("checkout", "tmp", "home"))
    for folder in (checkout, tmp, home):
        folder.mkdir()
    (checkout / "in.txt").write_text("inside\n", encoding="utf-8")
    profile = tmp_path / "worker.sb"
    profile.write_text(
        build_worker_profile(
            "claude",
            workspace_dir=checkout,
            tmp_dir=tmp,
            home_dir=home,
            binaries=(Path("/bin/bash"), Path("/bin/cat"), Path("/bin/chmod"), Path("/bin/rm")),
            read_only_workspace=True,
        ),
        encoding="utf-8",
    )
    env = {"PATH": "/usr/bin:/bin", "TMPDIR": str(tmp)}

    def run(script: str) -> tuple[int | None, str, str]:
        done = run_sandboxed_command(("/bin/bash", "-c", script), checkout, profile, env, 30)
        return done.exit_code, done.stdout, done.stderr

    assert run("cat in.txt && echo t > $TMPDIR/t") == (0, "inside\n", "")
    for script in ("echo w > new.txt", "echo w > in.txt", "rm in.txt", "chmod 777 in.txt"):
        code, _, err = run(script)
        assert code != 0 and EPERM in err, script
    assert [path.name for path in checkout.iterdir()] == ["in.txt"]
    assert (checkout / "in.txt").read_text(encoding="utf-8") == "inside\n"


def test_a_live_read_only_dir_is_readable_and_refuses_every_write(tmp_path: Path) -> None:
    clone, tmp, home, crate, other = (
        tmp_path / name for name in ("clone", "tmp", "home", "src/axum-0.8.1", "src/other")
    )
    for folder in (clone, tmp, home, crate, other):
        folder.mkdir(parents=True)
    (crate / "lib.rs").write_text("source\n", encoding="utf-8")
    (other / "lib.rs").write_text("closed\n", encoding="utf-8")
    (crate / "link").symlink_to(other / "lib.rs")
    programs = ("bash", "cat", "chmod", "ls", "rm")
    profile = tmp_path / "worker.sb"
    profile.write_text(
        build_worker_profile(
            "claude",
            workspace_dir=clone,
            tmp_dir=tmp,
            home_dir=home,
            binaries=[Path("/bin") / name for name in programs],
            read_dirs=(crate,),
        ),
        encoding="utf-8",
    )
    env = {"PATH": "/usr/bin:/bin", "TMPDIR": str(tmp)}

    def run(script: str) -> tuple[int | None, str, str]:
        command = ("/bin/bash", "-c", script, "bash", str(crate))
        done = run_sandboxed_command(command, clone, profile, env, 30)
        return done.exit_code, done.stdout, done.stderr

    assert run('ls "$1" && cat "$1/lib.rs"') == (0, "lib.rs\nlink\nsource\n", "")
    for script in (
        'echo w > "$1/new.txt"',
        'echo w > "$1/lib.rs"',
        'rm "$1/lib.rs"',
        'chmod 777 "$1/lib.rs"',
        'cat "$1/link"',
        'cat "$1/../other/lib.rs"',
        'ls "$1/.."',
    ):
        code, out, err = run(script)
        assert code != 0 and out == "" and EPERM in err, script
    assert sorted(path.name for path in crate.iterdir()) == ["lib.rs", "link"]
    assert (crate / "lib.rs").read_text(encoding="utf-8") == "source\n"


def test_live_tier1_sandbox_reads_its_overlay_but_never_the_holdout_root() -> None:
    home = Path.home().resolve()
    root = home / f".hstack-test-{uuid.uuid4().hex}"
    script = 'grep -qx "hello world" src/app.txt && echo holdout-ok\n'
    try:
        stored = root / "holdouts" / "widgets" / "behavior" / "files" / "tests" / "hidden.sh"
        scratch = root / "hstack-holdout-x"
        checkout, tmp = scratch / "checkout", scratch / "tmp"
        for folder in (stored.parent, checkout / "tests", checkout / "src", tmp):
            folder.mkdir(parents=True)
        stored.write_text(script, encoding="utf-8")
        (checkout / "tests" / "hidden.sh").write_text(script, encoding="utf-8")
        (checkout / "src" / "app.txt").write_text("hello world\n", encoding="utf-8")
        profile = scratch / "profile.sb"
        profile.write_text(
            build_sandbox_profile(checkout, tmp, JEV_IOS_BRIDGE_ALLOW), encoding="utf-8"
        )
        env = build_tier1_env(Path("/usr/bin"), tmp)
        ok = run_sandboxed_command(("/bin/sh", "tests/hidden.sh"), checkout, profile, env, 30)
        assert (ok.exit_code, ok.stdout) == (0, "holdout-ok\n"), ok.stderr
        for target in (stored, stored.parents[2] / "holdout.toml"):
            target.touch()
            stolen = run_sandboxed_command(("/bin/cat", str(target)), checkout, profile, env, 30)
            assert (stolen.exit_code, stolen.stdout) == (1, "")
            assert EPERM in stolen.stderr
    finally:
        shutil.rmtree(root, ignore_errors=True)


@pytest.mark.parametrize("kind", ["agy", "claude"])
def test_worker_profiles_compile(tmp_path: Path, kind: DriverName) -> None:
    clone, tmp, home = (tmp_path / name for name in ("clone", "tmp", "home"))
    for path in (clone, tmp, home):
        path.mkdir()
    profile = tmp_path / "worker.sb"
    profile.write_text(
        build_worker_profile(
            kind,
            workspace_dir=clone,
            tmp_dir=tmp,
            home_dir=home,
            binaries=(Path("/usr/bin/true"),),
        ),
        encoding="utf-8",
    )
    done = subprocess.run(
        sandbox_argv(profile, ["/usr/bin/true"]),
        cwd=clone,
        capture_output=True,
        text=True,
        timeout=30,
    )
    assert done.returncode == 0, done.stderr


@pytest.mark.parametrize("allow", [("sysv_ipc",), ("localhost",)], ids=["sysv", "localhost"])
def test_sysv_ipc_opens_shared_memory_and_semaphores(
    tmp_path: Path, allow: tuple[SandboxAllow, ...]
) -> None:
    tier1, sandbox_tmp = tmp_path / "tier1", tmp_path / "tmp"
    tier1.mkdir()
    sandbox_tmp.mkdir()
    profile = tmp_path / "profile.sb"
    profile.write_text(build_sandbox_profile(tier1, sandbox_tmp, allow), encoding="utf-8")
    env = build_tier1_env(Path("/usr/bin"), sandbox_tmp)
    # macOS keeps the object that a refused shmget or semget made, so only this side creates them.
    for create, use, kind in (
        ("shmget(0, 64, 01600)", 'shmread($ARGV[0], $b, 0, 64) or die "$!\\n"', "-m"),
        ("semget(0, 1, 01600)", 'semctl($ARGV[0], 0, 5, 0) or die "$!\\n"', "-s"),
    ):
        made = subprocess.run(["/usr/bin/perl", "-e", f"print {create}"], capture_output=True)
        ident = str(int(made.stdout))
        try:
            command = ("/usr/bin/perl", "-e", use, ident)
            done = run_sandboxed_command(command, tier1, profile, env, 30)
        finally:
            subprocess.run(["/usr/bin/ipcrm", kind, ident], check=True)
        assert (done.exit_code == 0) == ("sysv_ipc" in allow), done.stderr
        assert (EPERM in done.stderr) == ("sysv_ipc" not in allow)


@pytest.mark.parametrize("allow", [("sqlite_jdbc_native_lib",), ()], ids=["sqlite", "none"])
def test_sqlite_jdbc_rule_allows_only_its_native_library_names(
    tmp_path: Path, allow: tuple[SandboxAllow, ...]
) -> None:
    getconf = ["/usr/bin/getconf", "DARWIN_USER_TEMP_DIR"]
    user_tmp = Path(subprocess.run(getconf, capture_output=True, text=True).stdout.strip())
    user_tmp = user_tmp.resolve()
    assert user_tmp.parts[1:4] == ("private", "var", "folders") and len(user_tmp.parts) == 7
    tier1, sandbox_tmp = tmp_path / "tier1", tmp_path / "tmp"
    tier1.mkdir()
    sandbox_tmp.mkdir()
    profile = tmp_path / "profile.sb"
    profile.write_text(build_sandbox_profile(tier1, sandbox_tmp, allow), encoding="utf-8")
    env = build_tier1_env(Path("/usr/bin"), sandbox_tmp)
    library = user_tmp / f"sqlite-3.53.4.0-{uuid.uuid4()}-libsqlitejdbc.dylib"
    targets = {library: bool(allow), library.with_name(f"{library.name}.lck"): bool(allow)}
    targets[user_tmp / f"other-{uuid.uuid4()}.dylib"] = False
    try:
        for target, allowed in targets.items():
            command = ("/bin/sh", "-c", ': > "$1"', "sh", str(target))
            result = run_sandboxed_command(command, tier1, profile, env, 30)
            assert (result.exit_code == 0) == allowed, (target.name, result.stderr)
            assert target.exists() == allowed
    finally:
        for target in targets:
            target.unlink(missing_ok=True)
