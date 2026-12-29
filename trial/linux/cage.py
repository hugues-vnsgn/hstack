"""Turns a small description into the arguments of `bwrap`. Throwaway code of the trial L0.

    cage.py args <spec.json>                 prints the arguments
    cage.py run <spec.json> -- <program> ... starts the program in the cage

A worker: {"kind": "worker", "workspace", "write": true, "tmp", "home", "programs": [],
           "read": [], "door": "<socket>"}
A check:  {"kind": "check", "checkout", "tmp", "home", "user_home", "read": [], "tool_dirs": []}
"""
import ctypes
import json
import os
import platform
import signal
import struct
import subprocess
import sys

BWRAP = "/usr/bin/bwrap"
DOOR_PROGRAM = os.path.join(os.path.dirname(os.path.abspath(__file__)), "door.py")
DOOR = "/run/hstack/door"  # short, because a socket path has at most 107 bytes

FLAGS = ["--unshare-user", "--disable-userns", "--unshare-pid", "--unshare-net", "--unshare-ipc",
         "--unshare-uts", "--unshare-cgroup", "--die-with-parent", "--cap-drop", "ALL"]

# What a worker sees of the system, if it is there. The reasons are in the report of L0.
TRIPLET = f"/usr/lib/{platform.machine()}-linux-gnu"
WORKER_SYSTEM = [
    *([TRIPLET] if os.path.isdir(TRIPLET) else ["/usr/lib64", "/usr/lib"]),
    "/usr/lib/ld-linux-aarch64.so.1", "/usr/lib64/ld-linux-x86-64.so.2", "/etc/ld.so.cache",
    "/etc/ssl/certs", "/usr/share/ca-certificates", "/usr/local/share/ca-certificates",
    "/etc/ssl/openssl.cnf", "/usr/lib/ssl", "/etc/passwd", "/etc/group", "/etc/nsswitch.conf", "/etc/hosts",
    "/etc/localtime", "/usr/share/zoneinfo",
]
CHECK_SYSTEM = ["/usr", "/etc", "/opt"]
TOP_LINKS = ["/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32"]


def seccomp(machine=None):
    """The filter as the bytes that the kernel takes. All it does not name is allowed."""
    arch, socket_nr, *numbers = {
        "x86_64": (0xC000003E, 41, 248, 249, 250, 425, 426, 427),
        "aarch64": (0xC00000B7, 198, 217, 218, 219, 425, 426, 427),
    }[machine or platform.machine()]
    load, equal, at_least, end = 0x20, 0x15, 0x35, 0x06
    allow, no_call, no_family = 0x7FFF0000, 0x00050000 | 38, 0x00050000 | 97
    # (code, jump if true, jump if false, value). A jump is a label, turned into a distance below.
    lines = [(load, None, None, 4),                       # the processor type of the call
             (equal, None, "no call", arch),              # so no 32-bit call either
             (load, None, None, 0),                       # its number
             (at_least, "no call", None, 0x40000000),     # the x32 calls of x86-64
             *[(equal, "no call", None, number) for number in numbers],
             (equal, None, "allow", socket_nr),
             (load, None, None, 16),                      # the low half of its first argument
             (equal, "no family", "allow", 40),           # AF_VSOCK
             ("allow", end, allow), ("no call", end, no_call), ("no family", end, no_family)]
    labels = {line[0]: at for at, line in enumerate(lines) if isinstance(line[0], str)}
    code = b""
    for at, line in enumerate(lines):
        if isinstance(line[0], str):
            code += struct.pack("=HBBI", line[1], 0, 0, line[2])
        else:
            jumps = [labels[label] - at - 1 if label else 0 for label in line[1:3]]
            code += struct.pack("=HBBI", line[0], *jumps, line[3])
    return code


def system(paths):
    """Mounts for folders of the system, and the links that lead to them, such as /lib."""
    found = []
    for path in TOP_LINKS:
        if os.path.islink(path):
            found += ["--symlink", os.readlink(path), path]
        elif os.path.isdir(path) and "/usr" in paths:
            found += ["--ro-bind", path, path]
    # The source of a mount is followed to the real file. So a link becomes the file itself.
    return found + [word for path in paths if os.path.exists(path)
                    for word in ("--ro-bind", path, path)]


def arguments(spec):
    """All arguments but the filter and the program."""
    def mount(flag, *paths):
        return [word for path in paths for word in (flag, path, path)]

    # Only to see that an attack does get through when a wall is missing.
    dropped = os.environ.get("L0_DROP", "").split()
    base = [*(flag for flag in FLAGS if flag not in dropped), "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]
    if spec["kind"] == "worker":
        work = spec["workspace"]
        rest = [*system(WORKER_SYSTEM),
                *mount("--ro-bind", *spec.get("read", [])),
                *mount("--ro-bind", *map(os.path.realpath, spec["programs"])),
                *mount("--bind", spec["home"], spec["tmp"]),
                *mount("--bind" if spec["write"] else "--ro-bind", work)]
        git = os.path.join(work, ".git")
        if os.path.lexists(git) and "git" not in dropped:
            rest += mount("--ro-bind", git)
        if spec.get("door"):
            rest += ["--ro-bind", spec["door"], DOOR]
    else:
        work = spec["checkout"]
        rest = [*system(CHECK_SYSTEM),
                *mount("--ro-bind", *spec.get("read", [])),
                *mount("--ro-bind", *map(os.path.realpath, spec.get("tool_dirs", []))),
                *mount("--bind", spec["tmp"], spec["home"], work)]
    return [*base, *rest, "--remount-ro", "/", "--chdir", work]


def link_tool_dirs(spec):
    """Puts a link to each tool folder at the same place in the check's own home."""
    for folder in spec.get("tool_dirs", []):
        link = os.path.join(spec["home"], os.path.relpath(folder, spec["user_home"]))
        os.makedirs(os.path.dirname(link), exist_ok=True)
        if not os.path.lexists(link):
            os.symlink(folder, link)


def die_with(parent):
    """Closes the moment before `--die-with-parent` counts. Runs between fork and exec."""
    prctl = ctypes.CDLL(None).prctl

    def prepare():
        prctl(1, signal.SIGKILL, 0, 0, 0)  # PR_SET_PDEATHSIG
        if os.getppid() != parent:
            os._exit(1)
    return prepare


def start(spec, command, env, with_filter=True, guard=True, is_bare=False, **options):
    """Starts the program as hStack would: in a session of its own, with only its own `env`.

    `is_bare` leaves out the process 1 of door.py. Then `bwrap` is process 1, and there is no door.
    """
    link_tool_dirs(spec)
    code, (watched, held) = os.memfd_create("filter", 0), os.pipe()
    dropped = os.environ.get("L0_DROP", "").split()
    if not is_bare:
        path = DOOR if spec.get("door") else "-"
        command = [os.path.realpath(sys.executable), DOOR_PROGRAM, "inside",
                   "-1" if "pipe" in dropped else str(watched), path, "--", *command]
    try:
        os.write(code, seccomp())
        os.lseek(code, 0, 0)
        flags = [*(["--seccomp", str(code)] if with_filter else []),
                 *([] if is_bare or "--unshare-pid" in dropped else ["--as-pid-1"])]
        process = subprocess.Popen(
            [BWRAP, *arguments(spec), *flags, "--", *command], env=env, pass_fds=[code, watched],
            start_new_session=True, preexec_fn=die_with(os.getpid()) if guard else None, **options)
        process.held = open(held, "wb")  # open as long as hStack lives and knows the process
        return process
    finally:
        os.close(code)
        os.close(watched)


if __name__ == "__main__":
    with open(sys.argv[2]) as file:
        given = json.load(file)
    if sys.argv[1] == "args":
        print(" ".join(arguments(given)).replace(" --", " \\\n  --"))
    else:
        sys.exit(start(given, sys.argv[4:], dict(os.environ)).wait())
