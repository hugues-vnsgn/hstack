import contextlib
import json
import logging
import math
import os
import pwd
import re
import shlex
import shutil
import signal
import stat
import subprocess
import tempfile
import threading
import time
from bisect import bisect_left, bisect_right
from collections.abc import Callable, Iterable, Iterator, Mapping, Sequence
from dataclasses import asdict, dataclass, replace
from itertools import accumulate, groupby
from pathlib import Path
from types import MappingProxyType
from typing import IO, Any, Literal, Protocol

from factory.sandbox import build_worker_profile, sandbox_argv
from factory.scratch import run_folder
from factory.types import (
    ACTIVITY_LIMIT,
    UNCHECKED_CONCERNS,
    VALID_EFFORTS,
    AttemptStatus,
    BuilderResult,
    DriverName,
    EffortLevel,
    UncheckedRule,
    Vendor,
    VerdictValue,
    VerifierFinding,
    VerifierResult,
    WorkerBeat,
    driver_supports_vendor,
)
from factory.types import vendor as model_vendor

WORKER_ENV_KEYS: frozenset[str] = frozenset(
    {"PATH", "HOME", "USER", "TMPDIR", "LANG", "LC_ALL", "TERM", "HINDSIGHT_DISABLE_HOOKS"}
)
DRAIN_S = 2.0
HEARTBEAT_S = 10.0
CHILD_START_SLACK_S = 2.0
QUOTA_TIMEOUT_S = 30.0
LOGIN_RENEWAL_TIMEOUT_S = 120.0
AGY_BRIEF_LIMIT = 128_000
CLAUDE_TOOLS = "Read,Edit,Write,Glob,Grep"
CLAUDE_REVIEW_TOOLS = "Read,Glob,Grep"
CLAUDE_REVIEW_MAX_TURNS = 200
EMPTY_MCP_CONFIG = '{"mcpServers":{}}'
VERDICT_SCHEMA: Mapping[str, object] = {
    "type": "object",
    "additionalProperties": False,
    "required": ["verdict", "findings", "unchecked"],
    "properties": {
        "verdict": {"type": "string", "enum": ["PASS", "FAIL"]},
        "findings": {
            "type": "array",
            "items": {
                "type": "object",
                "additionalProperties": False,
                "required": ["severity", "path", "message"],
                "properties": {
                    "severity": {"type": "string", "enum": ["blocking", "non-blocking"]},
                    "path": {"type": "string"},
                    "line": {"type": ["integer", "null"]},
                    "message": {"type": "string"},
                },
            },
        },
        "unchecked": {
            "type": "array",
            "items": {
                "type": "object",
                "additionalProperties": False,
                "required": ["rule", "reason", "concerns"],
                "properties": {
                    "rule": {"type": "string"},
                    "reason": {"type": "string"},
                    "concerns": {"type": "string", "enum": list(UNCHECKED_CONCERNS)},
                },
            },
        },
    },
}

_PS_TIMEOUT_S = 10.0
_AGY_QUOTA_GROUPS: Mapping[Vendor, str] = MappingProxyType(
    {
        "google": "Gemini Models",
        "anthropic": "Claude and GPT models",
    }
)
_AGY_BUILDER_SETTINGS_JSON = '{"permissions":{"deny":["command(*)"]}}'
_AGY_TOKEN = Path(".gemini/antigravity-cli/antigravity-oauth-token")
_TOKEN_LIMIT = 65536
_JSON_DEPTH_LIMIT = 1000
_SYSTEM_PATH = ("/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin")
_LOG = logging.getLogger(__name__)
_LOGIN_ERRORS = ("oauth_refresh_store_refused", "no_credential", "token_revoked")
_BUDGET_SUBTYPES = ("error_max_budget_usd", "error_max_turns")
_BUDGET_RE = re.compile(r"(?i)max[_ -]?budget|budget (?:limit )?(?:exceeded|reached)")
_PS_ENV = {"PATH": "/usr/bin:/bin", "LANG": "C", "LC_ALL": "C"}
_QUOTA_RE = re.compile(
    r"(?i)(?<![\w/.-])(?:rate[ _-]?limit|usage limit|too many requests|resource[_ ]exhausted"
    r"|quota (?:exceeded|exhausted|reached)"
    r"|(?:out of|insufficient|exceeded your(?: current)?) quota)(?![\w-]*\.\w)"
)
_SEVERITIES = ("blocking", "non-blocking")
_FINDING_KEYS = frozenset({"severity", "path", "line", "message"})
_UNCHECKED_KEYS = frozenset({"rule", "reason", "concerns"})
_PLAN_COMMAND = {"name": "plan", "type": "system"}
_TOOL_NAME = re.compile(r"[A-Za-z0-9_-]{1,64}")
_PATH_KEYS = ("file_path", "path", "Path")
_ODD = re.compile(r"[\x00\ud800-\udfff]")
# The same characters as JSON escapes. Group 1 is what stays: an escaped backslash or a whole emoji.
_ODD_ESCAPE = re.compile(
    r"(\\\\|\\u[dD][89abAB][0-9a-fA-F]{2}\\u[dD][c-fC-F][0-9a-fA-F]{2})"
    r"|\\u(?:0000|[dD][89a-fA-F][0-9a-fA-F]{2})"
)
_FLAT = str.maketrans("\r\n", "  ")
# `hide_private_paths` reads a path after a tag or a star in another way when nothing closes it.
_WRAPPED = re.compile(r"<([\w.-]+)>[^<]*</\1>|\*(?=[^\s*])[^*]*\*")
_MASK = "[REDACTED]"
_QUOTES = ('\\"', '"', "'")
_UNMASKED = r"""(?!(?:\\"|["'])?(?:\[REDACTED\]|\x00|(?:bearer|basic)\s))"""
_ESCAPED_STRING = r'\\"(?:\\\\(?:\\.|[^"\\\r\n])|\\[^"\\\r\n]|[^"\\\r\n])*+\\"'
_NESTED_ATOM = (
    r"""[^{}\[\]"'\\]++"""
    r'|"(?:[^"\\]|\\[\s\S])*+"'
    r"|'(?:[^'\\]|\\[\s\S])*+'"
    rf"|{_ESCAPED_STRING}"
    r"|\\[\s\S]"
)
_NESTED_DEPTH = 16


def _nested(depth: int) -> str:
    inner = _NESTED_ATOM if depth == 1 else f"{_NESTED_ATOM}|{_nested(depth - 1)}"
    return rf"[{{\[](?:{inner})*+[}}\]]"


_SECRET_VALUE = (
    rf"{_nested(_NESTED_DEPTH)}"
    r"|[{\[]"
    r'|"(?:\\.|[^"\\\r\n])*"'
    r"|'(?:\\.|[^'\\\r\n])*'"
    rf"|{_ESCAPED_STRING}"
    r"""|(?!(?:null|true|false)\b)(?:[^\s"'&,;\\]|\\[^"'\s])"""
)
_MAX_DEPTH = 64
_INSIDE = re.compile(rf"(?:{_NESTED_ATOM}|{_nested(_NESTED_DEPTH)})*+")
_NOT_BRACKET = re.compile(rf"(?:{_NESTED_ATOM})++")
_OPENERS = re.compile(rf"[{{\[](?:(?:{_NESTED_ATOM})*+[{{\[]){{0,{_MAX_DEPTH}}}+")
_CLOSERS = re.compile(rf"[}}\]](?:(?:{_NESTED_ATOM})*+[}}\]]){{0,{_MAX_DEPTH}}}+")
_CLOSER_STEP = re.compile(rf"(?:{_NESTED_ATOM})*+[}}\]]")
_LINE = re.compile(r"[^\r\n]*+")
_TO_CLOSER = str.maketrans("{[", "}]")


def _pairs(depth: int) -> str:
    inner = "" if depth == 1 else f"(?:{_pairs(depth - 1)})*+"
    return rf"\{{{inner}\}}|\[{inner}\]"


_PAIRS = re.compile(_pairs(6))


def _paired(chunk: str) -> bool:
    if not ("{" in chunk or "}" in chunk) or not ("[" in chunk or "]" in chunk):
        return True
    brackets = _NOT_BRACKET.sub("", chunk)
    if not brackets.strip("{}") or not brackets.strip("[]"):
        return True
    while (shorter := _PAIRS.sub("", brackets)) != brackets:
        brackets = shorter
    return not brackets


def _end(pattern: re.Pattern[str], text: str, pos: int) -> int:
    match = pattern.match(text, pos)
    return pos if match is None else match.end()


class _Values:
    def __init__(self, text: str) -> None:
        self.text = text
        self.broken_until = 0

    def end(self, start: int) -> int:
        if start >= self.broken_until:
            closed = self._scan(start)
            if closed is not None:
                return closed
        return _end(_LINE, self.text, start)

    def _scan(self, start: int) -> int | None:
        text, stack, pos = self.text, "", start
        while (char := text[pos : pos + 1]) and char in "{[}]":
            if char in "{[":
                end = _end(_OPENERS, text, pos)
                stack += _NOT_BRACKET.sub("", text[pos:end])
                if len(stack) > _MAX_DEPTH:
                    return len(text)
            else:
                end = _end(_CLOSERS, text, pos)
                closers = _NOT_BRACKET.sub("", text[pos:end])
                expected = stack[::-1].translate(_TO_CLOSER)
                if len(closers) >= len(stack):
                    if not closers.startswith(expected):
                        break
                    if len(closers) == len(stack):
                        return end
                    for _ in stack:
                        pos = _end(_CLOSER_STEP, text, pos)
                    return pos
                if not expected.startswith(closers):
                    break
                stack = stack[: -len(closers)]
            pos = _end(_INSIDE, text, end)
            if pos == len(text) or not _paired(text[end:pos]):
                break
        self.broken_until = pos
        return None


def _masked(prefix: str, value: str) -> str:
    if value[0] in "{[":
        key = prefix.rstrip().rstrip(":=").rstrip()
        quote = next((q for q in _QUOTES if key.endswith(q)), "")
    else:
        quote = next((q for q in _QUOTES if value.startswith(q)), "")
    return f"{prefix}{quote}{_MASK}{quote}"


def _value_hits(pattern: re.Pattern[str], text: str) -> Iterator[tuple[re.Match[str], int]]:
    values = _Values(text)
    matches = pattern.finditer(text)
    while (match := next(matches, None)) is not None:
        value, end = match[2], match.end()
        if value in ("{", "[") or (value[0] in "{[" and not _paired(value)):
            end = values.end(match.start(2))
            matches = pattern.finditer(text, end)
        yield match, end


def _mask_values(pattern: re.Pattern[str], text: str) -> str:
    parts: list[str] = []
    pos = 0
    for match, end in _value_hits(pattern, text):
        parts += (text[pos : match.start()], _masked(match[1], match[2]))
        pos = end
    return "".join(parts) + text[pos:]


_Replacement = str | Callable[[re.Pattern[str], str], str]
_Patterns = tuple[tuple[re.Pattern[str], _Replacement], ...]


def _secret_patterns(word: str, before_name: str, more: str, jwt: str) -> _Patterns:
    """Build the patterns. The last group, or the whole match without one, holds the secret."""
    return (
        (
            re.compile(
                r"-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|\Z)",
                re.DOTALL,
            ),
            _MASK,
        ),
        (re.compile(r"(://)([^/\s:@]+:[^/\s@]+)@"), rf"\1{_MASK}@"),
        (re.compile(rf"(?i){word}(bearer|basic)\s+([A-Za-z0-9._~+/=-]{{8,}})"), rf"\1 {_MASK}"),
        (
            re.compile(
                rf"(?i)({before_name}(?:token|secret|password|passwd|api[_-]?key"
                r"|access[_-]?key|client[_-]?secret|authorization)\b(?:\\\"|[\"'])?\s*[:=]\s*)"
                rf"{_UNMASKED}({_SECRET_VALUE}{more})"
            ),
            _mask_values,
        ),
        (
            re.compile(
                r"(?i)(--(?:[a-z0-9]+-)*(?:token|secret|password|passwd|api-key)\b(?:=|\s+))"
                rf"{_UNMASKED}({_SECRET_VALUE}{more})"
            ),
            _mask_values,
        ),
        (
            re.compile(
                rf"{word}(?:gh[pousr]_[A-Za-z0-9]{{8,}}|github_pat_[A-Za-z0-9_]{{8,}}"
                r"|sk-[A-Za-z0-9_-]{8,}|AIza[0-9A-Za-z_-]{10,}|AKIA[0-9A-Z]{8,}"
                rf"|xox[baprs]-[A-Za-z0-9-]{{8,}}|eyJ[A-Za-z0-9_-]{{8,}}{jwt})"
            ),
            _MASK,
        ),
    )


_SECRET_PATTERNS = _secret_patterns(
    r"\b", r"\b(?:[a-z0-9_]*[_-])?", "+", r"\.[A-Za-z0-9_-]{8,}(?:\.[A-Za-z0-9_-]+)?"
)
# The same secrets in the middle of a word too. An unquoted value is one character here, so that it
# does not take the next name with it. A JWT needs no dot, because the search for one at each `eyJ`
# of a long word takes too long.
_LOOSE_PATTERNS = _secret_patterns("", "", "", r"(?:\.[A-Za-z0-9_-]+)*")


class DriverError(RuntimeError):
    pass


OnBeat = Callable[[WorkerBeat], None]


@dataclass(frozen=True, slots=True)
class BuilderRequest:
    brief: str
    cwd: Path
    model: str
    effort: EffortLevel
    max_turns: int
    max_budget_usd: float
    timeout_s: int
    artifact_dir: Path
    on_beat: OnBeat | None = None
    read_only_dirs: tuple[Path, ...] = ()

    def __post_init__(self) -> None:
        _check_common(self.brief, self.effort, self.timeout_s)
        if isinstance(self.max_turns, bool) or self.max_turns <= 0:
            raise DriverError("max_turns must be an integer > 0")
        if isinstance(self.max_budget_usd, bool) or not (
            math.isfinite(self.max_budget_usd) and round(self.max_budget_usd, 2) > 0
        ):
            raise DriverError("max_budget_usd must be a finite number >= 0.01")


@dataclass(frozen=True, slots=True)
class VerifierRequest:
    brief: str
    cwd: Path
    model: str
    effort: EffortLevel
    timeout_s: int
    artifact_dir: Path
    skip_quota_check: bool = False
    on_beat: OnBeat | None = None
    read_only_dirs: tuple[Path, ...] = ()

    def __post_init__(self) -> None:
        _check_common(self.brief, self.effort, self.timeout_s)


def _check_common(brief: str, effort: str, timeout_s: int) -> None:
    if not brief.strip():
        raise DriverError("brief must not be empty")
    if effort not in VALID_EFFORTS:
        raise DriverError(f"unknown effort {effort!r}")
    if isinstance(timeout_s, bool) or timeout_s <= 0:
        raise DriverError("timeout_s must be an integer > 0")


class WorkerDriver(Protocol):
    @property
    def driver_name(self) -> DriverName: ...

    @property
    def vendor(self) -> Vendor: ...


class BuilderDriver(WorkerDriver, Protocol):
    def run_builder(self, request: BuilderRequest) -> BuilderResult: ...


class VerifierDriver(WorkerDriver, Protocol):
    def run_verifier(self, request: VerifierRequest) -> VerifierResult: ...


def build_worker_env(
    tmp_dir: Path,
    *,
    binary_dirs: Sequence[Path] = (),
    toolchain_path: Path | None = None,
    home_dir: Path | None = None,
) -> dict[str, str]:
    home = (home_dir or Path.home()).resolve()
    added = [*binary_dirs, *(() if toolchain_path is None else (toolchain_path,))]
    added.append(home / ".local/bin")
    for entry in added:
        if ":" in str(entry):
            raise DriverError(f"PATH entry {str(entry)!r} must not contain ':'")
        if not entry.is_absolute():
            raise DriverError(f"PATH entry {str(entry)!r} must be absolute")
    return {
        "PATH": ":".join(dict.fromkeys([*map(str, added), *_SYSTEM_PATH])),
        "HOME": str(home),
        "USER": os.environ.get("USER") or pwd.getpwuid(os.getuid()).pw_name,
        "TMPDIR": str(tmp_dir.resolve()),
        "LANG": "en_US.UTF-8",
        "LC_ALL": "en_US.UTF-8",
        "TERM": "dumb",
        "HINDSIGHT_DISABLE_HOOKS": "1",
    }


def replace_odd(text: str) -> str:
    """Put U+FFFD for each NUL byte and each half of an emoji, which cannot be stored or sent."""
    return _ODD.sub("\ufffd", text)


def _mask(text: str) -> str:
    for pattern, replacement in _SECRET_PATTERNS:
        if isinstance(replacement, str):
            text = pattern.sub(replacement, text)
        else:
            text = replacement(pattern, text)
    return text


# Where a hit starts, where its hidden part starts, and where it ends.
Span = tuple[int, int, int]


def _spans(patterns: _Patterns, text: str) -> Iterator[Span]:
    """Find what the patterns hide, one after the other, as `_mask` does."""
    for pattern, replacement in patterns:
        hits = (
            ((match, match.end()) for match in pattern.finditer(text))
            if isinstance(replacement, str)
            else _value_hits(pattern, text)
        )
        parts: list[str] = []
        pos = 0
        for match, end in hits:
            start = match.start(pattern.groups)
            quote = next((q for q in _QUOTES if text.startswith(q, start)), "")
            inside, after = start + len(quote), end - len(quote)
            # A NUL byte stands for a hidden character, so each place in the text stays the same.
            parts += (text[pos:inside], "\0" * (after - inside), text[after:end])
            pos = end
            yield match.start(), inside, after
        text = "".join(parts) + text[pos:]


def _strict_spans(text: str) -> Iterator[Span]:
    return _spans(_SECRET_PATTERNS, text)


def _loose_spans(text: str) -> Iterator[Span]:
    return (span for each in _LOOSE_PATTERNS for span in _spans((each,), text))


def _merged(ranges: Iterable[tuple[int, int]]) -> list[tuple[int, int]]:
    merged: list[tuple[int, int]] = []
    for start, end in sorted(ranges):
        if merged and start <= merged[-1][1]:
            merged[-1] = merged[-1][0], max(merged[-1][1], end)
        else:
            merged.append((start, end))
    return merged


def _touched(lines: Sequence[str], line_end: str, spans: Iterable[Span]) -> Iterator[range]:
    """Number the lines that each span touches."""
    starts = [0, *accumulate(len(line) + len(line_end) for line in lines)]
    for start, _, end in spans:
        yield range(bisect_right(starts, start) - 1, bisect_right(starts, end - 1))


def lines_that_show(
    lines: Sequence[str],
    line_end: str,
    strict: Callable[[str], Iterable[Span]],
    loose: Callable[[str], Iterable[Span]],
) -> set[int]:
    """Number the lines that show a secret or a path only to a reader of their U+FFFD characters.

    One may split a word, so read the text without them. One may stand between two words, so read
    each as a space too. `strict` finds what the mask hides. `loose` finds it in the middle of a
    word too, which counts only where a U+FFFD stood in it, because the word may have started there.
    """
    text = line_end.join(lines)
    odd = [match.start() for match in re.finditer("\ufffd", text)]
    places = [at - count for count, at in enumerate(odd)]
    joined = text.replace("\ufffd", "")

    def without_odd(spans: Iterable[Span]) -> Iterator[Span]:
        for start, secret, end in spans:
            yield (
                start - bisect_left(odd, start),
                secret - bisect_left(odd, secret),
                end - bisect_left(odd, end),
            )

    hidden = _merged((secret, end) for _, secret, end in without_odd(strict(text)))

    def is_shown(span: Span) -> bool:
        at = bisect_right(hidden, (span[1], len(joined))) - 1
        return at < 0 or hidden[at][1] < span[2]

    def is_odd(span: Span) -> bool:
        return bisect_left(places, span[0]) < bisect_left(places, span[2])

    found = (
        *strict(joined),
        *without_odd(strict(text.replace("\ufffd", " "))),
        *filter(is_odd, loose(joined)),
    )
    plain = [line.replace("\ufffd", "") for line in lines]
    return {
        number
        for touched in _touched(plain, line_end, filter(is_shown, found))
        for number in touched
    }


def _redact(lines: Sequence[str], line_end: str) -> str:
    text = line_end.join(lines)
    if "\ufffd" not in text:
        return _mask(text)
    shown = lines_that_show(lines, line_end, _strict_spans, _loose_spans)
    # An unquoted value goes on to the next space, so it takes with it the start of what stands
    # behind a U+FFFD. The rest of that, such as `Support/x`, then stays readable.
    cut = (
        (start, secret, end)
        for start, secret, end in _strict_spans(text)
        if "\ufffd" in text[secret:end]
        and text[secret - 1] not in "\"'"
        and text[secret] not in "{["
        and text[end : end + 1] not in ("", "\n")
    )
    shown.update(number for touched in _touched(lines, line_end, cut) for number in touched)
    if not shown:
        return _mask(text)
    # A line that goes away can hold what a later mask needs to hide something in the next line,
    # such as the name of a secret. Then both go. A later mask may read all lines as one.
    touched: list[tuple[int, int]] = []
    for odd in ("\ufffd", "", " "):
        each = [line.replace("\ufffd", odd) for line in lines]
        joined = line_end.join(each)
        for reading in {joined, joined.translate(_FLAT)}:
            wrapped = ((at.start(), at.start(), at.end()) for at in _WRAPPED.finditer(reading))
            spans = (*_strict_spans(reading), *_loose_spans(reading), *wrapped)
            touched += ((at.start, at.stop - 1) for at in _touched(each, line_end, spans))
    for first, last in _merged(touched):
        if not shown.isdisjoint(range(first, last + 1)):
            shown.update(range(first, last + 1))
    runs = groupby(range(len(lines)), shown.__contains__)
    return line_end.join(
        _MASK if is_shown else _mask(line_end.join(lines[number] for number in run))
        for is_shown, run in runs
    )


def redact_secrets(text: str) -> str:
    """Hide the secrets in a text. A line whose U+FFFD characters split one goes away as a whole."""
    return _redact(replace_odd(text).split("\n"), "\n")


def _hidden(text: str) -> set[int]:
    return {at for _, secret, end in _strict_spans(text) for at in range(secret, end)}


def redact_command(command: Sequence[str]) -> str:
    """Give a command as shell text without its secrets.

    Quoting can part a secret from the quotes around it, and a secret can stand in the word after
    its name. So look at each word alone, at the plain text and at the quoted text. If a text hides
    more of a word than the word alone does, hide the whole word.
    """
    words = [replace_odd(word) for word in command]
    alone = [_hidden(word) for word in words]
    whole: set[int] = set()
    for parts in (words, [shlex.quote(word) for word in words]):
        text = " ".join(parts)
        if "\ufffd" in text and redact_secrets(text) != text:
            return _MASK
        hidden, start = _hidden(text), 0
        for number, (word, part) in enumerate(zip(words, parts, strict=True)):
            is_quoted = part != word
            at = start + is_quoted
            for place, char in enumerate(word):
                if char == "'":
                    # In quoted text this is `'"'"'`, and no part of a secret.
                    at += 5 if is_quoted else 1
                    continue
                if at in hidden and place not in alone[number]:
                    whole.add(number)
                at += 1
            start += len(part) + 1
    shown = (_MASK if at in whole else redact_secrets(word) for at, word in enumerate(words))
    return " ".join(word if word == _MASK else shlex.quote(word) for word in shown)


def _write_atomic(path: Path, data: str | bytes) -> None:
    fd, temporary = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}.", suffix=".tmp")
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(data.encode("utf-8") if isinstance(data, str) else data)
        os.replace(temporary, path)
    except BaseException:
        with contextlib.suppress(OSError):
            os.unlink(temporary)
        raise


@dataclass(frozen=True, slots=True)
class _Exit:
    code: int | None
    stdout: str
    stderr: str
    duration_s: float


def kill_group(group: int, leader: subprocess.Popen[bytes] | None = None) -> None:
    """Kill a process group, and raise as `os.killpg` does if nothing of it runs.

    macOS can miss a process that the group starts at that moment, so send it until none is left.
    On Linux, a dead `leader` counts as running until its parent collects it.
    """
    os.killpg(group, signal.SIGKILL)
    deadline = time.monotonic() + DRAIN_S
    with contextlib.suppress(ProcessLookupError, PermissionError):
        while time.monotonic() < deadline:
            time.sleep(0.005)
            if leader is not None:
                leader.poll()
            os.killpg(group, signal.SIGKILL)


def _kill_group(proc: subprocess.Popen[bytes]) -> None:
    try:
        kill_group(proc.pid, proc)
    except (ProcessLookupError, PermissionError):
        with contextlib.suppress(ProcessLookupError):
            proc.kill()


def _pump(stream: IO[bytes], chunks: list[bytes]) -> threading.Thread:
    def read() -> None:
        with contextlib.suppress(OSError, ValueError), stream:
            while chunk := stream.read(65536):
                chunks.append(chunk)

    thread = threading.Thread(target=read, daemon=True)
    thread.start()
    return thread


def _feed(stream: IO[bytes], data: bytes) -> None:
    def write() -> None:
        with contextlib.suppress(OSError, ValueError), stream:
            view = memoryview(data)
            while view:
                count = stream.write(view)
                if not count:
                    break
                view = view[count:]

    threading.Thread(target=write, daemon=True).start()


# Python 3.14 and later parse JSON too deep for str() or json.dumps() to print.
def _refuse_deep(value: object) -> None:
    level = [value]
    for _ in range(_JSON_DEPTH_LIMIT):
        level = [
            child
            for item in level
            if isinstance(item, dict | list)
            for child in (item.values() if isinstance(item, dict) else item)
        ]
        if not level:
            return
    raise ValueError("JSON is nested too deeply")


def parse_json(
    text: str | bytes, object_pairs_hook: Callable[[list[tuple[str, Any]]], Any] | None = None
) -> Any:
    try:
        value = json.loads(text, object_pairs_hook=object_pairs_hook)
    except RecursionError:
        raise ValueError("JSON is nested too deeply") from None
    _refuse_deep(value)
    return value


def _json_object(line: str | bytes) -> dict[str, object] | None:
    try:
        value = parse_json(line)
    except ValueError:
        return None
    return value if isinstance(value, dict) else None


def _tool_calls(event: Mapping[str, object]) -> list[tuple[object, object]]:
    step = event.get("step_update")
    if isinstance(step, dict):
        info = step.get("tool_info")
        return [(step.get("tool_name"), info.get("parameters") if isinstance(info, dict) else None)]
    message = event.get("message")
    content = message.get("content") if isinstance(message, dict) else None
    return [
        (block.get("name"), block.get("input"))
        for block in (content if isinstance(content, list) else ())
        if isinstance(block, dict) and block.get("type") == "tool_use"
    ]


def _activity(line: bytes) -> str | None:
    for name, tool_input in reversed(_tool_calls(_json_object(line) or {})):
        if isinstance(name, str) and _TOOL_NAME.fullmatch(name):
            given = tool_input if isinstance(tool_input, dict) else {}
            path = next((p for key in _PATH_KEYS if isinstance(p := given.get(key), str)), "")
            text = "".join(ch if ch.isprintable() else "\ufffd" for ch in f"{name} {path}")
            return redact_secrets(text).strip()[:ACTIVITY_LIMIT]
    return None


class _ActivityFeed:
    def __init__(self, chunks: list[bytes]) -> None:
        self._chunks = chunks
        self._read = 0
        self._partial: list[bytes] = []
        self._latest: str | None = None

    def latest(self) -> str | None:
        new = self._chunks[self._read :]
        self._read += len(new)
        complete, newline, rest = b"".join(new).rpartition(b"\n")
        if newline:
            lines = b"".join([*self._partial, complete]).split(b"\n")
            self._partial.clear()
            found = (activity for line in reversed(lines) if (activity := _activity(line)))
            self._latest = next(found, self._latest)
        self._partial.append(rest)
        return self._latest


def _run_process(
    argv: Sequence[str],
    *,
    cwd: Path,
    env: Mapping[str, str],
    timeout_s: float,
    stdin_data: bytes | None = None,
    record: tuple[Path, str] | None = None,
    on_beat: OnBeat | None = None,
) -> _Exit:
    started = time.monotonic()
    proc = subprocess.Popen(
        list(argv),
        cwd=cwd,
        env=dict(env),
        stdin=subprocess.DEVNULL if stdin_data is None else subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        bufsize=0,
        start_new_session=True,
    )
    assert proc.stdout is not None and proc.stderr is not None
    out: list[bytes] = []
    err: list[bytes] = []
    pumps: list[threading.Thread] = []
    code: int | None = None
    try:
        pumps += [_pump(proc.stdout, out), _pump(proc.stderr, err)]
        if stdin_data is not None:
            assert proc.stdin is not None
            _feed(proc.stdin, stdin_data)
        if record is not None:
            child = {"pid": proc.pid, "cli": record[1], "started": time.time()}
            _write_atomic(record[0], json.dumps(child) + "\n")
        deadline = time.monotonic() + timeout_s
        feed = _ActivityFeed(out)
        while code is None and (remaining := deadline - time.monotonic()) > 0:
            if record is not None:
                with contextlib.suppress(OSError):
                    os.utime(record[0])
            if on_beat is not None:
                on_beat(WorkerBeat(proc.pid, feed.latest()))
                remaining = min(HEARTBEAT_S, deadline - time.monotonic())
            with contextlib.suppress(subprocess.TimeoutExpired):
                code = proc.wait(timeout=remaining)
    finally:
        _kill_group(proc)
        with contextlib.suppress(subprocess.TimeoutExpired):
            proc.wait(timeout=DRAIN_S)
        if record is not None:
            record[0].unlink(missing_ok=True)
    drain_deadline = time.monotonic() + DRAIN_S
    for pump in pumps:
        pump.join(timeout=max(0.0, drain_deadline - time.monotonic()))
    return _Exit(
        code=code,
        stdout=_ODD_ESCAPE.sub(
            lambda match: match[1] or "\ufffd",
            replace_odd(b"".join(out).decode("utf-8", errors="replace")),
        ),
        stderr=replace_odd(b"".join(err).decode("utf-8", errors="replace")),
        duration_s=time.monotonic() - started,
    )


def _elapsed_s(etime: str) -> int:
    days, _, clock = etime.rpartition("-")
    seconds = 0
    for part in clock.split(":"):
        seconds = seconds * 60 + int(part)
    return seconds + int(days or 0) * 86400


def _runs_group(group: int, cli: str | None, started: float, last_seen: float) -> bool:
    """Tell whether the recorded child, or what is left of its process group, still runs.

    A pid is free again only when hStack has stopped waiting for the child and its whole group has
    ended. So a group without its first process is still the recorded one if a member started
    while hStack was alive. `last_seen` proves that up to one heartbeat. If every member started
    later, nothing tells the recorded group from a new one with the same number.
    """
    try:
        done = subprocess.run(
            ["ps", "-A", "-o", "pgid=,pid=,etime=,comm="],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            encoding="utf-8",
            errors="replace",
            timeout=_PS_TIMEOUT_S,
            env=_PS_ENV,
        )
        now = time.time()
        rows = [line.split(None, 3) for line in done.stdout.splitlines()]
        members = {
            int(row[1]): (now - _elapsed_s(row[2]), Path(row[3]).name)
            for row in rows
            if len(row) == 4 and row[0] == str(group)
        }
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return False
    if group in members:
        start, name = members[group]
        return cli in (None, name) and abs(start - started) <= CHILD_START_SLACK_S
    latest = last_seen + HEARTBEAT_S + CHILD_START_SLACK_S
    starts = [start for start, _ in members.values()]
    if any(started - CHILD_START_SLACK_S <= start <= latest for start in starts):
        return True
    if any(start > latest for start in starts):
        _LOG.warning(
            "process group %d still runs. It is either left over from the killed run or another "
            "program's. See it with `pgrep -lfg %d`, and stop it with `kill -- -%d` if it is yours",
            group,
            group,
            group,
        )
    return False


def reap_orphan_child(record: Path, *, any_name: bool = False) -> str:
    """Stop the recorded child and its process group if they still run.

    With `any_name`, its pid and start time decide alone, because a command that starts another
    program in its place changes its name.
    """
    try:
        child = json.loads(record.read_text(encoding="utf-8"))
        last_seen = record.stat().st_mtime
    except (OSError, ValueError):
        return ""
    if not isinstance(child, dict):
        return ""
    pid, cli, started = child.get("pid"), child.get("cli"), _float(child.get("started"))
    if type(pid) is not int or pid <= 0 or not isinstance(cli, str) or not cli or started is None:
        return ""
    record.unlink(missing_ok=True)
    if not _runs_group(pid, None if any_name else cli, started, last_seen):
        return f"its {cli} (pid {pid}) no longer runs"
    try:
        kill_group(pid)
    except OSError as exc:
        return f"could not stop its leftover {cli} (pid {pid}): {exc.strerror}"
    return f"stopped its leftover {cli} (pid {pid}) and its process group"


def _json_objects(text: str) -> list[dict[str, object]]:
    decoder = json.JSONDecoder()
    found: list[dict[str, object]] = []
    index = 0
    while index < len(text):
        if text[index].isspace():
            index += 1
            continue
        try:
            value, index = decoder.raw_decode(text, index)
            _refuse_deep(value)
        except (ValueError, RecursionError):
            newline = text.find("\n", index)
            index = len(text) if newline < 0 else newline + 1
            continue
        if isinstance(value, dict):
            found.append(value)
    return found


def _int(value: object) -> int | None:
    return value if isinstance(value, int) and not isinstance(value, bool) else None


def _float(value: object) -> float | None:
    if isinstance(value, bool) or not isinstance(value, int | float):
        return None
    try:
        number = float(value)
    except OverflowError:
        return None
    return number if math.isfinite(number) else None


def _str(value: object) -> str | None:
    return value if isinstance(value, str) else None


def _denial(item: object, keys: Sequence[str]) -> str:
    if not isinstance(item, dict):
        return redact_secrets(str(item))
    name = next((item[key] for key in keys if isinstance(item.get(key), str)), None)
    if name is None:
        return redact_secrets(json.dumps(item, sort_keys=True, ensure_ascii=False))
    tool_input = item.get("tool_input")
    target = tool_input.get("file_path") if isinstance(tool_input, dict) else None
    return redact_secrets(f"{name} {target}" if isinstance(target, str) else name)


def _denials(items: object, keys: Sequence[str]) -> tuple[str, ...] | None:
    if items is None:
        return ()
    if not isinstance(items, list):
        return None
    return tuple(_denial(item, keys) for item in items)


def _require_vendor(model: str, expected: Vendor, driver: DriverName) -> None:
    try:
        actual = model_vendor(model)
    except ValueError as exc:
        raise DriverError(str(exc)) from exc
    if actual != expected:
        raise DriverError(f"{driver} driver runs only {expected} models, got {model!r}")


def _tail(text: str, limit: int = 300) -> str:
    # The masks read one line here, but a U+FFFD that splits a secret takes only its own line away.
    lines = (" ".join(line.split()) for line in replace_odd(text).splitlines())
    return _redact([line for line in lines if line], " ")[-limit:]


def _save(artifact_dir: Path, result: BuilderResult | VerifierResult) -> None:
    def masked(fields: list[tuple[str, Any]]) -> dict[str, Any]:
        return {k: redact_secrets(v) if isinstance(v, str) else v for k, v in fields}

    _write_atomic(
        artifact_dir / "result.json",
        json.dumps(asdict(result, dict_factory=masked), indent=2, default=str) + "\n",
    )


@dataclass(frozen=True, slots=True)
class _Attempt:
    cli: DriverName
    artifact_dir: Path
    env: dict[str, str]

    @property
    def profile(self) -> Path:
        return self.artifact_dir / "worker.sb"


def _refreshed_token(home: Path) -> bytes | None:
    flags = os.O_RDONLY | os.O_NOFOLLOW
    fds: list[int] = []
    try:
        fds.append(os.open(home, flags | os.O_DIRECTORY))
        for part in _AGY_TOKEN.parent.parts:
            fds.append(os.open(part, flags | os.O_DIRECTORY, dir_fd=fds[-1]))
        fds.append(os.open(_AGY_TOKEN.name, flags | os.O_NONBLOCK, dir_fd=fds[-1]))
        info = os.fstat(fds[-1])
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            return None
        data = os.read(fds[-1], _TOKEN_LIMIT + 1)
        return data if 0 < len(data) <= _TOKEN_LIMIT else None
    except OSError:
        return None
    finally:
        for fd in fds:
            os.close(fd)


def _is_json_object(data: bytes) -> bool:
    try:
        return isinstance(parse_json(data.decode("utf-8")), dict)
    except (UnicodeDecodeError, ValueError):
        return False


def _write_back(owner: Path, home: Path, seeded: bytes) -> None:
    refreshed = _refreshed_token(home)
    if refreshed is None or refreshed == seeded or not _is_json_object(refreshed):
        return
    try:
        current = owner.read_bytes()
    except OSError:
        return
    if current == seeded:
        with contextlib.suppress(OSError):
            _write_atomic(owner, refreshed)


@contextlib.contextmanager
def _agy_home(attempt: _Attempt) -> Iterator[_Attempt]:
    owner = Path(attempt.env["HOME"]) / _AGY_TOKEN
    try:
        seeded = owner.read_bytes()
    except OSError as exc:
        raise DriverError(f"agy login token unreadable ({exc.strerror}) at {owner}") from exc
    if not seeded:
        raise DriverError(f"agy login token is empty at {owner}")
    home = attempt.artifact_dir.resolve() / "home"
    shutil.rmtree(home, ignore_errors=True)
    for depth in range(len(_AGY_TOKEN.parts)):
        home.joinpath(*_AGY_TOKEN.parts[:depth]).mkdir(mode=0o700)
    _write_atomic(home / _AGY_TOKEN, seeded)
    try:
        yield replace(
            attempt,
            env=attempt.env | {"HOME": str(home), "AGY_CLI_DISABLE_AUTO_UPDATE": "true"},
        )
    finally:
        _write_back(owner, home, seeded)
        shutil.rmtree(home, ignore_errors=True)


def _open_attempt(
    cli: DriverName,
    artifact_dir: Path,
    brief: str,
    *,
    binary_dirs: Sequence[Path],
    toolchain_path: Path | None,
    home_dir: Path | None,
) -> _Attempt:
    tmp_dir = artifact_dir / "tmp"
    tmp_dir.mkdir(parents=True, exist_ok=True)
    _write_atomic(artifact_dir / "brief.md", redact_secrets(brief))
    env = build_worker_env(
        tmp_dir, binary_dirs=binary_dirs, toolchain_path=toolchain_path, home_dir=home_dir
    )
    if cli == "claude":
        env["CLAUDE_CODE_TMPDIR"] = env["TMPDIR"]
    return _Attempt(cli, artifact_dir, env)


def _resolve(binary: str, env: Mapping[str, str]) -> str:
    found = shutil.which(binary, path=env["PATH"])
    if found is None:
        raise FileNotFoundError(f"{binary} not found on PATH {env['PATH']}")
    return found


def _confine(
    attempt: _Attempt,
    binary: str,
    cwd: Path,
    read_files: Sequence[Path] = (),
    *,
    read_dirs: Sequence[Path] = (),
    read_only_workspace: bool = False,
) -> str:
    resolved = _resolve(binary, attempt.env)
    profile = build_worker_profile(
        attempt.cli,
        workspace_dir=cwd,
        tmp_dir=Path(attempt.env["TMPDIR"]),
        home_dir=Path(attempt.env["HOME"]),
        binaries=(Path(resolved),),
        read_files=read_files,
        read_dirs=read_dirs,
        read_only_workspace=read_only_workspace,
    )
    _write_atomic(attempt.profile, profile)
    return resolved


def _execute(
    attempt: _Attempt,
    argv: Sequence[str],
    *,
    cwd: Path,
    timeout_s: float,
    stdin_data: bytes | None = None,
    on_beat: OnBeat | None,
) -> _Exit:
    run = _run_process(
        sandbox_argv(attempt.profile, argv),
        cwd=cwd,
        env=attempt.env,
        timeout_s=timeout_s,
        stdin_data=stdin_data,
        record=(attempt.artifact_dir / f"{attempt.cli}.child", Path(argv[0]).name),
        on_beat=on_beat,
    )
    _write_atomic(attempt.artifact_dir / "raw.json", redact_secrets(run.stdout))
    _write_atomic(attempt.artifact_dir / "stderr.txt", redact_secrets(run.stderr))
    return run


def _claude_folders(read_only_dirs: Sequence[Path]) -> list[str]:
    # `--add-dir` also loads the skills, subagents and commands of a folder. This setting does not.
    if not read_only_dirs:
        return []
    folders = {"additionalDirectories": [str(path) for path in read_only_dirs]}
    return ["--settings", json.dumps({"permissions": folders})]


def _claude_command(binary: str, request: BuilderRequest) -> list[str]:
    return [
        binary,
        "-p",
        "--model",
        request.model,
        "--effort",
        request.effort,
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--max-turns",
        str(request.max_turns),
        "--max-budget-usd",
        f"{request.max_budget_usd:.2f}",
        "--tools",
        CLAUDE_TOOLS,
        "--permission-mode",
        "acceptEdits",
        "--setting-sources",
        "project",
        "--strict-mcp-config",
        "--mcp-config",
        EMPTY_MCP_CONFIG,
        *_claude_folders(request.read_only_dirs),
    ]


def _parse_claude_stream(stdout: str) -> tuple[dict[str, object] | None, str]:
    lines = [line for line in stdout.split("\n") if line.strip()]
    events = [_json_object(line) for line in lines]
    results = [event for event in events if event and event.get("type") == "result"]
    plain = [line for line in lines if not line.lstrip().startswith("{")]
    only = results[0] if len(results) == 1 and None not in events else None
    return only, "\n".join(plain)


def _classify_claude(
    code: int | None, stdout: str, stderr: str, duration_s: float, artifact_dir: Path
) -> BuilderResult:
    final, plain = _parse_claude_stream(stdout)
    data = final if code is not None else None
    denials = _denials((data or {}).get("permission_denials"), ("tool_name",))

    def result(
        status: AttemptStatus,
        reason: str,
        *,
        budget_exceeded: bool = False,
        quota_exhausted: bool = False,
        login_refused: bool = False,
    ) -> BuilderResult:
        fields = data or {}
        cost, turns = _float(fields.get("total_cost_usd")), _int(fields.get("num_turns"))
        return BuilderResult(
            status=status,
            reason=redact_secrets(reason),
            cost_usd=None if cost is None or cost < 0 else cost,
            turns=None if turns is None or turns < 0 else turns,
            duration_s=duration_s,
            denials=denials or (),
            session_id=_str(fields.get("session_id")),
            budget_exceeded=budget_exceeded,
            quota_exhausted=quota_exhausted,
            artifact_dir=artifact_dir,
            login_refused=login_refused,
        )

    if code is None:
        return result("timeout", f"claude did not exit within {duration_s:.1f}s")
    if data is None:
        output = f"{plain}\n{stderr}"
        if code != 0 and _QUOTA_RE.search(output):
            return result("blocked", f"claude quota: {_tail(output)}", quota_exhausted=True)
        detail = _tail(output)
        return result("failed", f"claude exited {code} without one result object: {detail}")
    subtype = data.get("subtype")
    text = str(data.get("result") or "")
    if subtype in _BUDGET_SUBTYPES:
        return result("failed", f"claude stopped: {subtype}", budget_exceeded=True)
    detail = _tail(text or stderr)
    if _int(data.get("api_error_status")) == 429:
        return result("blocked", f"claude quota: {detail}", quota_exhausted=True)
    errored = code != 0 or bool(data.get("is_error")) or subtype not in (None, "success")
    if not errored and denials is None:
        return result("failed", "claude permission_denials is not a list")
    if not errored:
        note = f" with {len(denials)} permission denials" if denials else ""
        return result("done", f"claude finished{note}")
    if data.get("api_error") in _LOGIN_ERRORS or _int(data.get("api_error_status")) == 401:
        return result("blocked", f"claude login refused: {detail}", login_refused=True)
    if _BUDGET_RE.search(text):
        return result("failed", f"claude stopped: {detail}", budget_exceeded=True)
    if _QUOTA_RE.search(f"{text}\n{stderr}"):
        return result("blocked", f"claude quota: {detail}", quota_exhausted=True)
    return result("failed", f"claude failed (exit {code}, subtype {subtype}): {detail}")


def renew_claude_login(toolchain_path: Path) -> str | None:
    """Let a claude outside the sandbox save a new login. Return why it failed, or None."""
    # Its own empty folder, because claude loads project settings and hooks from where it starts.
    with tempfile.TemporaryDirectory(
        prefix="hstack-login-", dir=run_folder(), ignore_cleanup_errors=True
    ) as scratch:
        env = build_worker_env(Path(scratch), toolchain_path=toolchain_path)
        env["CLAUDE_CODE_TMPDIR"] = env["TMPDIR"]
        try:
            argv = [
                _resolve("claude", env),
                "-p",
                "Reply with the word ok.",
                "--no-session-persistence",
                "--tools",
                "",
                "--setting-sources",
                "project",
                "--strict-mcp-config",
                "--mcp-config",
                EMPTY_MCP_CONFIG,
            ]
            run = _run_process(argv, cwd=Path(scratch), env=env, timeout_s=LOGIN_RENEWAL_TIMEOUT_S)
        except (OSError, ValueError) as exc:
            return redact_secrets(f"could not start claude: {exc}")
    if run.code is None:
        return f"claude did not exit within {LOGIN_RENEWAL_TIMEOUT_S:.0f}s"
    return f"claude exited {run.code}: {_tail(run.stdout + run.stderr)}" if run.code else None


@dataclass(frozen=True, slots=True)
class ClaudeBuilderDriver:
    binary: str = "claude"
    binary_dirs: tuple[Path, ...] = ()
    toolchain_path: Path | None = None
    home_dir: Path | None = None

    @property
    def driver_name(self) -> DriverName:
        return "claude"

    @property
    def vendor(self) -> Vendor:
        return "anthropic"

    def run_builder(self, request: BuilderRequest) -> BuilderResult:
        _require_vendor(request.model, self.vendor, self.driver_name)
        started = time.monotonic()
        attempt = _open_attempt(
            self.driver_name,
            request.artifact_dir,
            request.brief,
            binary_dirs=self.binary_dirs,
            toolchain_path=self.toolchain_path,
            home_dir=self.home_dir,
        )
        try:
            binary = _confine(
                attempt, self.binary, request.cwd, read_dirs=request.read_only_dirs
            )
            run = _execute(
                attempt,
                _claude_command(binary, request),
                cwd=request.cwd,
                timeout_s=request.timeout_s,
                stdin_data=request.brief.encode("utf-8"),
                on_beat=request.on_beat,
            )
        except (OSError, ValueError) as exc:
            result = BuilderResult(
                status="failed",
                reason=redact_secrets(f"could not start {self.binary}: {exc}"),
                cost_usd=None,
                turns=None,
                duration_s=time.monotonic() - started,
                denials=(),
                session_id=None,
                budget_exceeded=False,
                quota_exhausted=False,
                artifact_dir=request.artifact_dir,
            )
        else:
            result = _classify_claude(
                run.code, run.stdout, run.stderr, run.duration_s, request.artifact_dir
            )
        _save(request.artifact_dir, result)
        return result


@dataclass(frozen=True, slots=True)
class AgyQuota:
    check: Literal["ok", "exhausted", "unreadable"]
    reason: str


def _agy_buckets(stdout: str, group_name: str) -> list[object] | None:
    usage = _json_objects(stdout)[-1]
    command = usage.get("command")
    data = command.get("data") if isinstance(command, dict) else None
    groups = data.get("groups") if isinstance(data, dict) else None
    if not isinstance(groups, list):
        raise TypeError("agy usage has no command.data.groups list")
    group = next(
        (g for g in groups if isinstance(g, dict) and g.get("name") == group_name), None
    )
    buckets = group.get("buckets") if group is not None else None
    return buckets if isinstance(buckets, list) else None


def check_agy_quota(
    model_id: str,
    *,
    binary: str,
    env: Mapping[str, str],
    cwd: Path | None = None,
    timeout_s: float = QUOTA_TIMEOUT_S,
    profile: Path | None = None,
) -> AgyQuota:
    try:
        target_vendor = model_vendor(model_id)
    except ValueError:
        return AgyQuota("unreadable", f"no agy quota group for {model_id}")
    group_name = _AGY_QUOTA_GROUPS.get(target_vendor)
    if group_name is None:
        return AgyQuota("unreadable", f"no agy quota group for {model_id}")
    try:
        argv = [binary, "usage", "--output-format", "json"]
        run = _run_process(
            argv if profile is None else sandbox_argv(profile, argv),
            cwd=cwd or Path(env["TMPDIR"]),
            env=env,
            timeout_s=timeout_s,
        )
        if run.code != 0:
            return AgyQuota("unreadable", f"agy usage exited {run.code}")
        buckets = _agy_buckets(run.stdout, group_name)
        if buckets is None:
            return AgyQuota("unreadable", f"agy usage lists no {group_name} group")
        empty: list[str] = []
        for bucket in buckets:
            if not isinstance(bucket, dict):
                raise TypeError("agy usage bucket is not an object")
            fraction = _float(bucket.get("remaining_fraction"))
            if fraction is None:
                raise TypeError("remaining_fraction is not a finite number")
            if fraction <= 0:
                empty.append(f"{bucket.get('id')} at 0%, resets {bucket.get('reset_time') or '?'}")
    except (OSError, ValueError, IndexError, KeyError, TypeError, AttributeError) as exc:
        return AgyQuota("unreadable", f"agy usage unreadable: {type(exc).__name__}")
    if empty:
        return AgyQuota("exhausted", redact_secrets("; ".join(empty)))
    return AgyQuota("ok", "")


def agy_model_id(model: str, effort: EffortLevel) -> str:
    if any(model in (f"gemini-{level}", f"claude-{level}") for level in VALID_EFFORTS):
        raise DriverError(f"model {model!r} names an effort but no model family")
    if model.endswith(f"-{effort}"):
        return model
    other = next((e for e in VALID_EFFORTS if model.endswith(f"-{e}")), None)
    if other is not None:
        raise DriverError(f"model {model!r} carries effort {other!r}, not {effort!r}")
    return f"{model}-{effort}"


def _parse_agy_stream(
    stdout: str,
) -> tuple[
    list[dict[str, object]],
    dict[str, object] | None,
    dict[str, object] | None,
    str | None,
]:
    objects = _json_objects(stdout)
    envelope = next((o for o in reversed(objects) if o.get("event") == "result"), None)
    inner = (envelope or {}).get("result")
    final = inner if isinstance(inner, dict) else None
    session = next(
        (
            s
            for o in reversed([*objects, *([final] if final else [])])
            if (s := _str(o.get("conversation_id") or o.get("session_id"))) is not None
        ),
        None,
    )
    return objects, envelope, final, session


def _agy_error_classification(
    code: int | None,
    stdout: str,
    stderr: str,
    objects: list[dict[str, object]],
    envelope: dict[str, object] | None,
    final: dict[str, object] | None,
) -> tuple[AttemptStatus, str, bool]:
    status = (final or {}).get("status")
    error = str((final or {}).get("error") or "")
    error_text = f"{stderr}\n{status or ''}\n{error}"
    if not objects:
        error_text += f"\n{stdout}"
    if _QUOTA_RE.search(error_text):
        return "blocked", f"agy quota: {_tail(error_text)}", True
    if not objects:
        return "failed", f"agy exited {code} without JSON: {_tail(stdout + stderr)}", False
    if code != 0:
        return "failed", f"agy exited {code}: {_tail(stderr or error)}", False
    if envelope is None:
        return "failed", "agy stream ended without a result event", False
    if final is None:
        return "failed", "agy result event holds no result object", False
    return "failed", f"agy reported status {status!r}", False


def _agy_builder_command(binary: str, request: BuilderRequest, model_id: str) -> list[str]:
    return [
        binary,
        "-p",
        request.brief,
        "--model",
        model_id,
        "--mode",
        "accept-edits",
        "--settings",
        _AGY_BUILDER_SETTINGS_JSON,
        "--disable-slash-commands",
        "--output-format",
        "stream-json",
        "--print-timeout",
        f"{request.timeout_s}s",
    ]


def _classify_agy_builder(
    code: int | None, stdout: str, stderr: str, duration_s: float, artifact_dir: Path
) -> BuilderResult:
    objects, envelope, final, session = _parse_agy_stream(stdout)
    listed = _denials((final or {}).get("denied_actions"), ("action", "tool_name"))
    turns = _int((final or {}).get("num_turns"))

    def result(
        status: AttemptStatus,
        reason: str,
        *,
        quota_exhausted: bool = False,
    ) -> BuilderResult:
        return BuilderResult(
            status=status,
            reason=redact_secrets(reason),
            cost_usd=None,
            turns=None if turns is None or turns < 0 else turns,
            duration_s=duration_s,
            denials=listed or (),
            session_id=session,
            budget_exceeded=False,
            quota_exhausted=quota_exhausted,
            artifact_dir=artifact_dir,
        )

    if code is None:
        return result("timeout", f"agy did not exit within {duration_s:.1f}s")
    status = (final or {}).get("status")
    if code == 0 and final is not None and status == "SUCCESS":
        if listed is None:
            return result("failed", "agy denied_actions is not a list")
        note = f" with {len(listed)} denied actions" if listed else ""
        return result("done", f"agy finished{note}")
    outcome, reason, quota_exhausted = _agy_error_classification(
        code, stdout, stderr, objects, envelope, final
    )
    return result(outcome, reason, quota_exhausted=quota_exhausted)


@dataclass(frozen=True, slots=True)
class AgyBuilderDriver:
    binary: str = "agy"
    binary_dirs: tuple[Path, ...] = ()
    toolchain_path: Path | None = None
    home_dir: Path | None = None
    vendor: Vendor = "anthropic"

    def __post_init__(self) -> None:
        if not driver_supports_vendor("agy", self.vendor):
            raise DriverError(f"agy driver does not support vendor {self.vendor!r}")

    @property
    def driver_name(self) -> DriverName:
        return "agy"

    def run_builder(self, request: BuilderRequest) -> BuilderResult:
        _require_vendor(request.model, self.vendor, self.driver_name)
        model_id = agy_model_id(request.model, request.effort)
        started = time.monotonic()
        artifact_dir = request.artifact_dir
        opened = _open_attempt(
            self.driver_name,
            artifact_dir,
            request.brief,
            binary_dirs=self.binary_dirs,
            toolchain_path=self.toolchain_path,
            home_dir=self.home_dir,
        )

        def stopped(
            status: AttemptStatus, reason: str, *, quota_exhausted: bool = False
        ) -> BuilderResult:
            result = BuilderResult(
                status=status,
                reason=redact_secrets(reason),
                cost_usd=None,
                turns=None,
                duration_s=time.monotonic() - started,
                denials=(),
                session_id=None,
                budget_exceeded=False,
                quota_exhausted=quota_exhausted,
                artifact_dir=artifact_dir,
            )
            _save(artifact_dir, result)
            return result

        size = len(request.brief.encode("utf-8"))
        if size > AGY_BRIEF_LIMIT:
            return stopped(
                "failed",
                f"builder brief is {size} bytes, over the {AGY_BRIEF_LIMIT}-byte agy argv cap",
            )
        if "\x00" in request.brief:
            return stopped("failed", "builder brief holds a NUL byte, which agy argv cannot carry")
        with _agy_home(opened) as attempt:
            try:
                resolved = _confine(attempt, self.binary, request.cwd)
            except (OSError, ValueError) as exc:
                return stopped("failed", f"could not start {self.binary}: {exc}")
            quota = check_agy_quota(
                model_id,
                binary=resolved,
                env=attempt.env,
                cwd=request.cwd,
                profile=attempt.profile,
            )
            _write_atomic(artifact_dir / "quota.json", json.dumps(asdict(quota)) + "\n")
            if quota.check == "exhausted":
                return stopped(
                    "blocked", f"agy quota exhausted: {quota.reason}", quota_exhausted=True
                )
            try:
                run = _execute(
                    attempt,
                    _agy_builder_command(resolved, request, model_id),
                    cwd=request.cwd,
                    timeout_s=request.timeout_s,
                    on_beat=request.on_beat,
                )
            except (OSError, ValueError) as exc:
                return stopped("failed", f"could not start {self.binary}: {exc}")
        result = _classify_agy_builder(
            run.code, run.stdout, run.stderr, run.duration_s, artifact_dir
        )
        _save(artifact_dir, result)
        return result


def _agy_command(binary: str, request: VerifierRequest, model_id: str, schema: Path) -> list[str]:
    return [
        binary,
        "-p",
        request.brief,
        "--model",
        model_id,
        "--mode",
        "plan",
        "--output-format",
        "stream-json",
        "--json-schema",
        str(schema),
        "--print-timeout",
        f"{request.timeout_s}s",
    ]


def _parse_verdict(
    value: object,
) -> tuple[VerdictValue, tuple[VerifierFinding, ...], tuple[UncheckedRule, ...]]:
    if not isinstance(value, dict):
        raise ValueError("structured_output is not an object")
    if set(value) != {"verdict", "findings", "unchecked"}:
        raise ValueError(
            f"structured_output keys are {sorted(value)}, not verdict, findings and unchecked"
        )
    verdict = value["verdict"]
    if verdict not in ("PASS", "FAIL"):
        raise ValueError(f"verdict {verdict!r} is not PASS or FAIL")
    raw_findings = value["findings"]
    if not isinstance(raw_findings, list):
        raise ValueError("findings is not a list")
    findings: list[VerifierFinding] = []
    for index, item in enumerate(raw_findings):
        if not isinstance(item, dict) or not {"severity", "path", "message"} <= set(item):
            raise ValueError(f"finding {index} lacks severity, path or message")
        unknown = sorted(set(item) - _FINDING_KEYS)
        if unknown:
            raise ValueError(f"finding {index} has unknown keys {unknown}")
        severity, path, message = item["severity"], item["path"], item["message"]
        line = item.get("line")
        if severity not in _SEVERITIES:
            raise ValueError(f"finding {index} severity {severity!r} is invalid")
        if not isinstance(path, str) or not isinstance(message, str):
            raise ValueError(f"finding {index} path and message must be strings")
        if line is not None and _int(line) is None:
            raise ValueError(f"finding {index} line {line!r} is not an integer")
        findings.append(VerifierFinding(severity=severity, path=path, message=message, line=line))
    if verdict == "PASS" and any(finding.severity == "blocking" for finding in findings):
        raise ValueError("verdict PASS contradicts a blocking finding")
    unchecked = _parse_unchecked(value["unchecked"])
    return ("PASS" if verdict == "PASS" else "FAIL"), tuple(findings), unchecked


def _parse_unchecked(value: object) -> tuple[UncheckedRule, ...]:
    if not isinstance(value, list):
        raise ValueError("unchecked is not a list")
    unchecked: list[UncheckedRule] = []
    for index, item in enumerate(value):
        if not isinstance(item, dict) or set(item) != _UNCHECKED_KEYS:
            raise ValueError(f"unchecked rule {index} does not have rule, reason and concerns only")
        rule, reason, concerns = item["rule"], item["reason"], item["concerns"]
        if not isinstance(rule, str) or not isinstance(reason, str):
            raise ValueError(f"unchecked rule {index} rule and reason must be strings")
        if concerns not in UNCHECKED_CONCERNS:
            raise ValueError(f"unchecked rule {index} concerns {concerns!r} is invalid")
        unchecked.append(UncheckedRule(rule=rule, reason=reason, concerns=concerns))
    return tuple(unchecked)


def _classify_agy(
    code: int | None, stdout: str, stderr: str, duration_s: float, artifact_dir: Path
) -> VerifierResult:
    objects, envelope, final, session = _parse_agy_stream(stdout)
    listed = _denials((final or {}).get("denied_actions"), ("action", "tool_name"))
    stderr_denied = ("stderr: auto-denied",) if "auto-denied" in stderr.lower() else ()
    init_events = [o for o in objects if o.get("event") == "init"]
    missing_plan = False
    injected_commands: list[str] = []
    for event in init_events:
        init = event.get("init")
        expanded = init.get("expanded_commands") if isinstance(init, dict) else None
        commands = list(expanded) if isinstance(expanded, list) else []
        if _PLAN_COMMAND not in commands:
            missing_plan = True
        else:
            commands.remove(_PLAN_COMMAND)
        injected_commands.extend(
            f"slash-command: {_denial(command, ('name',))}" for command in commands
        )
    denials = (*(listed or ()), *stderr_denied, *injected_commands)

    def result(
        status: AttemptStatus,
        reason: str,
        verdict: VerdictValue | None = None,
        findings: tuple[VerifierFinding, ...] = (),
        unchecked: tuple[UncheckedRule, ...] = (),
    ) -> VerifierResult:
        return VerifierResult(
            status=status,
            verdict=verdict,
            findings=findings,
            reason=redact_secrets(reason),
            duration_s=duration_s,
            denials=denials,
            session_id=session,
            artifact_dir=artifact_dir,
            unchecked=unchecked,
        )

    if code is None:
        return result("timeout", f"agy did not exit within {duration_s:.1f}s")
    if "--mode plan has no effect" in stderr.lower():
        return result("failed", "agy ignored --mode plan")
    if missing_plan:
        return result("failed", "agy did not activate plan mode")
    if denials:
        return result("denied", "agy plan mode denied: " + ", ".join(denials))
    if listed is None:
        return result("failed", "agy denied_actions is not a list")
    status = (final or {}).get("status")
    if code != 0 or final is None or status != "SUCCESS":
        outcome, reason, _ = _agy_error_classification(
            code, stdout, stderr, objects, envelope, final
        )
        return result(outcome, reason)
    try:
        verdict, findings, unchecked = _parse_verdict(final.get("structured_output"))
    except ValueError as exc:
        return result("failed", f"malformed verdict: {exc}")
    return result("done", f"agy verdict {verdict}", verdict, findings, unchecked)


@dataclass(frozen=True, slots=True)
class AgyVerifierDriver:
    binary: str = "agy"
    binary_dirs: tuple[Path, ...] = ()
    toolchain_path: Path | None = None
    home_dir: Path | None = None
    vendor: Vendor = "google"

    def __post_init__(self) -> None:
        if not driver_supports_vendor("agy", self.vendor):
            raise DriverError(f"agy driver does not support vendor {self.vendor!r}")

    @property
    def driver_name(self) -> DriverName:
        return "agy"

    def run_verifier(self, request: VerifierRequest) -> VerifierResult:
        _require_vendor(request.model, self.vendor, self.driver_name)
        model_id = agy_model_id(request.model, request.effort)
        started = time.monotonic()
        artifact_dir = request.artifact_dir
        opened = _open_attempt(
            self.driver_name,
            artifact_dir,
            request.brief,
            binary_dirs=self.binary_dirs,
            toolchain_path=self.toolchain_path,
            home_dir=self.home_dir,
        )

        def stopped(status: AttemptStatus, reason: str) -> VerifierResult:
            result = VerifierResult(
                status=status,
                verdict=None,
                findings=(),
                reason=redact_secrets(reason),
                duration_s=time.monotonic() - started,
                denials=(),
                session_id=None,
                artifact_dir=artifact_dir,
            )
            _save(artifact_dir, result)
            return result

        size = len(request.brief.encode("utf-8"))
        if size > AGY_BRIEF_LIMIT:
            return stopped(
                "blocked",
                f"review brief is {size} bytes, over the {AGY_BRIEF_LIMIT}-byte agy argv cap",
            )
        if "\x00" in request.brief:
            return stopped("blocked", "review brief holds a NUL byte, which agy argv cannot carry")
        if request.brief.lstrip().startswith("/"):
            return stopped("failed", "verifier brief must not start with '/'")
        schema_path = artifact_dir / "verdict.schema.json"
        with _agy_home(opened) as attempt:
            readable = (schema_path, artifact_dir / "brief.md")
            try:
                resolved = _confine(attempt, self.binary, request.cwd, readable)
            except (OSError, ValueError) as exc:
                return stopped("failed", f"could not start {self.binary}: {exc}")
            if not request.skip_quota_check:
                quota = check_agy_quota(
                    model_id,
                    binary=resolved,
                    env=attempt.env,
                    cwd=request.cwd,
                    profile=attempt.profile,
                )
                _write_atomic(artifact_dir / "quota.json", json.dumps(asdict(quota)) + "\n")
                if quota.check == "exhausted":
                    return stopped("blocked", f"agy quota exhausted: {quota.reason}")
            _write_atomic(schema_path, json.dumps(VERDICT_SCHEMA, indent=2) + "\n")
            try:
                run = _execute(
                    attempt,
                    _agy_command(resolved, request, model_id, schema_path),
                    cwd=request.cwd,
                    timeout_s=request.timeout_s,
                    on_beat=request.on_beat,
                )
            except (OSError, ValueError) as exc:
                return stopped("failed", f"could not start {self.binary}: {exc}")
        result = _classify_agy(run.code, run.stdout, run.stderr, run.duration_s, artifact_dir)
        _save(artifact_dir, result)
        return result


def _claude_review_command(binary: str, request: VerifierRequest) -> list[str]:
    return [
        binary,
        "-p",
        "--model",
        request.model,
        "--effort",
        request.effort,
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--max-turns",
        str(CLAUDE_REVIEW_MAX_TURNS),
        "--tools",
        CLAUDE_REVIEW_TOOLS,
        "--restricted",
        "--strict-mcp-config",
        "--mcp-config",
        EMPTY_MCP_CONFIG,
        "--disable-slash-commands",
        "--json-schema",
        json.dumps(VERDICT_SCHEMA),
        *_claude_folders(request.read_only_dirs),
    ]


def _classify_claude_review(run: _Exit, artifact_dir: Path) -> VerifierResult:
    ended = _classify_claude(run.code, run.stdout, run.stderr, run.duration_s, artifact_dir)
    result = VerifierResult(
        status=ended.status,
        verdict=None,
        findings=(),
        reason=ended.reason,
        duration_s=ended.duration_s,
        denials=ended.denials,
        session_id=ended.session_id,
        artifact_dir=artifact_dir,
        cost_usd=ended.cost_usd,
        login_refused=ended.login_refused,
    )
    if ended.status != "done":
        return result
    final, _ = _parse_claude_stream(run.stdout)
    answer = (final or {}).get("structured_output")
    if answer is None and ended.denials:
        denied = ", ".join(ended.denials)
        return replace(result, status="denied", reason=f"claude gave no verdict, denied: {denied}")
    try:
        verdict, findings, unchecked = _parse_verdict(answer)
    except ValueError as exc:
        return replace(result, status="failed", reason=redact_secrets(f"malformed verdict: {exc}"))
    return replace(
        result,
        verdict=verdict,
        findings=findings,
        unchecked=unchecked,
        reason=f"claude verdict {verdict}",
    )


@dataclass(frozen=True, slots=True)
class ClaudeVerifierDriver:
    binary: str = "claude"
    binary_dirs: tuple[Path, ...] = ()
    toolchain_path: Path | None = None
    home_dir: Path | None = None

    @property
    def driver_name(self) -> DriverName:
        return "claude"

    @property
    def vendor(self) -> Vendor:
        return "anthropic"

    def run_verifier(self, request: VerifierRequest) -> VerifierResult:
        _require_vendor(request.model, self.vendor, self.driver_name)
        started = time.monotonic()
        attempt = _open_attempt(
            self.driver_name,
            request.artifact_dir,
            request.brief,
            binary_dirs=self.binary_dirs,
            toolchain_path=self.toolchain_path,
            home_dir=self.home_dir,
        )
        try:
            binary = _confine(
                attempt,
                self.binary,
                request.cwd,
                read_dirs=request.read_only_dirs,
                read_only_workspace=True,
            )
            run = _execute(
                attempt,
                _claude_review_command(binary, request),
                cwd=request.cwd,
                timeout_s=request.timeout_s,
                stdin_data=request.brief.encode("utf-8"),
                on_beat=request.on_beat,
            )
        except (OSError, ValueError) as exc:
            result = VerifierResult(
                status="failed",
                verdict=None,
                findings=(),
                reason=redact_secrets(f"could not start {self.binary}: {exc}"),
                duration_s=time.monotonic() - started,
                denials=(),
                session_id=None,
                artifact_dir=request.artifact_dir,
            )
        else:
            result = _classify_claude_review(run, request.artifact_dir)
        _save(request.artifact_dir, result)
        return result


def make_builder_driver(
    driver_name: str,
    *,
    vendor: Vendor | None = None,
    binary: str | None = None,
    binary_dirs: Sequence[Path] = (),
    toolchain_path: Path | None = None,
    home_dir: Path | None = None,
) -> BuilderDriver:
    if driver_name == "claude":
        if vendor is not None and not driver_supports_vendor("claude", vendor):
            raise DriverError(f"claude driver does not support vendor {vendor!r}")
        return ClaudeBuilderDriver(
            binary=binary or "claude",
            binary_dirs=tuple(binary_dirs),
            toolchain_path=toolchain_path,
            home_dir=home_dir,
        )
    if driver_name == "agy":
        return AgyBuilderDriver(
            binary=binary or "agy",
            binary_dirs=tuple(binary_dirs),
            toolchain_path=toolchain_path,
            home_dir=home_dir,
            vendor=vendor or "anthropic",
        )
    raise DriverError(f"unknown builder driver {driver_name!r}")


def make_verifier_driver(
    driver_name: str,
    *,
    vendor: Vendor | None = None,
    binary: str | None = None,
    binary_dirs: Sequence[Path] = (),
    toolchain_path: Path | None = None,
    home_dir: Path | None = None,
) -> VerifierDriver:
    if driver_name == "claude":
        if vendor is not None and not driver_supports_vendor("claude", vendor):
            raise DriverError(f"claude driver does not support vendor {vendor!r}")
        return ClaudeVerifierDriver(
            binary=binary or "claude",
            binary_dirs=tuple(binary_dirs),
            toolchain_path=toolchain_path,
            home_dir=home_dir,
        )
    if driver_name == "agy":
        return AgyVerifierDriver(
            binary=binary or "agy",
            binary_dirs=tuple(binary_dirs),
            toolchain_path=toolchain_path,
            home_dir=home_dir,
            vendor=vendor or "google",
        )
    raise DriverError(f"unknown verifier driver {driver_name!r}")
