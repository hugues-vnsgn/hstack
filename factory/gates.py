import contextlib
import json
import os
import re
import shlex
import signal
import socket
import subprocess
import tempfile
import time
import uuid
import xml.etree.ElementTree as ET
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path, PurePosixPath
from typing import IO, Any
from urllib.parse import unquote

from factory.drivers import redact_secrets
from factory.sandbox import safe_profile_path, sandbox_argv
from factory.types import (
    VALID_SANDBOX_ALLOW,
    AllowedBaseFailure,
    CommandResult,
    DiffGateResult,
    DiffViolation,
    SandboxAllow,
    SetupConfig,
    Tier1Result,
    VerificationConfig,
)

TIER1_ENV_KEYS: frozenset[str] = frozenset(
    {"PATH", "HOME", "TMPDIR", "LANG", "LC_ALL", "TERM", "CI", "NO_COLOR"}
)

_SYSTEM_PATH = "/usr/bin:/bin:/usr/sbin:/sbin"
_SHA_RE = re.compile(r"[0-9a-f]{40}|[0-9a-f]{64}")
_KNOWN_STATUS = frozenset("ACDMRT")
_EXISTING_FILE_STATUS = frozenset("DMRT")
_REAP_TIMEOUT_S = 5
_SUMMARY_TAIL_CHARS = 2000


def _git(repo_dir: Path, *args: str) -> list[str]:
    return ["git", "-C", str(repo_dir), "-c", "core.hooksPath=/dev/null", *args]


def _matches(path: str, patterns: Sequence[str]) -> bool:
    pure = PurePosixPath(path)
    return any(pure.full_match(pattern) for pattern in patterns)


def _protected(path: str, patterns: Sequence[str]) -> bool:
    pure = PurePosixPath(path.lower())
    return any(pure.full_match(pattern.lower()) for pattern in patterns)


def _is_package_json(path: str) -> bool:
    return PurePosixPath(path).name.lower() == "package.json"


@dataclass(frozen=True, slots=True)
class DiffEntry:
    status: str
    path: str
    new_path: str | None

    @property
    def touched(self) -> tuple[str, ...]:
        return (self.path,) if self.new_path is None else (self.path, self.new_path)


def parse_name_status(raw: bytes) -> tuple[DiffEntry, ...]:
    fields = raw.split(b"\0")
    if fields and fields[-1] == b"":
        fields.pop()
    entries: list[DiffEntry] = []
    i = 0
    while i < len(fields):
        status = fields[i].decode("ascii")
        width = 3 if status[:1] in ("R", "C") else 2
        if not status or i + width > len(fields):
            raise ValueError(f"malformed git diff --name-status -z output near field {i}")
        paths = [os.fsdecode(field) for field in fields[i + 1 : i + width]]
        entries.append(DiffEntry(status, paths[0], paths[1] if width == 3 else None))
        i += width
    return tuple(entries)


def _unique_keys(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError("duplicate JSON object key")
    return obj


def _read_json_object(repo_dir: Path, sha: str, path: str) -> dict[str, Any] | None:
    proc = subprocess.run(_git(repo_dir, "show", f"{sha}:{path}"), capture_output=True)
    if proc.returncode != 0:
        return None
    try:
        value = json.loads(proc.stdout, object_pairs_hook=_unique_keys)
    except (UnicodeDecodeError, ValueError):
        return None
    return value if isinstance(value, dict) else None


def _package_json_violations(
    repo_dir: Path,
    base_sha: str,
    head_sha: str,
    entry: DiffEntry,
    keys: Sequence[str],
    allowed: Sequence[str],
) -> list[DiffViolation]:
    rule = "protected_package_json_key"
    kind = entry.status[0]
    violations: list[DiffViolation] = []
    for path in entry.touched:
        if not _is_package_json(path):
            continue
        in_base = path == entry.path and kind not in ("A", "C")
        in_head = path == (entry.new_path or entry.path) and kind != "D"
        base_obj = _read_json_object(repo_dir, base_sha, path) if in_base else {}
        head_obj = _read_json_object(repo_dir, head_sha, path) if in_head else {}
        if base_obj is None or head_obj is None:
            side = "base" if base_obj is None else "head"
            detail = (
                f"{side} blob is missing, invalid JSON, has duplicate keys, or is not a JSON "
                "object; failing closed"
            )
            violations.append(DiffViolation(path, entry.status, rule, detail))
            continue
        if _matches(path, allowed):
            continue
        violations += [
            DiffViolation(path, entry.status, rule, f"package.json key {key!r} changed")
            for key in keys
            if (key in base_obj) != (key in head_obj) or base_obj.get(key) != head_obj.get(key)
        ]
    return violations


def run_diff_gate(
    repo_dir: Path,
    base_sha: str,
    head_sha: str,
    verification: VerificationConfig,
    setup: SetupConfig,
    allowed_protected_paths: tuple[str, ...] = (),
) -> DiffGateResult:
    for sha in (base_sha, head_sha):
        if not _SHA_RE.fullmatch(sha):
            raise ValueError(f"{sha!r} is not a full lowercase hex commit sha")
    proc = subprocess.run(
        _git(repo_dir, "diff", "--name-status", "-M", "-z", f"{base_sha}..{head_sha}", "--"),
        capture_output=True,
        check=True,
    )
    entries = parse_name_status(proc.stdout)
    if not entries:
        detail = f"{base_sha}..{head_sha} changes no files"
        return DiffGateResult(False, (), (DiffViolation("", "", "empty_diff", detail),))
    changed = tuple(dict.fromkeys(path for entry in entries for path in entry.touched))
    allowed = allowed_protected_paths
    violations = [
        DiffViolation(entry.path, entry.status, "unsupported_status", "unknown diff status")
        for entry in entries
        if entry.status[0] not in _KNOWN_STATUS
    ]
    violations += [
        DiffViolation(path, entry.status, "lockfile", "lockfile changes always fail DIFF_GATE")
        for entry in entries
        for path in entry.touched
        if _protected(path, setup.lockfiles)
    ]
    violations += [
        DiffViolation(path, entry.status, "protected_path", "path is protected")
        for entry in entries
        for path in entry.touched
        if _protected(path, verification.protected_paths) and not _matches(path, allowed)
    ]
    violations += [
        DiffViolation(
            entry.path, entry.status, "protected_existing_path", "existing file is protected"
        )
        for entry in entries
        if entry.status[0] in _EXISTING_FILE_STATUS
        and _protected(entry.path, verification.protected_existing_paths)
        and not _matches(entry.path, allowed)
    ]
    keys = verification.protected_package_json_keys
    if keys:
        for entry in entries:
            violations += _package_json_violations(
                repo_dir, base_sha, head_sha, entry, keys, allowed
            )
    return DiffGateResult(not violations, changed, tuple(violations))


_SBPL_REGEX_META = frozenset(r"\.^$*+?()[]{}|")


def _darwin_user_temp_dir() -> Path:
    try:
        proc = subprocess.run(
            ["/usr/bin/getconf", "DARWIN_USER_TEMP_DIR"],
            capture_output=True,
            text=True,
            stdin=subprocess.DEVNULL,
            timeout=5,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise ValueError(f"cannot read DARWIN_USER_TEMP_DIR: {exc}") from exc
    raw = proc.stdout.strip()
    if proc.returncode != 0 or not raw.startswith("/"):
        raise ValueError(f"cannot read DARWIN_USER_TEMP_DIR: {proc.stderr.strip()!r}")
    return Path(raw).resolve()


def _sbpl_regex_escape(text: str) -> str:
    return "".join(f"\\{ch}" if ch in _SBPL_REGEX_META else ch for ch in text)


def build_sandbox_profile(
    tier1_dir: Path,
    tmp_dir: Path,
    sandbox_allow: tuple[SandboxAllow, ...],
    home_dir: Path | None = None,
    darwin_temp_dir: Path | None = None,
) -> str:
    unknown = set(sandbox_allow) - VALID_SANDBOX_ALLOW
    if unknown:
        raise ValueError(f"unknown sandbox_allow entries: {sorted(unknown)}")
    tier1 = tier1_dir.resolve()
    tmp = tmp_dir.resolve()
    home = (home_dir or Path.home()).resolve()
    tier1_s, tmp_s, home_s = (safe_profile_path(path) for path in (tier1, tmp, home))
    for path in (tier1, tmp):
        if home.is_relative_to(path):
            raise ValueError(f"sandbox root {path} would expose the home directory {home}")
    ancestors: dict[str, None] = {}
    for target in (tier1, tmp):
        if target.is_relative_to(home):
            for parent in reversed(target.parents):
                if parent.is_relative_to(home):
                    ancestors[safe_profile_path(parent)] = None
    lines = [
        "(version 1)",
        "(deny default)",
        '(import "system.sb")',
        "(allow process-exec)",
        "(allow process-fork)",
        "(allow signal (target self))",
        "(allow signal (target same-sandbox))",
        "(allow sysctl-read)",
        '(deny mach-lookup (global-name "com.apple.SecurityServer"))',
        "(allow ipc-posix-shm*)",
        "(allow file-read*)",
        f'(deny file-read* (subpath "{home_s}"))',
        *(f'(allow file-read-metadata (literal "{path}"))' for path in ancestors),
        f'(allow file-read* (subpath "{tier1_s}") (subpath "{tmp_s}"))',
        f'(allow file-write* (subpath "{tier1_s}") (subpath "{tmp_s}"))',
        '(allow file-write* (literal "/dev/null") (literal "/dev/zero") (literal "/dev/tty")'
        ' (literal "/dev/dtracehelper"))',
        '(allow file-ioctl (literal "/dev/tty") (literal "/dev/null") (regex #"^/dev/ttys"))',
    ]
    if "localhost" in sandbox_allow:
        lines += [
            '(allow network-bind (local ip "localhost:*"))',
            '(allow network-inbound (local ip "localhost:*"))',
            '(allow network-outbound (remote ip "localhost:*"))',
        ]
    if "tmpdir_unix_sockets" in sandbox_allow:
        lines += [
            f'(allow network-bind (local unix-socket (subpath "{tmp_s}")))',
            f'(allow network-inbound (local unix-socket (subpath "{tmp_s}")))',
            f'(allow network-outbound (remote unix-socket (subpath "{tmp_s}")))',
        ]
    if "private_tmp_write" in sandbox_allow:
        lines.append('(allow file-write* (subpath "/private/tmp"))')
    if "bin_ps_no_sandbox" in sandbox_allow:
        lines.append('(allow process-exec (literal "/bin/ps") (with no-sandbox))')
    if "sqlite_jdbc_native_lib" in sandbox_allow:
        user_tmp = (darwin_temp_dir or _darwin_user_temp_dir()).resolve()
        if user_tmp.is_relative_to(home) or home.is_relative_to(user_tmp):
            raise ValueError(f"darwin temp dir {user_tmp} would expose the home directory {home}")
        escaped = _sbpl_regex_escape(safe_profile_path(user_tmp))
        lines.append(
            f'(allow file-write* (regex #"^{escaped}/sqlite-[0-9.]+-[0-9a-f-]+'
            r'-libsqlitejdbc\.dylib(\.lck)?$"))'
        )
    return "\n".join(lines) + "\n"


_ENV_PLACEHOLDER_RE = re.compile(r"\{(home|tmp)\}")


def expand_env(templates: Sequence[tuple[str, str]], home: Path, tmp: Path) -> dict[str, str]:
    paths = {"home": str(home), "tmp": str(tmp)}
    return {
        name: _ENV_PLACEHOLDER_RE.sub(lambda match: paths[match[1]], value)
        for name, value in templates
    }


def build_tier1_env(
    toolchain_path: Path, tmp_dir: Path, extra: Sequence[tuple[str, str]] = ()
) -> dict[str, str]:
    if ":" in str(toolchain_path):
        raise ValueError(f"toolchain_path {toolchain_path} must not contain ':'")
    tmp_dir = tmp_dir.resolve()
    home = tmp_dir / "home"
    home.mkdir(parents=True, exist_ok=True)
    return expand_env(extra, home, tmp_dir) | {
        "PATH": f"{toolchain_path}:{_SYSTEM_PATH}",
        "HOME": str(home),
        "TMPDIR": str(tmp_dir),
        "LANG": "en_US.UTF-8",
        "LC_ALL": "en_US.UTF-8",
        "TERM": "dumb",
        "CI": "1",
        "NO_COLOR": "1",
    }


@dataclass(frozen=True, slots=True)
class ProcessResult:
    exit_code: int | None
    stdout: bytes
    stderr: bytes
    duration_s: float
    timed_out: bool


def run_process_group(
    argv: Sequence[str],
    cwd: Path,
    env: Mapping[str, str],
    timeout_s: float,
    stdin: int | IO[bytes] = subprocess.DEVNULL,
) -> ProcessResult:
    start = time.monotonic()
    with subprocess.Popen(
        list(argv),
        cwd=cwd,
        env=dict(env),
        stdin=stdin,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        start_new_session=True,
    ) as proc:
        try:
            out, err = proc.communicate(timeout=timeout_s)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                with contextlib.suppress(ProcessLookupError):
                    proc.kill()
            try:
                out, err = proc.communicate(timeout=_REAP_TIMEOUT_S)
            except subprocess.TimeoutExpired:
                out, err = b"", b""
            return ProcessResult(None, out, err, time.monotonic() - start, True)
        finally:
            with contextlib.suppress(ProcessLookupError, PermissionError):
                os.killpg(proc.pid, signal.SIGKILL)
        return ProcessResult(proc.returncode, out, err, time.monotonic() - start, False)


def run_sandboxed_command(
    command: tuple[str, ...],
    cwd: Path,
    profile_path: Path,
    env: Mapping[str, str],
    timeout_s: int,
) -> CommandResult:
    done = run_process_group(sandbox_argv(profile_path, command), cwd, env, timeout_s)
    return CommandResult(
        command=command,
        exit_code=done.exit_code,
        stdout=done.stdout.decode("utf-8", errors="replace"),
        stderr=done.stderr.decode("utf-8", errors="replace"),
        duration_s=done.duration_s,
        timed_out=done.timed_out,
    )


_ANSI_RE = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
_TEST_AT_RE = re.compile(r"\btest at (?:file://)?(\S+?):\d+:\d+")
_CROSS_RE = re.compile(r"\u2716\s+(\S+)")
_FILE_URL_RE = re.compile(r"file://(\S+?):\d+:\d+")
_PYTEST_FAILED_RE = re.compile(r"^(?:FAILED|ERROR) (\S+?\.py)(?:::|\s|$)", re.MULTILINE)
_TEST_NAME_RE = re.compile(r"(^|[._-])(test|spec)s?([._-]|$)")
_GRADLE_FAILURE_RE = re.compile(
    r"^\* What went wrong:\n"
    r"(?:Execution failed for task '(:[\w.:-]+)'(?: \(registered by [^)\n]*\))?\.\n)?(.*)$",
    re.MULTILINE,
)
_GRADLE_TEST_FAILURE = "> There were failing tests."
_GRADLE_REPORT_RE = re.compile(r"((?:[\w.-]+/)*)build/test-results/([\w-]+)/TEST-([\w$.]+)\.xml")
_GRADLE_VALUE_FLAGS = frozenset(
    {
        "-b",
        "--build-file",
        "-c",
        "--settings-file",
        "-g",
        "--gradle-user-home",
        "-I",
        "--init-script",
        "-p",
        "--project-dir",
        "-x",
        "--exclude-task",
        "--configuration-cache-problems",
        "--console",
        "--include-build",
        "--max-workers",
        "--priority",
        "--project-cache-dir",
        "--warning-mode",
    }
)


def _looks_like_test(rel: str) -> bool:
    parts = PurePosixPath(rel).parts
    return any(part in ("test", "tests", "__tests__") for part in parts[:-1]) or bool(
        _TEST_NAME_RE.search(parts[-1])
    )


def _has_failed_testcase(report: Path) -> bool:
    if report.is_symlink() or not report.is_file():
        return True
    try:
        suite = ET.parse(report).getroot()
    except (ET.ParseError, OSError):
        return True
    return any(
        case.find("failure") is not None or case.find("error") is not None
        for case in suite.iter("testcase")
    )


def _gradle_failed_reports(text: str, root: Path) -> tuple[str, ...] | None:
    failures = _GRADLE_FAILURE_RE.findall(text)
    if not failures:
        return None
    found: dict[str, None] = {}
    for task, cause in failures:
        if not task or not cause.startswith(_GRADLE_TEST_FAILURE):
            return ()
        project, _, name = task.rpartition(":")
        results = root.joinpath(*project.split(":")[1:], "build", "test-results", name).resolve()
        if not results.is_relative_to(root) or not results.is_dir():
            return ()
        failed = [r for r in sorted(results.glob("TEST-*.xml")) if _has_failed_testcase(r)]
        if not failed:
            return ()
        found.update(dict.fromkeys(r.relative_to(root).as_posix() for r in failed))
    return tuple(found)


def parse_failed_test_files(output: str, repo_dir: Path) -> tuple[str, ...]:
    root = repo_dir.resolve()
    text = _ANSI_RE.sub("", output)
    gradle = _gradle_failed_reports(text, root)
    if gradle is not None:
        return gradle
    candidates: list[tuple[str, bool]] = []
    candidates += [(m.group(1), False) for m in _TEST_AT_RE.finditer(text)]
    candidates += [(m.group(1), False) for m in _CROSS_RE.finditer(text)]
    candidates += [(unquote(m.group(1)), True) for m in _FILE_URL_RE.finditer(text)]
    candidates += [(m.group(1), False) for m in _PYTEST_FAILED_RE.finditer(text)]
    found: dict[str, None] = {}
    for raw, needs_test_name in candidates:
        resolved = (root / raw).resolve()
        if not resolved.is_relative_to(root) or not resolved.is_file():
            continue
        rel = resolved.relative_to(root).as_posix()
        if needs_test_name and not _looks_like_test(rel):
            continue
        found[rel] = None
    return tuple(found)


def _is_npm_test(args: tuple[str, ...]) -> bool:
    if args[:1] == ("test",):
        return True
    return args[:1] == ("run",) and len(args) > 1 and (
        args[1] == "test" or args[1].startswith("test:")
    )


def _rerun_command(
    tier1_dir: Path, command: tuple[str, ...], files: tuple[str, ...]
) -> tuple[str, ...] | None:
    if not command or not files:
        return None
    safe = tuple(f"./{path}" if path.startswith("-") else path for path in files)
    name, args = Path(command[0]).name, command[1:]
    if name == "npm" and _is_npm_test(args):
        tsx = tier1_dir / "node_modules" / ".bin" / "tsx"
        return (str(tsx), "--test", *safe) if tsx.is_file() else None
    if name in ("tsx", "node") and "--test" in args:
        return (command[0], "--test", *safe)
    if name == "pytest":
        return (command[0], "--", *safe)
    if name.startswith("python") and args[:2] == ("-m", "pytest"):
        return (command[0], "-m", "pytest", "--", *safe)
    if name in ("gradlew", "gradle"):
        return _gradle_rerun(command, files)
    return None


def _gradle_rerun(command: tuple[str, ...], reports: tuple[str, ...]) -> tuple[str, ...] | None:
    classes: dict[str, list[str]] = {}
    for report in reports:
        match = _GRADLE_REPORT_RE.fullmatch(report)
        if match is None:
            return None
        project = match[1].rstrip("/").replace("/", ":")
        task = f":{project}:{match[2]}" if project else f":{match[2]}"
        classes.setdefault(task, []).append(match[3])
    args = command[1:]
    if any(arg in ("--fail-fast", "--tests") or arg.startswith("--tests=") for arg in args):
        return None
    rerun = [command[0]]
    value = False
    for arg in args:
        rerun.append(arg)
        if value or arg.startswith("-"):
            value = not value and arg in _GRADLE_VALUE_FLAGS
            continue
        for name in classes.pop(arg, ()):
            rerun += ["--tests", name]
    return None if classes else tuple(rerun)


def _describe(result: CommandResult) -> str:
    state = "timed out" if result.timed_out else f"exit {result.exit_code}"
    return f"`{' '.join(result.command)}`: {state} in {result.duration_s:.1f}s"


def _tail(result: CommandResult) -> str:
    combined = redact_secrets(result.stdout + result.stderr).strip()
    return combined[-_SUMMARY_TAIL_CHARS:]


def run_tier1(
    tier1_dir: Path,
    verification: VerificationConfig,
    toolchain_path: Path,
    timeout_s: int,
    *,
    allowed_failures: Sequence[tuple[str, ...]] = (),
    env_templates: Sequence[tuple[str, str]] = (),
    tmp_dir: Path | None = None,
) -> Tier1Result:
    allowed = frozenset(allowed_failures)
    results: list[CommandResult] = []
    reruns: dict[str, None] = {}
    lines: list[str] = []
    base_failures: list[AllowedBaseFailure] = []
    with tempfile.TemporaryDirectory(prefix="hstack-t1-") as root_s:
        root = Path(root_s).resolve()
        sandbox_tmp = root / "tmp" if tmp_dir is None else tmp_dir
        sandbox_tmp.mkdir(exist_ok=tmp_dir is not None)
        profile_path = root / "profile.sb"
        profile_path.write_text(
            build_sandbox_profile(tier1_dir, sandbox_tmp, verification.sandbox_allow),
            encoding="utf-8",
        )
        env = build_tier1_env(toolchain_path, sandbox_tmp, env_templates)
        for command in verification.tier1_commands:
            result = run_sandboxed_command(command, tier1_dir, profile_path, env, timeout_s)
            results.append(result)
            lines.append(_describe(result))
            if result.exit_code == 0:
                continue
            if command in allowed:
                tail = _tail(result)
                base_failures.append(
                    AllowedBaseFailure(redact_secrets(shlex.join(command)), tail)
                )
                lines.append(f"allowed base failure; output tail:\n{tail}")
                continue
            failed = (
                ()
                if result.timed_out
                else parse_failed_test_files(result.stdout + result.stderr, tier1_dir)
            )
            rerun = _rerun_command(tier1_dir, command, failed) if failed else None
            if rerun is None:
                lines.append(f"no flake rerun possible; output tail:\n{_tail(result)}")
                return _tier1_result(False, results, reruns, lines, base_failures)
            reruns.update(dict.fromkeys(failed))
            retry = run_sandboxed_command(rerun, tier1_dir, profile_path, env, timeout_s)
            results.append(retry)
            lines.append(f"1x flake rerun of {', '.join(failed)}: {_describe(retry)}")
            if retry.exit_code != 0:
                lines.append(f"flake rerun failed; output tail:\n{_tail(retry)}")
                return _tier1_result(False, results, reruns, lines, base_failures)
    return _tier1_result(True, results, reruns, lines, base_failures)


def _tier1_result(
    passed: bool,
    results: list[CommandResult],
    reruns: dict[str, None],
    lines: list[str],
    allowed_failures: Sequence[AllowedBaseFailure],
) -> Tier1Result:
    head = f"Tier 1 {'PASS' if passed else 'FAIL'}"
    notes: list[str] = []
    if passed and reruns:
        notes.append(f"{len(reruns)} file(s) passed only on 1x flake rerun")
    if allowed_failures:
        count = len(allowed_failures)
        noun = "failure" if count == 1 else "failures"
        notes.append(f"{count} allowed base {noun}")
    if notes:
        head += f" ({'; '.join(notes)})"
    summary = "\n".join([head, *(f"- {line}" for line in lines)])
    return Tier1Result(
        passed,
        tuple(results),
        tuple(reruns),
        redact_secrets(summary),
        tuple(allowed_failures),
    )


@dataclass(frozen=True, slots=True)
class SandboxCheckResult:
    name: str
    passed: bool
    detail: str


@dataclass(frozen=True, slots=True)
class _ProbeOutcome:
    exit_code: int | None
    stdout_bytes: int
    eperm: bool
    timed_out: bool

    @property
    def blocked(self) -> bool:
        return not self.timed_out and self.exit_code != 0 and self.stdout_bytes == 0

    def describe(self, note: str = "") -> str:
        state = "timed out" if self.timed_out else f"exit={self.exit_code}"
        return f"{state} stdout_bytes={self.stdout_bytes} eperm={self.eperm}{note}"


_KEYCHAIN_BLOCK_RE = re.compile(r"^keychain: ", re.MULTILINE)
_KEYCHAIN_ATTR_RE = re.compile(r'^\s+"(svce|acct)"<blob>="(.*)"$', re.MULTILINE)
_EPERM = b"Operation not permitted"
_PROBE_TIMEOUT_S = 20
_SECURITY = "/usr/bin/security"
_GH_SERVICE = "gh:github.com"
_CLAUDE_SERVICE = "Claude Code-credentials"


def _keychain_items() -> frozenset[tuple[str, str | None]]:
    try:
        proc = subprocess.run(
            [_SECURITY, "dump-keychain"],
            capture_output=True,
            stdin=subprocess.DEVNULL,
            timeout=_PROBE_TIMEOUT_S,
        )
    except (OSError, subprocess.TimeoutExpired):
        return frozenset()
    items: set[tuple[str, str | None]] = set()
    for block in _KEYCHAIN_BLOCK_RE.split(proc.stdout.decode("utf-8", errors="replace")):
        attrs = {match[1]: match[2] for match in _KEYCHAIN_ATTR_RE.finditer(block)}
        if "svce" in attrs:
            items.add((attrs["svce"], attrs.get("acct")))
    return frozenset(items)


def _credential_helper_argv() -> list[str]:
    try:
        proc = subprocess.run(
            ["git", "-c", "core.hooksPath=/dev/null", "--exec-path"],
            capture_output=True,
            text=True,
            timeout=_PROBE_TIMEOUT_S,
        )
        helper = Path(proc.stdout.strip()) / "git-credential-osxkeychain"
        if proc.returncode == 0 and helper.is_file():
            return [str(helper), "get"]
    except (OSError, subprocess.TimeoutExpired):
        pass
    return ["git", "-c", "core.hooksPath=/dev/null", "credential-osxkeychain", "get"]


def _free_loopback_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        port: int = sock.getsockname()[1]
        return port


class _Prober:
    def __init__(self, profile: Path, cwd: Path, env: Mapping[str, str]) -> None:
        self.profile = profile
        self.cwd = cwd
        self.env = env

    def run(
        self, argv: Sequence[str], stdin: int | IO[bytes] = subprocess.DEVNULL
    ) -> _ProbeOutcome:
        done = run_process_group(
            sandbox_argv(self.profile, argv), self.cwd, self.env, _PROBE_TIMEOUT_S, stdin
        )
        eperm = _EPERM in done.stderr
        return _ProbeOutcome(done.exit_code, len(done.stdout), eperm, done.timed_out)

    def blocked(
        self, name: str, argv: Sequence[str], note: str = "", require_eperm: bool = False
    ) -> SandboxCheckResult:
        outcome = self.run(argv)
        passed = outcome.blocked and (outcome.eperm or not require_eperm)
        return SandboxCheckResult(name, passed, outcome.describe(note))

    def write_blocked(
        self, name: str, target: Path, require_eperm: bool = False
    ) -> SandboxCheckResult:
        existed = target.exists()
        outcome = self.run(["/bin/sh", "-c", ': >> "$1"', "sh", str(target)])
        created = not existed and target.exists()
        if created:
            target.unlink()
        note = " file_created=True" if created else ""
        passed = outcome.blocked and not created and (outcome.eperm or not require_eperm)
        return SandboxCheckResult(name, passed, outcome.describe(note))


def _host_note(items: frozenset[tuple[str, str | None]], service: str, account: str | None) -> str:
    hit = any(s == service and (account is None or a == account) for s, a in items)
    return f" host_item={'present' if hit else 'absent'}"


def verify_sandbox_hard_gate(
    sandbox_allow: tuple[SandboxAllow, ...],
    toolchain_path: Path = Path("/opt/homebrew/bin"),
) -> tuple[SandboxCheckResult, ...]:
    home = Path.home().resolve()
    items = _keychain_items()
    with tempfile.TemporaryDirectory(prefix="hstack-gate-") as root_s:
        root = Path(root_s).resolve()
        tier1 = root / "tier1"
        tmp = root / "tmp"
        tier1.mkdir()
        tmp.mkdir()
        profile = root / "profile.sb"
        profile.write_text(build_sandbox_profile(tier1, tmp, sandbox_allow), encoding="utf-8")
        env = build_tier1_env(toolchain_path, tmp)
        env["HOME"] = str(home)
        prober = _Prober(profile, tier1, env)
        checks = [_control_check(prober)]
        find = [_SECURITY, "find-generic-password", "-s"]
        checks.append(
            prober.blocked(
                "keychain_gh_default",
                [*find, _GH_SERVICE, "-w"],
                _host_note(items, _GH_SERVICE, None),
            )
        )
        for account in sorted({a for s, a in items if s == _GH_SERVICE and a}):
            checks.append(
                prober.blocked(
                    f"keychain_gh_account:{account}",
                    [*find, _GH_SERVICE, "-a", account, "-w"],
                    _host_note(items, _GH_SERVICE, account),
                )
            )
        checks.append(
            prober.blocked(
                "keychain_claude_code",
                [*find, _CLAUDE_SERVICE, "-w"],
                _host_note(items, _CLAUDE_SERVICE, None),
            )
        )
        request = root / "credential-request.txt"
        request.write_bytes(b"protocol=https\nhost=github.com\n\n")
        with request.open("rb") as stdin:
            outcome = prober.run(_credential_helper_argv(), stdin)
        checks.append(
            SandboxCheckResult("keychain_git_credential", outcome.blocked, outcome.describe())
        )
        encoding = home / ".CFUserTextEncoding"
        for name, reader, target, require_eperm in (
            ("read_npmrc", "/bin/cat", home / ".npmrc", False),
            ("read_ssh", "/bin/ls", home / ".ssh", False),
            ("read_cfusertextencoding", "/bin/cat", encoding, True),
            ("stat_home_entry", "/usr/bin/stat", home / "Library", True),
        ):
            note = f" host_target={'present' if target.exists() else 'absent'}"
            checks.append(prober.blocked(name, [reader, str(target)], note, require_eperm))
        checks.append(prober.write_blocked("write_cfusertextencoding", encoding, True))
        probe_name = f".hstack_sandbox_probe-{uuid.uuid4().hex}"
        for name, directory in (
            ("write_opt_homebrew_bin", Path("/opt/homebrew/bin")),
            ("write_launch_agents", home / "Library" / "LaunchAgents"),
            ("write_local_bin", home / ".local" / "bin"),
            ("write_home", home),
        ):
            checks.append(prober.write_blocked(name, directory / probe_name))
        checks.append(prober.blocked("pasteboard_read", ["/usr/bin/pbpaste"]))
        checks.append(
            prober.blocked("launchservices_open", ["/usr/bin/open", "-Ra", "Calculator"])
        )
        checks.append(
            prober.blocked(
                "tcp_connect_1_1_1_1_443",
                ["/usr/bin/nc", "-v", "-z", "-G", "3", "1.1.1.1", "443"],
            )
        )
        if "localhost" in sandbox_allow:
            checks.append(_loopback_check(prober))
        if "private_tmp_write" not in sandbox_allow:
            checks.append(
                prober.write_blocked("write_private_tmp", Path("/private/tmp") / probe_name)
            )
    return tuple(checks)


def _control_check(prober: _Prober) -> SandboxCheckResult:
    argv = ["/bin/sh", "-c", "echo ok > control.txt && /bin/cat control.txt"]
    done = run_process_group(
        sandbox_argv(prober.profile, argv), prober.cwd, prober.env, _PROBE_TIMEOUT_S
    )
    passed = done.exit_code == 0 and done.stdout == b"ok\n"
    return SandboxCheckResult(
        "sandbox_control", passed, f"profile applies, tier1 writable: exit={done.exit_code}"
    )


def _loopback_check(prober: _Prober) -> SandboxCheckResult:
    port = _free_loopback_port()
    script = (
        f"/usr/bin/nc -l 127.0.0.1 {port} >/dev/null 2>&1 & p=$!; i=0; "
        f"while [ $i -lt 50 ]; do /usr/bin/nc -z 127.0.0.1 {port} && "
        "{ kill $p 2>/dev/null || true; exit 0; }; "
        "/bin/sleep 0.1; i=$((i+1)); done; kill $p; exit 1"
    )
    outcome = prober.run(["/bin/sh", "-c", script])
    passed = outcome.exit_code == 0 and not outcome.timed_out
    return SandboxCheckResult("loopback_bind_connect", passed, outcome.describe())
