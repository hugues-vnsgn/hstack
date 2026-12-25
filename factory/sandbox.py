import os
from collections.abc import Sequence
from pathlib import Path

from factory.types import DriverName

SANDBOX_EXEC = "sandbox-exec"

_PROFILE_FORBIDDEN = ('"', "\\", "\n", "\r", "\x00")
_SYSTEM_READ = tuple(
    Path(p) for p in ("/System", "/usr", "/bin", "/sbin", "/private/etc", "/dev", "/opt/homebrew")
)
_SYSTEM_METADATA = tuple(
    Path(p)
    for p in (
        "/",
        "/private",
        "/private/tmp",
        "/tmp",
        "/etc",
        "/var",
        "/private/var",
        "/opt",
        "/Library",
        "/Applications",
    )
)
_KEYCHAIN_READ = (Path("/Library/Keychains"), Path("/private/var/db/mds"))
_SECURITY = Path("/usr/bin/security")
_CLAUDE_LOCKS = (".oauth_refresh.lock", ".storage-write.lock")


def safe_profile_path(path: Path) -> str:
    text = str(path)
    if any(ch in text for ch in _PROFILE_FORBIDDEN):
        raise ValueError(f"path {text!r} contains a character unsafe in a sandbox profile")
    return text


def sandbox_argv(profile: Path, command: Sequence[str]) -> list[str]:
    return [SANDBOX_EXEC, "-f", str(profile), "--", *command]


def _filters(kind: str, paths: Sequence[Path]) -> str:
    return " ".join(f'({kind} "{safe_profile_path(path)}")' for path in dict.fromkeys(paths))


def build_worker_profile(
    cli: DriverName,
    *,
    workspace_dir: Path,
    tmp_dir: Path,
    home_dir: Path,
    binaries: Sequence[Path],
    read_files: Sequence[Path] = (),
    read_dirs: Sequence[Path] = (),
    read_only_workspace: bool = False,
) -> str:
    if not binaries:
        raise ValueError("a worker profile needs at least one binary")
    for path in (workspace_dir, tmp_dir, home_dir, *binaries, *read_files, *read_dirs):
        safe_profile_path(path)
    workspace, tmp, home = (path.resolve() for path in (workspace_dir, tmp_dir, home_dir))
    dirs = [path.resolve() for path in read_dirs]
    for root in (workspace, tmp, *dirs):
        if home.is_relative_to(root):
            raise ValueError(f"sandbox root {root} would expose the home directory {home}")
    programs = [path for binary in binaries for path in (binary.absolute(), binary.resolve())]
    files = [path.resolve() for path in read_files]
    writable = [tmp] if read_only_workspace else [workspace, tmp]
    home_trees: list[Path] = []
    locks: list[Path] = []
    if cli == "agy":
        writable.append(home)
    else:
        programs.append(_SECURITY)
        files += [home / ".claude.json", home / ".CFUserTextEncoding"]
        home_trees.append(home / "Library" / "Keychains")
        locks += [home / ".claude" / lock for lock in _CLAUDE_LOCKS]
    ancestors = [*_SYSTEM_METADATA]
    for target in (workspace, *writable, *programs, *files, *home_trees, *locks, *dirs):
        ancestors += reversed(target.parents)
    lines = [
        "(version 1)",
        "(deny default)",
        '(import "system.sb")',
        f"(allow process-exec {_filters('literal', programs)})",
        "(allow process-fork)",
        "(allow signal (target self))",
        "(allow signal (target same-sandbox))",
        "(allow sysctl-read)",
        "(allow ipc-posix-shm*)",
        "(allow system-socket)",
        "(allow system-info)",
        f"(allow file-read* {_filters('subpath', _SYSTEM_READ)})",
        '(allow file-read* (literal "/Library/Preferences/com.apple.networkd.plist"))',
        f"(allow file-read-metadata {_filters('literal', ancestors)})",
        f"(allow file-read* {_filters('literal', [*programs, *files])})",
        f"(allow file-read* file-write* {_filters('subpath', writable)})",
        '(allow file-write* (literal "/dev/null") (literal "/dev/zero") (literal "/dev/tty")'
        ' (literal "/dev/dtracehelper"))',
        '(allow file-ioctl (literal "/dev/tty") (literal "/dev/null") (regex #"^/dev/ttys"))',
        '(allow network-outbound (remote tcp "*:443"))',
        "(allow network-outbound (remote unix-socket"
        ' (path-literal "/private/var/run/mDNSResponder")))',
    ]
    if read_only_workspace:
        lines.append(f"(allow file-read* {_filters('subpath', [workspace])})")
    if dirs:
        lines.append(f"(allow file-read* {_filters('subpath', dirs)})")
    if cli == "agy":
        lines += [
            '(deny mach-lookup (global-name "com.apple.SecurityServer"))',
            '(allow network-bind (local ip "localhost:*"))',
            '(allow network-inbound (local ip "localhost:*"))',
        ]
    else:
        tmp_s = safe_profile_path(tmp)
        lines += [
            '(allow mach-lookup (global-name "com.apple.SecurityServer")'
            ' (global-name "com.apple.securityd.xpc"))',
            "(allow user-preference-read)",
            f"(allow file-read* {_filters('subpath', [*_KEYCHAIN_READ, *home_trees])}"
            ' (literal "/private/var/run/systemkeychaincheck.done"))',
            '(allow file-read-metadata (literal "/Library/Application Support"))',
            f"(allow file-read* file-write* {_filters('literal', locks)})",
            f'(allow file-write* (subpath "/private/var/db/mds/messages/{os.getuid()}"))',
            "(allow network-outbound (remote unix-socket"
            ' (path-literal "/private/var/run/systemkeychaincheck.socket")))',
            f'(allow network-bind network-inbound (local unix-socket (subpath "{tmp_s}")))',
            f'(allow network-outbound (remote unix-socket (subpath "{tmp_s}")))',
        ]
    # hStack runs Git in the clone afterwards, outside the sandbox. A filter or a hook in a Git
    # folder that a worker made, changed or brought there would run with it. So no worker writes to
    # a `.git`, moves its clone away or copies a whole folder in one call, for which macOS does not
    # check what is inside. The last rule that matches counts, so these stay at the end.
    lines += [
        '(deny file-write* (regex #"/[.]git(/|$)"))',
        f"(deny file-write* {_filters('literal', [workspace])})",
        "(deny file-clone)",
    ]
    return "\n".join(lines) + "\n"
