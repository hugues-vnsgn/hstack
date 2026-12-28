#!/usr/bin/env python3
"""Refuse code for one operating system outside `crates/factory/src/os`.

A new system is then new files in `os` and nothing else. Comments are not read. A path in a string
of a `#[cfg(test)] mod` is allowed, because there it is data, such as a text whose paths must be
hidden. The other rules hold for tests too, because a test must compile on each system.
"""

import re
import sys
import tempfile
from collections.abc import Iterator
from pathlib import Path

CRATE = Path("crates/factory")
OS_MODULE = CRATE / "src/os"

# A comment, a string or a character. `'a` without a closing quote is a lifetime and stays code.
TOKEN = re.compile(
    r"""(?P<comment>//[^\n]*|/\*)
    |(?P<string>\b[bc]?r(?P<hashes>\#*)"(?s:.*?)"(?P=hashes)|(?:\b[bc])?"(?s:\\.|[^"\\])*")
    |(?P<char>'(?:\\'|\\[^'\n]+|[^'\\\n])')""",
    re.VERBOSE,
)
COMMENT_EDGE = re.compile(r"/\*|\*/")
CFG = re.compile(r"\bcfg(?:_attr)?\s*!?\s*\(")
SYSTEM_IN_CFG = re.compile(r"\b(?:target_(?:os|family|vendor|env)|unix|windows)\b")
TEST_MODULE = re.compile(r"#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{")
STD_OS = "uses std::os"
CODE_RULES = (
    (re.compile(r"\b(?:libc|rustix|signal_hook)\b"), "uses a crate for one system"),
    (re.compile(r"\bstd\s*::\s*os\b"), STD_OS),
    # The same, spread over a group, such as `use std::{fs, os::unix::fs::symlink}`.
    (re.compile(r"\bos\s*::\s*(?:\{[^;]*?\b)?(?:unix|windows|linux|macos|fd|raw)\b"), STD_OS),
)
SYSTEM_PATH = re.compile(
    r"(?<![\w.~/*)\]}-])/(?:usr|bin|sbin|opt|dev|etc|proc|private|var|tmp|System|Library|Applications)"
    r"(?![\w-])|(?<!\w)[A-Za-z]:[\\/]+(?:Windows|Program Files|ProgramData)\b"
)


def split(source: str) -> tuple[str, list[tuple[int, str]]]:
    """Give the code without comments and strings, at the same places, and the strings."""
    code: list[str] = []
    strings: list[tuple[int, str]] = []
    pos = 0
    while found := TOKEN.search(source, pos):
        end = found.end()
        if found[0] == "/*":
            depth = 1
            while depth and (edge := COMMENT_EDGE.search(source, end)):
                depth += 1 if edge[0] == "/*" else -1
                end = edge.end()
            end = len(source) if depth else end
        elif found["string"]:
            strings.append((found.start(), found["string"]))
        code += (source[pos : found.start()], re.sub(r"[^\n]", " ", source[found.start() : end]))
        pos = end
    return "".join((*code, source[pos:])), strings


def block_end(code: str, start: int, pair: str) -> int:
    """Find the end of the block that opens right before `start`."""
    depth = 1
    for at in range(start, len(code)):
        depth += (code[at] == pair[0]) - (code[at] == pair[1])
        if not depth:
            return at
    return len(code)


def faults(source: str) -> Iterator[tuple[int, str]]:
    code, strings = split(source)
    for found in CFG.finditer(code):
        if SYSTEM_IN_CFG.search(code, found.end(), block_end(code, found.end(), "()")):
            yield found.start(), "asks for the system with cfg"
    for rule, message in CODE_RULES:
        yield from ((found.start(), message) for found in rule.finditer(code))
    tests = [
        range(found.start(), block_end(code, found.end(), "{}"))
        for found in TEST_MODULE.finditer(code)
    ]
    for at, text in strings:
        if (path := SYSTEM_PATH.search(text)) and not any(at in test for test in tests):
            yield at, f"holds the system path {path[0]}"


def check(root: Path) -> list[str]:
    """Name each place that breaks the rule."""
    found: list[str] = []
    for path in sorted((root / CRATE).rglob("*.rs")):
        name = path.relative_to(root)
        if name.is_relative_to(OS_MODULE):
            continue
        source = path.read_text(encoding="utf-8")
        for at, message in sorted(set(faults(source))):
            found.append(f"{name}:{source.count(chr(10), 0, at) + 1}: {message}")
    return found


# One of each kind that the rule names, and how else someone could write it.
CAUGHT = (
    '#[cfg(target_os = "macos")]\nfn a() {}',
    'const A: bool = cfg!(target_os = "linux");',
    '#[cfg(not(any(test, target_family = "wasm")))]\nfn a() {}',
    "#[cfg(unix)]\nfn a() {}",
    "#[cfg_attr(unix, inline)]\nfn a() {}",
    "#[cfg(windows)]\nfn a() {}",
    "#[cfg(all(\n    windows,\n    test,\n))]\nfn a() {}",
    "fn a() { let _ = unsafe { libc::getuid() }; }",
    "use rustix::fs::open;",
    "use signal_hook::flag;",
    "use std::os::unix::fs::symlink;",
    "use std::{fs, os::fd::AsFd};",
    "use std::{\n    fs,\n    os::{fd::AsFd, unix::fs::symlink},\n};",
    "fn a() { std :: os :: windows :: process; }",
    'const A: &str = "/usr/bin/true";',
    'const A: &str = "PATH=/opt/homebrew/bin";',
    'const A: &str = "{home}:/bin";',
    'const A: &str = r#"(literal "/dev/null")"#;',
    'const A: &[u8] = b"/private/tmp";',
    'const A: &str = "C:\\\\Windows\\\\System32";',
    "fn a<'a>(b: &'a str) -> char { '\"' }\nconst A: &str = \"/bin/ps\";",
    "/* a /* b */ c */ #[cfg(unix)]\nfn a() {}",
    "#[cfg(test)]\nmod tests {\n    use std::os::unix::fs::symlink;\n}",
    '#[cfg(test)]\nmod tests {\n    fn a() {}\n}\nconst A: &str = "/etc/hosts";',
)
ALLOWED = (
    "// libc, rustix, std::os::unix, cfg(unix) and /usr/bin\nfn a() {}",
    '/// Starts `sandbox-exec`.\n/* "/usr/bin" /* cfg(windows) */ */\nfn a() {}',
    "#[cfg(test)]\nfn a() {}",
    'const A: &str = "libc and cfg(unix)";',
    'const A: &str = "https://example.com/usr/bin and src/bin/main.rs";',
    'const A: &str = "/binary /home/user {root}/tmp a/dev";',
    "use crate::os::process::run;",
    "use crate::os::{fs, process::{Command, run}};",
    '#[cfg(test)]\nmod tests {\n    fn a() { let _ = ("}", \'}\', "/usr/bin"); }\n}',
)


def self_test() -> list[str]:
    """Plant each example in a crate of its own, and name those that got a wrong answer."""
    wrong: list[str] = []
    with tempfile.TemporaryDirectory(prefix="hstack-os-rule-") as scratch:
        root = Path(scratch)
        module, inside = root / CRATE / "src/a.rs", root / OS_MODULE / "a.rs"
        inside.parent.mkdir(parents=True)
        for expected, examples in ((True, CAUGHT), (False, ALLOWED)):
            for example in examples:
                module.write_text(example, encoding="utf-8")
                if bool(check(root)) is not expected:
                    wrong.append(f"{'missed' if expected else 'refused'}: {example!r}")
        module.unlink()
        inside.write_text("\n".join(CAUGHT), encoding="utf-8")
        wrong += [f"refused inside os: {line}" for line in check(root)]
    return wrong


def main() -> int:
    problems = self_test()
    if problems:
        print("the check itself is broken:", *problems, sep="\n  ", file=sys.stderr)
        return 1
    problems = check(Path(__file__).resolve().parent.parent)
    if problems:
        print(*problems, sep="\n", file=sys.stderr)
        print(f"code for one system belongs into {OS_MODULE}", file=sys.stderr)
        return 1
    print(f"os rule: OK ({len(CAUGHT)} planted faults caught, {len(ALLOWED)} fair uses allowed)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
