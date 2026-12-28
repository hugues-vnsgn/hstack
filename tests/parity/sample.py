"""Pick the generated cases that stay in Git: `cases/generated.jsonl` and its answers.

    uv run --locked --group dev python tests/parity/sample.py

`generate.py` makes 60,000 cases, which is too much for Git. This keeps the shortest ones that
together use each pattern of the hiding code, each of its groups and each part that `generate.py`
builds a text from, and then fills the files up to their limit.
"""

import json
import re
from collections.abc import Iterator
from typing import Any

import forms
import generate
import oracle

from factory import drivers, private_paths

LIMIT = 290_000
PARTS = {
    "keys": generate._KEYS,
    "assign": generate._ASSIGN,
    "flags": generate._FLAGS,
    "words": generate._WORDS,
    "token starts": generate._TOKEN_STARTS,
    "users": generate._USERS,
    "folders": generate._FOLDERS,
    "before a path": generate._BEFORE_PATH,
    "after a path": generate._AFTER_PATH,
    "tails": generate._TAILS,
    "noise": generate._NOISE,
}
HELPERS = (
    "_WRAPPED",
    "_INSIDE",
    "_NOT_BRACKET",
    "_OPENERS",
    "_CLOSERS",
    "_CLOSER_STEP",
    "_LINE",
    "_PAIRS",
)
seen: set[tuple[object, ...]] = set()


class Watched:
    """A pattern that notes which of its groups took part in a match."""

    def __init__(self, name: str, pattern: re.Pattern[str]) -> None:
        self.name, self.inner, self.groups = name, pattern, pattern.groups

    def note(self, match: re.Match[str] | None) -> re.Match[str] | None:
        if match is not None and match[0]:
            groups = tuple(at for at, group in enumerate(match.groups()) if group is not None)
            seen.add((self.name, groups))
        return match

    def finditer(self, *args: Any) -> Iterator[re.Match[str]]:
        for match in self.inner.finditer(*args):
            self.note(match)
            yield match

    def match(self, *args: Any) -> re.Match[str] | None:
        return self.note(self.inner.match(*args))

    def sub(self, replacement: Any, text: str) -> str:
        for match in self.inner.finditer(text):
            self.note(match)
        return self.inner.sub(replacement, text)


class WatchedRe:
    """Stands in for the module `re` in the code that hides paths."""

    def __getattr__(self, name: str) -> Any:
        return getattr(re, name)

    def compile(self, pattern: str) -> Watched:
        return Watched("strict path" if "P<keep>" in pattern else "loose path", re.compile(pattern))


def watch() -> set[str]:
    """Put a watched pattern in the place of each one. Give the names of all."""
    names = {"strict path", "loose path"}
    vars(private_paths)["re"] = WatchedRe()
    held = vars(drivers)
    for name in HELPERS:
        held[name] = Watched(name, held[name])
        names.add(name)
    for name in ("_SECRET_PATTERNS", "_LOOSE_PATTERNS"):
        watched = []
        for number, (pattern, replacement) in enumerate(held[name]):
            watched.append((Watched(f"{name}[{number}]", pattern), replacement))
            names.add(f"{name}[{number}]")
        held[name] = type(held[name])(watched)
    return names


def main() -> None:
    names = watch()
    found: list[tuple[int, int, set[tuple[object, ...]], tuple[str, str]]] = []
    for case in generate.cases():
        line = forms.dump(case)
        if "$wtf8" in line:
            continue
        seen.clear()
        answer = oracle.answer(case)
        text = "".join(next(iter(forms.read(case["with"]).values())))
        uses = {(case["call"], *use) for use in seen}
        if answer["ok"] != next(iter(case["with"].values())):
            uses |= {
                (case["call"], name, part)
                for name, parts in PARTS.items()
                for part in parts
                if part.strip() and part in text
            }
        lines = (line + "\n", forms.dump(answer) + "\n")
        found.append((sum(map(len, lines)), len(found), uses, lines))
    every: set[tuple[object, ...]] = set().union(*(uses for _, _, uses, _ in found))
    unused = names - {str(use[1]) for use in every}
    chosen, size, left = [], 0, set(every)
    # First what adds the most for its length, then the first ones that still fit.
    while left:
        best = max(found, key=lambda one: (len(one[2] & left) / one[0], -one[1]))
        chosen.append(best)
        size += best[0]
        left -= best[2]
    print(f"{len(chosen)} cases hold all {len(every)} uses in {size} characters")
    print(f"patterns that no generated text uses: {sorted(unused) or 'none'}")
    taken = {one[1] for one in chosen}
    for one in found:
        if one[1] not in taken and one[0] < 600 and size + one[0] <= LIMIT:
            chosen.append(one)
            size += one[0]
    chosen.sort(key=lambda one: one[1])
    for at, folder in enumerate((oracle.CASES, oracle.ANSWERS)):
        text = "".join(one[3][at] for one in chosen)
        (folder / "generated.jsonl").write_text(text, encoding="ascii")
    calls = [json.loads(one[3][0])["call"] for one in chosen]
    print({call: calls.count(call) for call in sorted(set(calls))}, size)


if __name__ == "__main__":
    main()
