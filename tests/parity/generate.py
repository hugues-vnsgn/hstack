"""Build 20,000 texts for the code that hides secrets and private paths, always the same ones.

    uv run --locked --group dev python tests/parity/generate.py [--write | --time | --out FOLDER]

Without a flag it compares the texts and the answers of the Python code with generated.json.
README.md explains the flags.
"""

import argparse
import hashlib
import json
import random
import sys
import time
from collections.abc import Iterator, Sequence
from pathlib import Path
from typing import Any

import forms
import oracle

SEED = 20261228
COUNT = 20_000
RECORD = oracle.HERE / "generated.json"
HIDING = ("redact_secrets", "redact_command", "hide_private_paths", "private_spec_text")

_ALNUM = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
_KEYS = (
    "token",
    "TOKEN",
    "secret",
    "password",
    "passwd",
    "api_key",
    "api-key",
    "apikey",
    "access_key",
    "client-secret",
    "Authorization",
    "GH_TOKEN",
    "MY_API_KEY",
    "next-auth.secret",
    "tokens",
    "mytoken",
    "secretary",
    "sicher_token",
    "_token",
    "x-password",
)
_ASSIGN = ("=", ": ", ":", " = ", "\\\": ", '": ', "': ", "  :\t", "=\n", " ")
_FLAGS = (
    "--token",
    "--with-token",
    "--api-key",
    "--password",
    "--secret=",
    "--passwd=",
    "--tokens",
)
_WORDS = ("null", "true", "false", '"', "'", '\\"', "[REDACTED]", '"[REDACTED]"')
# Split, so that no bot takes this file for a leak.
_TOKEN_STARTS = (
    "gh" + "p_",
    "gh" + "o_",
    "gh" + "x_",
    "github" + "_pat_",
    "s" + "k-",
    "AI" + "za",
    "AK" + "IA",
    "xo" + "xb-",
    "ey" + "J",
)
_USERS = ("robin", "Robin Fake", "someone", "r.fake", "-x", "\u00e9mile", "")
_FOLDERS = (
    "/Users/",
    "/home/",
    "/root",
    "/root/",
    "/tmp/",
    "/private/tmp/",
    "/var/folders/zz/",
    "/private/var/folders/zz/",
    "/var/folders/zz/robin/T/",
    "~/",
    "$HOME/",
    "${HOME}/",
    "C:\\Users\\",
    "c:/users/",
    "/usr/lib/",
    "/tmpfile",
    "/users/",
    "src/tmp/",
    "//Users//",
    "/Users",
)
_BEFORE_PATH = (
    "",
    "",
    " ",
    "file://",
    "file://localhost",
    "-I",
    "-f",
    "/System/Volumes/Data",
    "/mnt/c",
    "http://host",
    "https://example.invalid",
    "<repo>",
    "<code>",
    "<a>",
    "</b>",
    "@",
    "**",
    "*",
    ".",
    "..",
    "(",
    "[",
    "`",
    '"',
    "'",
    "=",
    ":",
    "x",
    "%",
    ")",
    "\\",
)
_AFTER_PATH = ("", " ", "/", ".", ",", ")", "`", '"', "*", "**", "*/x.ts", "\n", ":3:7", "</code>")
_TAILS = (
    "Codes/demo-repo/a.py",
    "Library/Application Support/demo/x",
    "a b/c",
    "a\\ b/c",
    ".ssh/id_fake",
    "x*.ts",
    "",
    "notes.md.",
    "\u6587\u4ef6/x",
)
_NOISE = (
    " ",
    "\n",
    "\r\n",
    "\t",
    ", ",
    ". ",
    "; ",
    "&",
    "'",
    '"',
    '\\"',
    "\\",
    "\\\\",
    "/",
    "://",
    "-",
    "--",
    "_",
    "{",
    "}",
    "[",
    "]",
    "=",
    ":",
    "@",
    "the greeting ",
    "Fix the parser ",
    "null",
    "true",
    "0.5",
    "\u00e9",
    "\u212a",
    "\u017f",
    "\U0001f389",
    "\u2028",
    "\x1b[31m",
    "\x0b",
    "\x85",
    "\u00a0",
    "[REDACTED]",
    "[path]",
)
_ODD = ("\x00", "\ufffd", "\ud83d", "\udc80")


class _Maker:
    def __init__(self, seed: int) -> None:
        # Python promises that random() gives the same row for a seed in each version.
        self._random = random.Random(seed).random

    def upto(self, limit: int) -> int:
        return int(self._random() * limit)

    def pick(self, items: Sequence[str]) -> str:
        return items[self.upto(len(items))]

    def chance(self, share: float) -> bool:
        return self._random() < share

    def word(self, shortest: int, longest: int) -> str:
        length = shortest + self.upto(longest - shortest + 1)
        return "".join(self.pick(_ALNUM) for _ in range(length))

    def token(self) -> str:
        # Eight and ten characters are the limits of the patterns.
        return self.pick(_TOKEN_STARTS) + self.word(6, 24)

    def jwt(self) -> str:
        parts = [self.word(6, 14) for _ in range(1 + self.upto(3))]
        return "ey" + "J" + ".".join(parts)

    def value(self, depth: int = 0) -> str:
        kind = self.upto(11 if depth < 4 else 7)
        plain = self.word(1, 12)
        if kind <= 2:
            return plain
        if kind == 3:
            return f'"{plain} {self.word(1, 4)}"'
        if kind == 4:
            return f"'{plain}\\'{self.word(1, 4)}'"
        if kind == 5:
            return f'\\"{plain}\\\\\\"{self.word(1, 4)}\\"'
        if kind == 6:
            return self.pick(_WORDS)
        inner = ", ".join(self.value(depth + 1) for _ in range(self.upto(3)))
        if kind == 7:
            return f"[{inner}]"
        if kind == 8:
            return f'{{"{self.pick(_KEYS)}": {self.value(depth + 1)}}}'
        if kind == 9:
            return self.pick(("[", "{", "[[", "{[", "[{")) + inner
        deep = 14 + self.upto(6) if self.chance(0.8) else 60 + self.upto(8)
        return "[" * deep + plain + "]" * (deep - self.upto(2))

    def secret(self) -> str:
        kind = self.upto(8)
        if kind <= 2:
            quote = self.pick(("", "", '"', "'", '\\"'))
            return f"{quote}{self.pick(_KEYS)}{quote}{self.pick(_ASSIGN)}{self.value()}"
        if kind == 3:
            return f"{self.pick(_FLAGS)}{self.pick(('', ' ', '=', '  '))}{self.value()}"
        if kind == 4:
            return self.token()
        if kind == 5:
            word = self.pick(("Bearer", "bearer", "BASIC", "Basic", "Bearers"))
            return f"{word}{self.pick((' ', '  ', chr(10), ''))}{self.word(6, 20)}"
        if kind == 6:
            at = self.pick(("@", "@", "/", " @"))
            return f"https://{self.word(1, 6)}:{self.word(1, 9)}{at}example.invalid/x"
        if self.chance(0.7):
            return self.jwt()
        end = self.pick(("-----" + "END PRIVATE KEY-----", "-----" + "END KEY-----", ""))
        name = self.pick(("RSA ", "", "EC ", "PUBLIC "))
        return "-----" + f"BEGIN {name}PRIVATE KEY-----\n{self.word(4, 20)}\n{end}"

    def path(self) -> str:
        parts = (_BEFORE_PATH, _FOLDERS, _USERS, ("/", "/", "//", "", "\\"), _TAILS, _AFTER_PATH)
        return "".join(self.pick(part) for part in parts)

    def noise(self) -> str:
        return self.pick(_NOISE) if self.chance(0.7) else self.word(1, 9)

    def damaged(self, text: str) -> str:
        """Cut a text, or put a character into it that stands for an unreadable one."""
        for _ in range(1 + self.upto(2)):
            at = self.upto(len(text) + 1)
            text = text[:at] if self.chance(0.3) else text[:at] + self.pick(_ODD) + text[at:]
        return text

    def text(self) -> str:
        pieces: list[str] = []
        for _ in range(1 + self.upto(6)):
            piece = (self.secret, self.secret, self.path, self.path, self.noise)[self.upto(5)]()
            if self.chance(0.02):
                piece *= 2 + self.upto(40)
            pieces += (piece, self.noise() if self.chance(0.6) else "")
        text = "".join(pieces)
        return self.damaged(text) if self.chance(0.3) else text


def cases() -> Iterator[dict[str, Any]]:
    """Give three cases for each text: secrets, paths, and the text cut into a command."""
    maker = _Maker(SEED)
    for number in range(1, COUNT + 1):
        text = maker.text()
        form = forms.write(text)
        yield {"id": f"secrets-{number}", "call": "redact_secrets", "with": {"text": form}}
        yield {"id": f"paths-{number}", "call": "hide_private_paths", "with": {"text": form}}
        command = forms.write(text.split(" "))
        yield {"id": f"command-{number}", "call": "redact_command", "with": {"command": command}}


def digests(out: Path | None) -> dict[str, object]:
    """Ask the Python code each case. Give the hash of the two files that hold it all."""
    asked, answered = hashlib.sha256(), hashlib.sha256()
    written: tuple[list[str], list[str]] = ([], [])
    for case in cases():
        pair = (forms.dump(case) + "\n", forms.dump(oracle.answer(case)) + "\n")
        for line, digest, lines in zip(pair, (asked, answered), written, strict=True):
            digest.update(line.encode("ascii"))
            if out is not None:
                lines.append(line)
    if out is not None:
        for name, lines in zip(("cases", "answers"), written, strict=True):
            (out / name).mkdir(parents=True, exist_ok=True)
            (out / name / "generated.jsonl").write_text("".join(lines), encoding="ascii")
    return {
        "seed": SEED,
        "texts": COUNT,
        "cases_sha256": asked.hexdigest(),
        "answers_sha256": answered.hexdigest(),
    }


def _seconds(case: dict[str, Any]) -> float:
    started = time.perf_counter()
    oracle.answer(case)
    return time.perf_counter() - started


def slowest() -> dict[str, object]:
    """Time each hiding case once, and take the best of five for the slowest ones."""
    committed = (
        (area, case) for area in HIDING for case in forms.lines(oracle.CASES / f"{area}.jsonl")
    )
    timed: list[tuple[float, str, dict[str, Any]]] = []
    for area, case in (*committed, *(("generated", case) for case in cases())):
        timed.append((_seconds(case), area, case))
    timed.sort(key=lambda entry: entry[0], reverse=True)
    best = [
        (min(_seconds(case) for _ in range(5)), area, case) for _, area, case in timed[:20]
    ]
    seconds, area, case = max(best, key=lambda entry: entry[0])
    return {
        "cases": len(timed),
        "area": area,
        "id": case["id"],
        "characters": len("".join(next(iter(forms.read(case["with"]).values())))),
        "seconds": round(seconds, 3),
        "python": sys.version.split()[0],
    }


def main(argv: Sequence[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--write", action="store_true", help="put the new hashes in generated.json")
    group.add_argument("--time", action="store_true", help="record the slowest case")
    group.add_argument("--out", type=Path, help="write the cases and answers to this folder")
    args = parser.parse_args(argv)
    held = json.loads(RECORD.read_text(encoding="utf-8")) if RECORD.exists() else {}
    if args.time:
        held["slowest"] = slowest()
    else:
        found = digests(args.out)
        if not args.write:
            same = found == {key: held.get(key) for key in found}
            print("generated.json agrees" if same else f"generated.json differs: {found}")
            return 0 if same else 1
        held |= found
    RECORD.write_text(json.dumps(held, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(held, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
