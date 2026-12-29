"""What real tools need in the cages. Throwaway code of the trial L0, made for the VM.

    tools.py prepare         makes the projects and fetches what they need, with the network
    tools.py [word ...]      runs each case in its cage, takes away one mount at a time, and
                             lists the files that a tool asked for and that only the cage lacks
"""
import json
import os
import re
import shutil
import subprocess
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cage  # noqa: E402

HOME = os.path.expanduser("~")
WORK = HOME + "/l0-projects"
CARGO_BIN, UV = HOME + "/.cargo/bin", HOME + "/.local/bin/uv"
GRADLE = WORK + "/gradle-9.8.1/bin"
CLAUDE = HOME + "/.local/bin/claude"
CLAUDE_NPM = HOME + "/claude-npm/node_modules/.bin/claude"

FILES = {
    "cargo/Cargo.toml": '[package]\nname = "demo"\nversion = "0.1.0"\nedition = "2021"\n'
                        '[dependencies]\nitoa = "1"\nlibc = "0.2"\n[build-dependencies]\ncc = "1"\n',
    "cargo/build.rs": 'fn main() { cc::Build::new().file("one.c").compile("one"); }\n',
    "cargo/one.c": "int one(void) { return 1; }\n",
    "cargo/src/lib.rs": 'extern "C" { fn one() -> i32; }\n#[test]\nfn works() {\n'
                        "    assert_eq!(itoa::Buffer::new().format(unsafe { one() }), \"1\");\n"
                        '    std::net::TcpListener::bind("127.0.0.1:0").unwrap();\n}\n',
    "npm/package.json": '{"name":"demo","version":"1.0.0","scripts":{"test":"mocha test.js"},'
                        '"dependencies":{"is-odd":"3.0.1"},"devDependencies":{"mocha":"10.7.3"}}\n',
    "npm/test.js": 'const odd = require("is-odd");\nit("works", done => {\n'
                   '  if (!odd(3)) throw 1;\n'
                   '  require("http").createServer().listen(0, "127.0.0.1", () => process.exit(0));\n'
                   "});\n",
    "gradle/settings.gradle": 'rootProject.name = "demo"\n',
    "gradle/build.gradle": 'plugins { id "java" }\nrepositories { mavenCentral() }\n'
                           'dependencies { testImplementation "junit:junit:4.13.2" }\n',
    "gradle/src/test/java/DemoTest.java": "import org.junit.Test;\npublic class DemoTest {\n"
        "  @Test public void works() throws Exception {\n"
        '    new java.net.ServerSocket(0, 1, java.net.InetAddress.getByName("127.0.0.1")).close();\n'
        "  }\n}\n",
    "pytest/test_demo.py": "import multiprocessing, socket, subprocess, sys\n"
        "def test_works(tmp_path):\n"
        '    assert multiprocessing.get_context("spawn").Lock()\n'
        '    socket.create_server(("127.0.0.1", 0)).close()\n'
        '    assert subprocess.check_output([sys.executable, "-c", "print(1)"]) == b"1\\n"\n',
}


def sh(command, folder, **env):
    print("+", command)
    subprocess.run(command, shell=True, check=True, cwd=folder, env={**os.environ, **env})


def prepare():
    shutil.rmtree(WORK, ignore_errors=True)
    for name, text in FILES.items():
        os.makedirs(os.path.dirname(f"{WORK}/{name}"), exist_ok=True)
        with open(f"{WORK}/{name}", "w") as file:
            file.write(text)
    # Each `seed` is what setup would leave in the cached home folder.
    sh(f"{CARGO_BIN}/cargo fetch", WORK + "/cargo", CARGO_HOME=WORK + "/seed-cargo/.cargo",
       PATH=CARGO_BIN + ":/usr/bin:/bin")
    sh("npm install --no-audit --no-fund", WORK + "/npm")
    sh("curl -fsSLo gradle.zip https://services.gradle.org/distributions/gradle-9.8.1-bin.zip"
       " && unzip -q gradle.zip && rm gradle.zip", WORK)
    sh(f"{GRADLE}/gradle test --no-daemon -q && rm -r build .gradle", WORK + "/gradle",
       GRADLE_USER_HOME=WORK + "/seed-gradle/.gradle")
    sh(f"{UV} venv -q --python 3.13 .venv && {UV} pip install -q pytest", WORK + "/pytest")


def case_worker(name, program, *arguments):
    return {"name": name, "kind": "worker", "programs": [program], "read": [],
            "command": [os.path.realpath(program), *arguments]}


def case_check(name, project, command, path=(), tool_dirs=(), seed=None, env=None):
    return {"name": name, "kind": "check", "project": project, "command": command,
            "read": list(path), "tool_dirs": list(tool_dirs), "seed": seed, "env": env or {}}


GRADLE_ENV = {"GRADLE_USER_HOME": "{home}/.gradle"}
RUSTUP = HOME + "/.rustup"
CARGO = ["cargo", "test", "--offline", "-q"]
PYTEST = [".venv/bin/python", "-m", "pytest", "-q"]
CASES = [
    case_worker("claude (installer)", CLAUDE, "--version"),
    case_worker("claude (npm)", CLAUDE_NPM, "--version"),
    case_worker("agy", HOME + "/.local/bin/agy", "--version"),
    case_worker("claude --help", CLAUDE, "--help"),
    case_worker("agy --help", HOME + "/.local/bin/agy", "--help"),
    case_check("cargo", "cargo", CARGO, [CARGO_BIN], [RUSTUP],
               "seed-cargo"),
    case_check("cargo, no tool_dirs", "cargo", CARGO, [CARGO_BIN], [],
               "seed-cargo"),
    case_check("npm", "npm", ["npm", "test"]),
    case_check("gradle", "gradle", ["gradle", "test", "--offline", "--no-daemon", "-q"],
               [WORK + "/gradle-9.8.1"], [], "seed-gradle", GRADLE_ENV),
    case_check("gradle, only its bin folder", "gradle", ["gradle", "test", "--offline", "-q"],
               [WORK + "/gradle-9.8.1/bin"], [], "seed-gradle", GRADLE_ENV),
    case_check("pytest", "pytest", PYTEST, [], [HOME + "/.local/share/uv/python"]),
    case_check("pytest, no tool_dirs", "pytest", PYTEST),
    # Each half of `tool_dirs` alone: the real path without the link, and the other way round.
    {**case_check("cargo, tool folder without the link", "cargo", CARGO, [CARGO_BIN], [],
                  "seed-cargo"), "read": [CARGO_BIN, RUSTUP]},
    {**case_check("pytest, tool folder only in the own home", "pytest", PYTEST),
     "extra": [HOME + "/.local/share/uv/python", "{home}/.local/share/uv/python"]},
]


def run(case, leave_out=(), trace=None):
    root = f"{HOME}/l0-attempt"
    shutil.rmtree(root, ignore_errors=True)
    work, tmp, home = f"{root}/clone", f"{root}/tmp", f"{root}/home"
    for folder in (root, tmp):
        os.makedirs(folder, exist_ok=True)
    if case.get("project"):
        shutil.copytree(f"{WORK}/{case['project']}", work, symlinks=True)
    else:
        os.makedirs(work)
    if case.get("seed"):
        shutil.copytree(f"{WORK}/{case['seed']}", home, symlinks=True)
    else:
        os.makedirs(home)
    spec = {**case, "workspace": work, "checkout": work, "write": True, "tmp": tmp, "home": home,
            "user_home": HOME}
    path = [f"{p}/bin" if os.path.isdir(p + "/bin") else p for p in case["read"]]
    env = {"PATH": ":".join([*path, "/usr/bin", "/bin"]), "HOME": home, "TMPDIR": tmp,
           "LANG": "C.UTF-8", **{k: v.format(home=home) for k, v in case.get("env", {}).items()}}
    saved = cage.WORKER_SYSTEM, cage.CHECK_SYSTEM, cage.BWRAP, cage.arguments
    try:
        cage.WORKER_SYSTEM = [p for p in cage.WORKER_SYSTEM if p not in leave_out]
        cage.CHECK_SYSTEM = [p for p in cage.CHECK_SYSTEM if p not in leave_out]
        original = saved[3]

        def without(spec):
            given = original(spec)
            if case.get("extra"):
                source, target = (word.format(home=home) for word in case["extra"])
                at = given.index("--remount-ro")
                given[at:at] = ["--ro-bind", source, target]
            for flag, path in (("--proc", "/proc"), ("--dev", "/dev"), ("--tmpfs", "/tmp")):
                if path in leave_out:
                    at = given.index(flag)
                    del given[at:at + 2]
            return given
        cage.arguments = without
        command = case["command"]
        options = {"stdout": subprocess.PIPE, "stderr": subprocess.STDOUT, "text": True,
                   "stdin": subprocess.DEVNULL}
        if trace:
            real_popen = subprocess.Popen

            def traced(argv, **more):
                return real_popen(["strace", "-f", "-qq", "-o", trace, "-e",
                                   "trace=file,connect", *argv], **more)
            subprocess.Popen = traced
        try:
            process = cage.start(spec, command, env, is_bare=True, **options)
        finally:
            if trace:
                subprocess.Popen = real_popen
        try:
            text = process.communicate(timeout=180)[0]
        except subprocess.TimeoutExpired:
            process.kill()
            text = "timed out"
        return process.returncode, " ".join(text.split())[:230]
    finally:
        cage.WORKER_SYSTEM, cage.CHECK_SYSTEM, cage.BWRAP, cage.arguments = saved


def asked(trace):
    """What the tool found, by folder, and what it missed although this computer has it."""
    found, missed = set(), set()
    with open(trace) as file:
        text = file.read()
    started = text.find("execve(", text.find("SECCOMP_SET_MODE_FILTER") + 1)
    for line in text[max(started, 0):].splitlines():
        match = re.search(r'\b(?:open|openat|stat|statx|newfstatat|access|faccessat2?|readlink|'
                          r'readlinkat|execve|connect)\(.*?"(/[^"]*)".*\) = (-?\d+)(?: (\w+))?', line)
        if not match or match[1].startswith((HOME, "/proc", "/dev", "/newroot", "/oldroot", "/tmp")):
            continue
        if match[2] == "-1":
            if match[3] == "ENOENT" and os.path.lexists(match[1]):
                missed.add(match[1])
        else:
            found.add(match[1])
    return found, missed


def main(words):
    for case in CASES:
        if words and not any(word in case["name"] for word in words):
            continue
        code, text = run(case)
        print(f"\n## {case['name']}: exit {code}: {text}", flush=True)
        if code:
            continue
        system = cage.WORKER_SYSTEM if case["kind"] == "worker" else cage.CHECK_SYSTEM
        gone, needed = [], []
        for path in [*system, "/proc", "/dev", "/tmp"]:
            if not os.path.exists(path):
                continue
            code, text = run(case, [*gone, path])
            if code:
                needed.append(f"  needs {path}: exit {code}: {text[:150]}")
            else:
                gone.append(path)
        print("\n".join(needed) or "  needs nothing")
        print("  starts without: " + " ".join(gone), flush=True)
        run(case, trace="/tmp/l0-trace")
        found, missed = asked("/tmp/l0-trace")
        outside_usr = sorted(p for p in found if not p.startswith("/usr/"))
        print("  opened outside /usr: " + " ".join(outside_usr))
        if case["kind"] == "worker":
            print("  opened in /usr: " + " ".join(sorted(found - set(outside_usr))))
        print("  asked for, there outside, not in the cage: " + " ".join(sorted(missed)), flush=True)


if __name__ == "__main__":
    if sys.argv[1:] == ["prepare"]:
        prepare()
    else:
        main(sys.argv[1:])
