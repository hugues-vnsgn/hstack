import hashlib
import math
import os
import re
import shlex
import stat
import tomllib
from collections.abc import Callable, Mapping
from pathlib import Path, PurePosixPath
from typing import cast

from factory.gates import TIER1_ENV_KEYS
from factory.sandbox import safe_profile_path
from factory.types import (
    GITHUB_LOGIN,
    VALID_DRIVERS,
    VALID_EFFORTS,
    VALID_SANDBOX_ALLOW,
    BudgetsConfig,
    DriverName,
    DriversConfig,
    EffortLevel,
    HoldoutSet,
    RepoConfig,
    SandboxAllow,
    SetupConfig,
    VerificationConfig,
    WorkItemSpec,
    github_issue_reference,
)

SLUG = re.compile(r"[a-z0-9]+(?:[-_][a-z0-9]+)*")

_TOP_KEYS = frozenset(
    {
        "repo_id",
        "repo_path",
        "default_base_branch",
        "forge_account",
        "toolchain_path",
        "drivers",
        "budgets",
        "setup",
        "verification",
    }
)
_OPTIONAL_TOP_KEYS = frozenset({"intake"})
_INTAKE_KEYS = frozenset({"trusted_authors"})
_DRIVERS_KEYS = frozenset(
    {
        "builder_driver",
        "builder_model",
        "builder_effort",
        "verifier_driver",
        "verifier_model",
        "verifier_effort",
    }
)
_DRIVERS_OPTIONAL_KEYS = frozenset({"allow_same_vendor_verifier", "read_only_dirs"})
_PRIVATE_IN_HOME = (".hstack*", ".claude*", ".ssh", ".gnupg", ".aws", ".config", "Library")
_BUDGETS_KEYS = frozenset(
    {"max_fix_rounds", "max_builder_turns", "max_builder_budget_usd", "max_worker_timeout_s"}
)
_SETUP_KEYS = frozenset({"deps_cache_dir", "lockfiles", "install_commands"})
_SETUP_OPTIONAL_KEYS = frozenset({"cache_dirs", "env"})
_ENV_NAME = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
_ENV_PATH = re.compile(
    r"(?<![^\s:,;=])\{(?:home|tmp)\}(?:/[A-Za-z0-9._+-]+)*(?![A-Za-z0-9._+/-])"
)
_ENV_UNSAFE = frozenset("{}/$`~\\")
_VERIFICATION_KEYS = frozenset(
    {
        "tier1_commands",
        "protected_paths",
        "protected_existing_paths",
        "protected_package_json_keys",
        "sandbox_allow",
    }
)
_VERIFICATION_OPTIONAL_KEYS = frozenset({"format_commands"})

_SPEC_REQUIRED = frozenset({"id", "repo", "title"})
_SPEC_KEYS = _SPEC_REQUIRED | {
    "base_branch",
    "allowed_protected_paths",
    "allowed_failing_base_commands",
    "source",
    "holdouts",
}
_SPEC_LIST_KEYS = frozenset(
    {"allowed_protected_paths", "allowed_failing_base_commands", "holdouts"}
)
_HOLDOUT_MANIFEST = "holdout.toml"
_HOLDOUT_FILES = "files"
_HOLDOUT_KEYS = frozenset({"files", "commands"})
_FENCE = "---"
_SPEC_KEY_LINE = re.compile(r"([a-z_]+):(?:[ \t]+(.*))?")
_SPEC_ITEM_LINE = re.compile(r"[ \t]*-[ \t]+(.*)")
_ESCAPES = {'"': '"', "\\": "\\", "n": "\n", "t": "\t"}
_QUOTES = "'\""
_LIST_STOPS = ",[]" + _QUOTES


class ConfigError(ValueError):
    pass


def default_hstack_home() -> Path:
    configured = os.environ.get("HSTACK_HOME", "").strip()
    return Path(configured).expanduser() if configured else Path.home() / ".hstack"


def _table(
    data: Mapping[str, object],
    keys: frozenset[str],
    where: str,
    *,
    optional: frozenset[str] = frozenset(),
) -> Mapping[str, object]:
    missing = keys - data.keys()
    unknown = data.keys() - (keys | optional)
    if missing:
        raise ConfigError(f"{where}: missing key(s) {', '.join(sorted(missing))}")
    if unknown:
        raise ConfigError(f"{where}: unknown key(s) {', '.join(sorted(unknown))}")
    return data


def _sub_table(
    data: Mapping[str, object],
    key: str,
    keys: frozenset[str],
    optional: frozenset[str] = frozenset(),
) -> Mapping[str, object]:
    value = data[key]
    if not isinstance(value, dict):
        raise ConfigError(f"[{key}] must be a table")
    return _table(cast(dict[str, object], value), keys, f"[{key}]", optional=optional)


def _string(value: object, where: str) -> str:
    if not isinstance(value, str) or not value.strip():
        raise ConfigError(f"{where} must be a non-empty string")
    if "\x00" in value:
        raise ConfigError(f"{where} must not contain a NUL byte")
    return value


def _token(value: object, where: str) -> str:
    text = _string(value, where)
    if text.startswith("-") or any(ch.isspace() or not ch.isprintable() for ch in text):
        raise ConfigError(
            f"{where} must not start with '-' or contain whitespace or control characters, "
            f"got {text!r}"
        )
    return text


def _slug(value: object, where: str) -> str:
    text = _string(value, where)
    if not SLUG.fullmatch(text):
        raise ConfigError(f"{where} must be a lowercase slug, got {text!r}")
    return text


def _github_login(value: object, where: str) -> str:
    text = _string(value, where)
    if not GITHUB_LOGIN.fullmatch(text):
        raise ConfigError(f"{where} must be a GitHub login, got {text!r}")
    return text


def _choice(value: object, allowed: frozenset[str], where: str) -> str:
    text = _string(value, where)
    if text not in allowed:
        raise ConfigError(f"{where} must be one of {', '.join(sorted(allowed))}, got {text!r}")
    return text


def _absolute_path(value: object, where: str) -> Path:
    path = Path(_string(value, where)).expanduser()
    if not path.is_absolute():
        raise ConfigError(f"{where} must be an absolute path, got {str(path)!r}")
    return path


def _relative_path(value: object, where: str) -> str:
    text = _string(value, where)
    path = PurePosixPath(text)
    if (
        path.is_absolute()
        or not path.parts
        or ".." in path.parts
        or path.as_posix() != text
        or text != text.strip()
        or "\\" in text
    ):
        raise ConfigError(f"{where} must be a repository-relative path, got {text!r}")
    return text


def _int(value: object, where: str) -> int:
    if isinstance(value, bool) or not isinstance(value, int):
        raise ConfigError(f"{where} must be an integer")
    return value


def _bool(value: object, where: str) -> bool:
    if not isinstance(value, bool):
        raise ConfigError(f"{where} must be true or false")
    return value


def _number(value: object, where: str) -> float:
    if isinstance(value, bool) or not isinstance(value, int | float):
        raise ConfigError(f"{where} must be a number")
    if not math.isfinite(value):
        raise ConfigError(f"{where} must be finite")
    return float(value)


def _list[T](value: object, where: str, item: Callable[[object, str], T]) -> tuple[T, ...]:
    if not isinstance(value, list):
        raise ConfigError(f"{where} must be a list")
    return tuple(item(element, f"{where}[{index}]") for index, element in enumerate(value))


def _command(value: object, where: str) -> tuple[str, ...]:
    command = _list(value, where, _string)
    if not command:
        raise ConfigError(f"{where} must be a non-empty command")
    return command


def _sandbox_allow(value: object, where: str) -> SandboxAllow:
    return cast(SandboxAllow, _choice(value, VALID_SANDBOX_ALLOW, where))


def _holds(outer: Path, inner: Path) -> bool:
    # A Mac ignores the case of a path, so `~/.SSH` is `~/.ssh`. Compare the folders, not the names.
    return outer.exists() and any(
        path.exists() and path.samefile(outer) for path in (inner, *inner.parents)
    )


def _read_only_dir(value: object, where: str, repo_path: Path, hstack_home: Path) -> Path:
    path = _absolute_path(value, where).resolve()
    if not path.is_dir():
        raise ConfigError(f"{where} must be an existing folder, not a glob, got {str(path)!r}")
    try:
        safe_profile_path(path)
    except ValueError as exc:
        raise ConfigError(f"{where}: {exc}") from exc
    home = Path.home()
    if _holds(path, home.resolve()):
        raise ConfigError(f"{where} must not be or hold the home folder, got {str(path)!r}")
    in_home = (place for pattern in _PRIVATE_IN_HOME for place in home.glob(pattern))
    for place in (hstack_home, repo_path, *in_home):
        if _holds(path, place.resolve()) or _holds(place, path):
            raise ConfigError(f"{where} must not hold or lie in {place}, got {str(path)!r}")
    return path


def _drivers(data: Mapping[str, object], repo_path: Path, hstack_home: Path) -> DriversConfig:
    table = _sub_table(data, "drivers", _DRIVERS_KEYS, _DRIVERS_OPTIONAL_KEYS)
    try:
        return DriversConfig(
            builder_driver=cast(
                DriverName, _choice(table["builder_driver"], VALID_DRIVERS, "builder_driver")
            ),
            builder_model=_string(table["builder_model"], "builder_model"),
            builder_effort=cast(
                EffortLevel, _choice(table["builder_effort"], VALID_EFFORTS, "builder_effort")
            ),
            verifier_driver=cast(
                DriverName, _choice(table["verifier_driver"], VALID_DRIVERS, "verifier_driver")
            ),
            verifier_model=_string(table["verifier_model"], "verifier_model"),
            verifier_effort=cast(
                EffortLevel, _choice(table["verifier_effort"], VALID_EFFORTS, "verifier_effort")
            ),
            allow_same_vendor_verifier=_bool(
                table.get("allow_same_vendor_verifier", False), "allow_same_vendor_verifier"
            ),
            read_only_dirs=tuple(
                dict.fromkeys(
                    _list(
                        table.get("read_only_dirs", []),
                        "read_only_dirs",
                        lambda item, at: _read_only_dir(item, at, repo_path, hstack_home),
                    )
                )
            ),
        )
    except ConfigError:
        raise
    except ValueError as exc:
        raise ConfigError(f"[drivers]: {exc}") from exc


def _budgets(data: Mapping[str, object]) -> BudgetsConfig:
    table = _sub_table(data, "budgets", _BUDGETS_KEYS)
    try:
        return BudgetsConfig(
            max_fix_rounds=_int(table["max_fix_rounds"], "max_fix_rounds"),
            max_builder_turns=_int(table["max_builder_turns"], "max_builder_turns"),
            max_builder_budget_usd=_number(
                table["max_builder_budget_usd"], "max_builder_budget_usd"
            ),
            max_worker_timeout_s=_int(table["max_worker_timeout_s"], "max_worker_timeout_s"),
        )
    except ConfigError:
        raise
    except ValueError as exc:
        raise ConfigError(f"[budgets]: {exc}") from exc


def _cache_dir(value: object, where: str) -> str:
    text = _relative_path(value, where)
    if "/" in text or text == ".":
        raise ConfigError(f"{where} must be one directory name under HOME, got {text!r}")
    return text


def _env_value(value: object, where: str) -> str:
    text = _string(value, where)
    paths = list(_ENV_PATH.finditer(text))
    rest = _ENV_PATH.sub("", text)
    if (
        any(".." in match[0].split("/") for match in paths)
        or ".." in rest
        or any(ch in _ENV_UNSAFE or not ch.isprintable() for ch in rest)
    ):
        raise ConfigError(
            f"{where} may name paths only as {{home}} or {{tmp}} plus relative segments, "
            f"got {text!r}"
        )
    return text


def _env(value: object) -> tuple[tuple[str, str], ...]:
    if not isinstance(value, dict):
        raise ConfigError("[setup] env must be a table")
    for name in cast(dict[str, object], value):
        if not _ENV_NAME.fullmatch(name) or name in TIER1_ENV_KEYS:
            raise ConfigError(f"[setup] env: {name!r} is not a settable variable name")
    return tuple(
        (name, _env_value(item, f"[setup] env.{name}"))
        for name, item in cast(dict[str, object], value).items()
    )


def _setup(data: Mapping[str, object]) -> SetupConfig:
    table = _sub_table(data, "setup", _SETUP_KEYS, _SETUP_OPTIONAL_KEYS)
    install_commands = _list(table["install_commands"], "install_commands", _command)
    cache_dirs = _list(table.get("cache_dirs", []), "cache_dirs", _cache_dir)
    if len(set(cache_dirs)) != len(cache_dirs):
        raise ConfigError("cache_dirs must not repeat a directory")
    if cache_dirs and not install_commands:
        raise ConfigError("cache_dirs requires install_commands to fill them")
    return SetupConfig(
        deps_cache_dir=_absolute_path(table["deps_cache_dir"], "deps_cache_dir"),
        lockfiles=_list(table["lockfiles"], "lockfiles", _relative_path),
        install_commands=install_commands,
        cache_dirs=cache_dirs,
        env=_env(table.get("env", {})),
    )


def _verification(data: Mapping[str, object]) -> VerificationConfig:
    table = _sub_table(data, "verification", _VERIFICATION_KEYS, _VERIFICATION_OPTIONAL_KEYS)
    tier1_commands = _list(table["tier1_commands"], "tier1_commands", _command)
    if not tier1_commands:
        raise ConfigError("tier1_commands must list at least one command")
    return VerificationConfig(
        tier1_commands=tier1_commands,
        protected_paths=_list(table["protected_paths"], "protected_paths", _relative_path),
        protected_existing_paths=_list(
            table["protected_existing_paths"], "protected_existing_paths", _relative_path
        ),
        protected_package_json_keys=_list(
            table["protected_package_json_keys"], "protected_package_json_keys", _string
        ),
        sandbox_allow=_list(table["sandbox_allow"], "sandbox_allow", _sandbox_allow),
        format_commands=_list(table.get("format_commands", []), "format_commands", _command),
    )


def load_holdout_set(hstack_home: Path, repo_id: str, name: str) -> HoldoutSet:
    root = hstack_home / "holdouts" / repo_id / name
    try:
        return _holdout_set(root, name)
    except ConfigError as exc:
        raise ConfigError(f"holdout set {name!r} at {root}: {exc}") from exc
    except OSError as exc:
        reason = exc.strerror or exc
        raise ConfigError(f"holdout set {name!r} at {root}: cannot read: {reason}") from exc


def _holdout_set(root: Path, name: str) -> HoldoutSet:
    home = Path.home().resolve()
    if not root.resolve().is_relative_to(home):
        raise ConfigError(f"must live under the home directory {home}, which Tier 1 denies")
    if root.resolve() != root:
        raise ConfigError("must be a real directory path with no symlink in it")
    entries = {entry.name for entry in root.iterdir()}
    required = {_HOLDOUT_FILES, _HOLDOUT_MANIFEST}
    references = [
        "reference" if number == 1 else f"reference-{number}"
        for number in range(1, len(entries - required) + 1)
    ]
    if entries != required | {f"{reference}.patch" for reference in references}:
        raise ConfigError(
            f"must hold exactly {_HOLDOUT_MANIFEST} and {_HOLDOUT_FILES}/, and beside them only "
            "reference.patch, reference-2.patch and so on, with no gap in the numbers"
        )
    manifest = _regular_bytes(root / _HOLDOUT_MANIFEST)
    try:
        raw = tomllib.loads(manifest.decode("utf-8"))
    except (UnicodeDecodeError, tomllib.TOMLDecodeError) as exc:
        raise ConfigError(f"invalid {_HOLDOUT_MANIFEST}: {exc}") from exc
    data = _table(raw, _HOLDOUT_KEYS, _HOLDOUT_MANIFEST)
    paths = _list(data["files"], "files", _relative_path)
    commands = _list(data["commands"], "commands", _command)
    if not paths or not commands:
        raise ConfigError("files and commands must each list at least one entry")
    folded = [PurePosixPath(path.casefold()) for path in paths]
    parents = {parent for path in folded for parent in path.parents}
    spelled = {parent for path in paths for parent in PurePosixPath(path).parents}
    if (
        len(set(folded)) != len(folded)
        or parents & set(folded)
        or len(spelled) != len({PurePosixPath(str(parent).casefold()) for parent in spelled})
        or any(".git" in path.parts for path in folded)
    ):
        raise ConfigError("files overlap each other or reach into .git/")
    files_root = root / _HOLDOUT_FILES
    found: dict[str, bytes] = {}
    for folder, dirs, names in os.walk(files_root, onerror=_raise):
        if any((Path(folder) / entry).is_symlink() for entry in dirs) or Path(folder).is_symlink():
            raise ConfigError(f"{_HOLDOUT_FILES}/ must not hold a symlink")
        for entry in names:
            path = Path(folder) / entry
            found[path.relative_to(files_root).as_posix()] = _regular_bytes(path)
    if set(found) != set(paths):
        raise ConfigError(
            f"{_HOLDOUT_FILES}/ holds {len(found)} file(s); it must hold exactly the "
            f"{len(paths)} the manifest names"
        )
    patches = tuple((name, _regular_bytes(root / f"{name}.patch")) for name in references)
    hashed = [*((rel, found[rel]) for rel in sorted(paths)), *patches]
    digest = hashlib.sha256()
    for part in (manifest, *(item for label, data in hashed for item in (label.encode(), data))):
        digest.update(len(part).to_bytes(8, "big") + part)
    return HoldoutSet(
        name=name,
        sha256=digest.hexdigest(),
        files=tuple((rel, found[rel]) for rel in paths),
        commands=commands,
        references=patches,
    )


def _regular_bytes(path: Path) -> bytes:
    if not stat.S_ISREG(path.lstat().st_mode):
        raise ConfigError("holds an entry that is not a regular file")
    return path.read_bytes()


def _raise(exc: OSError) -> None:
    raise exc


def _trusted_authors(data: Mapping[str, object], forge_account: str) -> tuple[str, ...]:
    if "intake" not in data:
        return (forge_account,)
    table = _sub_table(data, "intake", _INTAKE_KEYS)
    return _list(table["trusted_authors"], "trusted_authors", _github_login)


def load_repo_config(path: Path, hstack_home: Path | None = None) -> RepoConfig:
    try:
        with path.open("rb") as handle:
            raw = tomllib.load(handle)
    except OSError as exc:
        raise ConfigError(f"{path}: cannot read repo config: {exc}") from exc
    except tomllib.TOMLDecodeError as exc:
        raise ConfigError(f"{path}: invalid TOML: {exc}") from exc
    try:
        data = _table(raw, _TOP_KEYS, "repo config", optional=_OPTIONAL_TOP_KEYS)
        forge_account = _token(data["forge_account"], "forge_account")
        repo_path = _absolute_path(data["repo_path"], "repo_path")
        return RepoConfig(
            repo_id=_slug(data["repo_id"], "repo_id"),
            repo_path=repo_path,
            default_base_branch=_token(data["default_base_branch"], "default_base_branch"),
            forge_account=forge_account,
            toolchain_path=_absolute_path(data["toolchain_path"], "toolchain_path"),
            drivers=_drivers(data, repo_path, hstack_home or default_hstack_home()),
            budgets=_budgets(data),
            setup=_setup(data),
            verification=_verification(data),
            trusted_authors=_trusted_authors(data, forge_account),
        )
    except ConfigError as exc:
        raise ConfigError(f"{path}: {exc}") from exc


def resolve_repo_config(repo_id: str, hstack_home: Path | None = None) -> RepoConfig:
    if not SLUG.fullmatch(repo_id):
        raise ConfigError(f"repo id must be a lowercase slug, got {repo_id!r}")
    home = hstack_home or default_hstack_home()
    path = home / "repos" / f"{repo_id}.toml"
    config = load_repo_config(path, home)
    if config.repo_id != repo_id:
        raise ConfigError(f"{path}: repo_id {config.repo_id!r} does not match file name")
    return config


def _scan(text: str, pos: int, stops: str, where: str) -> tuple[str, int]:
    quote = text[pos : pos + 1]
    if quote and quote in _QUOTES:
        chars: list[str] = []
        pos += 1
        while pos < len(text):
            char = text[pos]
            if char == quote and quote == "'" and text[pos + 1 : pos + 2] == "'":
                chars.append("'")
                pos += 2
            elif char == quote:
                return "".join(chars), pos + 1
            elif char == "\\" and quote == '"':
                escaped = _ESCAPES.get(text[pos + 1 : pos + 2])
                if escaped is None:
                    raise ConfigError(f"{where}: unsupported escape {text[pos : pos + 2]!r}")
                chars.append(escaped)
                pos += 2
            else:
                chars.append(char)
                pos += 1
        raise ConfigError(f"{where}: unbalanced quotes")
    end = pos
    while end < len(text) and text[end] not in stops:
        end += 1
    value = text[pos:end].strip()
    if value and value[-1] in _QUOTES:
        raise ConfigError(f"{where}: unbalanced quotes")
    return value, end


def _skip_spaces(text: str, pos: int) -> int:
    while pos < len(text) and text[pos] in " \t":
        pos += 1
    return pos


def _value(text: str, stops: str, where: str) -> str:
    value, end = _scan(text, 0, stops, where)
    if _skip_spaces(text, end) != len(text):
        raise ConfigError(f"{where}: unexpected text after the closing quote or list item")
    if not value.strip():
        raise ConfigError(f"{where} must not be empty")
    return value


def _inline_list(text: str, where: str) -> list[str]:
    items: list[str] = []
    pos = _skip_spaces(text, 1)
    closed = text[pos : pos + 1] == "]"
    if closed:
        pos += 1
    while not closed:
        item, pos = _scan(text, pos, _LIST_STOPS, where)
        if not item.strip():
            raise ConfigError(f"{where}: empty list item")
        items.append(item)
        pos = _skip_spaces(text, pos)
        separator = text[pos : pos + 1]
        if separator not in (",", "]"):
            raise ConfigError(f"{where}: malformed list near {text[pos:]!r}")
        closed = separator == "]"
        pos = _skip_spaces(text, pos + 1)
    if pos != len(text):
        raise ConfigError(f"{where}: unexpected text after the closing ']'")
    return items


def _frontmatter(lines: list[str], where: str) -> tuple[dict[str, str], dict[str, list[str]]]:
    scalars: dict[str, str] = {}
    lists: dict[str, list[str]] = {}
    block: list[str] | None = None
    for number, line in enumerate(lines, 2):
        at = f"{where}:{number}"
        if "\x00" in line:
            raise ConfigError(f"{at}: NUL byte in frontmatter")
        item = _SPEC_ITEM_LINE.fullmatch(line)
        if item and block is not None:
            block.append(_value(item.group(1), _LIST_STOPS, at))
            continue
        if not line.strip():
            continue
        match = _SPEC_KEY_LINE.fullmatch(line)
        if not match:
            raise ConfigError(f"{at}: unsupported frontmatter line {line!r}")
        key, value = match.group(1), (match.group(2) or "").strip()
        if key not in _SPEC_KEYS:
            raise ConfigError(f"{at}: unknown frontmatter key {key!r}")
        if key in scalars or key in lists:
            raise ConfigError(f"{at}: duplicate frontmatter key {key!r}")
        block = None
        if key in _SPEC_LIST_KEYS:
            if not value:
                block = lists[key] = []
            elif value.startswith("["):
                lists[key] = _inline_list(value, at)
            else:
                raise ConfigError(f"{at}: {key} must be a list")
        elif not value:
            raise ConfigError(f"{at}: {key} must not be empty")
        else:
            scalars[key] = _value(value, "", at)
    return scalars, lists


def parse_work_item_spec_bytes(
    raw: bytes, path: Path, default_base_branch: str | None = None
) -> WorkItemSpec:
    return _build_spec(path, *_parse_spec_bytes(raw, path), default_base_branch)


def load_work_item_spec(path: Path, default_base_branch: str | None = None) -> WorkItemSpec:
    return parse_work_item_spec_bytes(_read_spec_bytes(path), path, default_base_branch)


def load_spec_and_repo(
    spec_path: Path, hstack_home: Path | None = None
) -> tuple[WorkItemSpec, RepoConfig]:
    raw, scalars, lists, body = _parse_spec_bytes(_read_spec_bytes(spec_path), spec_path)
    repo = resolve_repo_config(_slug(scalars["repo"], f"{spec_path}: repo"), hstack_home)
    return _build_spec(spec_path, raw, scalars, lists, body, repo.default_base_branch), repo


def _read_spec_bytes(path: Path) -> bytes:
    try:
        return path.read_bytes()
    except OSError as exc:
        raise ConfigError(f"{path}: cannot read spec: {exc}") from exc


def _parse_spec_bytes(
    raw: bytes, path: Path
) -> tuple[bytes, dict[str, str], dict[str, list[str]], str]:
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise ConfigError(f"{path}: spec is not UTF-8: {exc}") from exc
    lines = text.splitlines(keepends=True)
    if not lines or lines[0].rstrip("\r\n") != _FENCE:
        raise ConfigError(f"{path}: spec must start with a '---' frontmatter line")
    closing = next(
        (index for index, line in enumerate(lines[1:], 1) if line.rstrip("\r\n") == _FENCE),
        None,
    )
    if closing is None:
        raise ConfigError(f"{path}: frontmatter is not closed with '---'")
    scalars, lists = _frontmatter([line.rstrip("\r\n") for line in lines[1:closing]], str(path))
    missing = _SPEC_REQUIRED - scalars.keys()
    if missing:
        raise ConfigError(f"{path}: missing frontmatter key(s) {', '.join(sorted(missing))}")
    body = "".join(lines[closing + 1 :])
    if not body.strip():
        raise ConfigError(f"{path}: spec body is empty")
    return raw, scalars, lists, body


def _spec_command(value: str, where: str) -> tuple[str, ...]:
    try:
        parts = shlex.split(value)
    except ValueError as exc:
        raise ConfigError(f"{where}: invalid command {value!r}: {exc}") from exc
    if not parts:
        raise ConfigError(f"{where} must be a non-empty command")
    return tuple(_string(part, where) for part in parts)


def _source(value: str | None, where: str) -> str | None:
    if value is None:
        return None
    try:
        github_issue_reference(value)
    except ValueError as exc:
        raise ConfigError(f"{where}: {exc}") from exc
    return value


def _build_spec(
    path: Path,
    raw: bytes,
    scalars: dict[str, str],
    lists: dict[str, list[str]],
    body: str,
    default_base_branch: str | None,
) -> WorkItemSpec:
    base_branch = scalars.get("base_branch", default_base_branch)
    if base_branch is None:
        raise ConfigError(f"{path}: base_branch is missing and no default was given")
    return WorkItemSpec(
        work_item_id=_slug(scalars["id"], f"{path}: id"),
        repo_id=_slug(scalars["repo"], f"{path}: repo"),
        title=scalars["title"],
        base_branch=_token(base_branch, f"{path}: base_branch"),
        allowed_protected_paths=tuple(
            _relative_path(item, f"{path}: allowed_protected_paths")
            for item in lists.get("allowed_protected_paths", [])
        ),
        body=body,
        spec_path=path,
        spec_sha256=hashlib.sha256(raw).hexdigest(),
        source=_source(scalars.get("source"), f"{path}: source"),
        allowed_failing_base_commands=tuple(
            dict.fromkeys(
                _spec_command(item, f"{path}: allowed_failing_base_commands")
                for item in lists.get("allowed_failing_base_commands", [])
            )
        ),
        holdouts=_holdouts(lists.get("holdouts", []), f"{path}: holdouts"),
    )


def _holdouts(items: list[str], where: str) -> tuple[str, ...]:
    names = tuple(_slug(item, where) for item in items)
    if len(set(names)) != len(names):
        raise ConfigError(f"{where} names a duplicate set")
    return names
