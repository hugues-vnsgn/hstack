import hashlib
import json
import re
from pathlib import Path

import pytest

from factory.config import (
    ConfigError,
    default_hstack_home,
    load_repo_config,
    load_spec_and_repo,
    load_work_item_spec,
    resolve_repo_config,
)

RFC_REPO_TOML = """\
repo_id = "jev-ios-bridge"
repo_path = "/Users/hugues_mini/Codes/AgentTools/jev-ios-bridge"
default_base_branch = "main"          # Owner to confirm: main vs. active release branch
forge_account = "hugues-vnsgn"        # CP injects GH_TOKEN from `gh auth token --user <account>`
toolchain_path = "/opt/homebrew/bin"  # Prepended to PATH in env allowlist

[drivers]
builder_driver = "claude"
builder_model = "claude-opus-5-5"
builder_effort = "high"
verifier_driver = "agy"
verifier_model = "gemini-4-neon"
verifier_effort = "high"

[budgets]
max_fix_rounds = 2
max_builder_turns = 30
max_builder_budget_usd = 5.00
max_worker_timeout_s = 600

[setup]
# Runs ONLY on base_sha; head_sha lockfile changes always fail DIFF_GATE
deps_cache_dir = "/Users/hugues_mini/.hstack/deps-cache/jev-ios-bridge"
lockfiles = [
  "package-lock.json",
  ".scratch/appium-mcp-migration/candidate-stack/package-lock.json",
  "stack/package-lock.json",
]
install_commands = [
  ["npm", "ci", "--prefer-offline"],
  ["npm", "ci", "--prefer-offline", "--prefix", ".scratch/appium-mcp-migration/candidate-stack"],
  ["npm", "ci", "--prefer-offline", "--prefix", "stack"],
]

[verification]
tier1_commands = [
  ["npm", "run", "typecheck"],
  ["npm", "test"],
]
protected_paths = [
  "package-lock.json",
  ".scratch/appium-mcp-migration/candidate-stack/package-lock.json",
  "stack/package-lock.json",
  ".gitattributes",
  "tsconfig.json",
  "tsconfig.build.json",
  ".github/**",
  "scripts/**",
]
protected_existing_paths = ["tests/**"]
protected_package_json_keys = ["scripts"]
sandbox_allow = ["localhost", "tmpdir_unix_sockets", "private_tmp_write", "bin_ps_no_sandbox"]
"""

RFC_SPEC = """\
---
id: wi-001-example-fix
repo: jev-ios-bridge
title: Fix edge case in CLI argument parser
base_branch: main
allowed_protected_paths: []
---

## Problem
Observed bug and reproduction steps.

## Acceptance Criteria
- [ ] Parser rejects malformed flag values with exit code 2.
- [ ] New unit test in `tests/` covers the failing case.
"""


def write(tmp_path: Path, text: str, name: str = "jev-ios-bridge.toml") -> Path:
    path = tmp_path / name
    path.write_text(text, encoding="utf-8")
    return path


def _assignment(key: str) -> str:
    return rf"^{re.escape(key)} = (?:\[\n(?: .*\n)*\]|.*)$"


def replace_line(text: str, key: str, line: str) -> str:
    updated, count = re.subn(_assignment(key), lambda _: line, text, count=1, flags=re.M)
    assert count == 1, key
    return updated


def drop_line(text: str, key: str) -> str:
    updated, count = re.subn(_assignment(key) + r"\n", "", text, count=1, flags=re.M)
    assert count == 1, key
    return updated


def test_loads_the_rfc_repo_config(tmp_path: Path) -> None:
    config = load_repo_config(write(tmp_path, RFC_REPO_TOML))
    assert config.repo_id == "jev-ios-bridge"
    assert config.repo_path == Path("/Users/hugues_mini/Codes/AgentTools/jev-ios-bridge")
    assert config.default_base_branch == "main"
    assert config.forge_account == "hugues-vnsgn"
    assert config.toolchain_path == Path("/opt/homebrew/bin")
    assert config.drivers.builder_driver == "claude"
    assert config.drivers.builder_model == "claude-opus-5-5"
    assert config.drivers.builder_effort == "high"
    assert config.drivers.verifier_driver == "agy"
    assert config.drivers.verifier_model == "gemini-4-neon"
    assert config.drivers.verifier_effort == "high"
    assert config.drivers.builder_vendor == "anthropic"
    assert config.drivers.verifier_vendor == "google"
    assert config.budgets.max_fix_rounds == 2
    assert config.budgets.max_builder_turns == 30
    assert config.budgets.max_builder_budget_usd == 5.0
    assert isinstance(config.budgets.max_builder_budget_usd, float)
    assert config.budgets.max_worker_timeout_s == 600
    assert config.setup.deps_cache_dir == Path(
        "/Users/hugues_mini/.hstack/deps-cache/jev-ios-bridge"
    )
    assert config.setup.lockfiles == (
        "package-lock.json",
        ".scratch/appium-mcp-migration/candidate-stack/package-lock.json",
        "stack/package-lock.json",
    )
    assert config.setup.install_commands == (
        ("npm", "ci", "--prefer-offline"),
        (
            "npm",
            "ci",
            "--prefer-offline",
            "--prefix",
            ".scratch/appium-mcp-migration/candidate-stack",
        ),
        ("npm", "ci", "--prefer-offline", "--prefix", "stack"),
    )
    assert config.verification.tier1_commands == (("npm", "run", "typecheck"), ("npm", "test"))
    assert config.verification.protected_paths[-2:] == (".github/**", "scripts/**")
    assert len(config.verification.protected_paths) == 8
    assert config.verification.protected_existing_paths == ("tests/**",)
    assert config.verification.protected_package_json_keys == ("scripts",)
    assert config.verification.sandbox_allow == (
        "localhost",
        "tmpdir_unix_sockets",
        "private_tmp_write",
        "bin_ps_no_sandbox",
    )
    assert config.trusted_authors == ("hugues-vnsgn",)
    assert (config.setup.cache_dirs, config.setup.env) == ((), ())


GRADLE_SETUP = """cache_dirs = [".gradle", ".m2"]

[setup.env]
GRADLE_USER_HOME = "{home}/.gradle"
JAVA_TOOL_OPTIONS = "-Duser.home={home} -Djava.io.tmpdir={tmp} -XX:-UsePerfData"
LIB_PATH = "{tmp}/lib:{home}/.m2/lib"
"""


def _with_setup(extra: str) -> str:
    text = RFC_REPO_TOML.replace("\n[verification]\n", f"{extra}\n[verification]\n", 1)
    assert text != RFC_REPO_TOML
    return text


def test_loads_setup_cache_dirs_and_env_templates(tmp_path: Path) -> None:
    config = load_repo_config(write(tmp_path, _with_setup(GRADLE_SETUP)))
    assert config.setup.cache_dirs == (".gradle", ".m2")
    assert config.setup.env == (
        ("GRADLE_USER_HOME", "{home}/.gradle"),
        ("JAVA_TOOL_OPTIONS", "-Duser.home={home} -Djava.io.tmpdir={tmp} -XX:-UsePerfData"),
        ("LIB_PATH", "{tmp}/lib:{home}/.m2/lib"),
    )


def test_env_paths_may_follow_any_delimiter(tmp_path: Path) -> None:
    value = "{home},{tmp};{home}/a {tmp}/b:{home}=x"
    text = _with_setup(f'\n[setup.env]\nX = "{value}"\n')
    assert load_repo_config(write(tmp_path, text)).setup.env == (("X", value),)


@pytest.mark.parametrize(
    "line",
    [
        'PATH = "{tmp}/bin"',
        'HOME = "{home}"',
        'TMPDIR = "{tmp}"',
        'CI = "0"',
        '"BAD-NAME" = "x"',
        '"1X" = "x"',
        'X = "/Users/someone/.gradle"',
        'X = "-Duser.home=/Users/someone"',
        'X = "{tmp}:/etc"',
        'X = "{home}/../.."',
        'X = "{home}/a/../../b"',
        'X = "{home}x"',
        'X = "x{home}"',
        'X = "{home}{tmp}"',
        'X = "-Da{tmp}/b"',
        'X = "{tmp}/"',
        'X = "{homes}/x"',
        'X = "{HOME}"',
        'X = "{cache}/x"',
        'X = "{home"',
        'X = "~/.gradle"',
        'X = "$HOME/.gradle"',
        'X = "`id`"',
        'X = "-Dx=.."',
        'X = "a\\nb"',
        'X = "a\\\\b"',
        'X = ""',
        "X = 1",
    ],
)
def test_rejects_unsafe_env_templates(tmp_path: Path, line: str) -> None:
    with pytest.raises(ConfigError, match="env"):
        load_repo_config(write(tmp_path, _with_setup(f"\n[setup.env]\n{line}\n")))


@pytest.mark.parametrize(
    "line",
    [
        'cache_dirs = ["../.gradle"]',
        'cache_dirs = ["/abs"]',
        'cache_dirs = [".gradle/caches"]',
        'cache_dirs = ["."]',
        'cache_dirs = [".gradle", ".gradle"]',
        'cache_dirs = ".gradle"',
        'env = "GRADLE_USER_HOME={home}"',
    ],
)
def test_rejects_bad_cache_dirs_and_env_shapes(tmp_path: Path, line: str) -> None:
    with pytest.raises(ConfigError):
        load_repo_config(write(tmp_path, _with_setup(line)))


def test_format_commands_are_optional(tmp_path: Path) -> None:
    assert load_repo_config(write(tmp_path, RFC_REPO_TOML)).verification.format_commands == ()
    text = f'{RFC_REPO_TOML}format_commands = [["cargo", "fmt", "--all"]]\n'
    config = load_repo_config(write(tmp_path, text))
    assert config.verification.format_commands == (("cargo", "fmt", "--all"),)


@pytest.mark.parametrize("value", ['"cargo fmt"', '["cargo fmt"]', "[[]]", '[["cargo", 1]]'])
def test_rejects_bad_format_commands(tmp_path: Path, value: str) -> None:
    with pytest.raises(ConfigError, match="format_commands"):
        load_repo_config(write(tmp_path, f"{RFC_REPO_TOML}format_commands = {value}\n"))


def test_cache_dirs_need_install_commands(tmp_path: Path) -> None:
    text = replace_line(_with_setup(GRADLE_SETUP), "install_commands", "install_commands = []")
    with pytest.raises(ConfigError, match="cache_dirs requires install_commands"):
        load_repo_config(write(tmp_path, text))


def test_intake_table_overrides_trusted_authors_and_validates_entries(tmp_path: Path) -> None:
    explicit = RFC_REPO_TOML + '\n[intake]\ntrusted_authors = ["hugues-vnsgn", "Alice-Dev"]\n'
    cfg = load_repo_config(write(tmp_path, explicit))
    assert cfg.trusted_authors == ("hugues-vnsgn", "Alice-Dev")

    empty = RFC_REPO_TOML + "\n[intake]\ntrusted_authors = []\n"
    assert load_repo_config(write(tmp_path, empty)).trusted_authors == ()

    for text, pattern in (
        (f"intake = []\n{RFC_REPO_TOML}", r"\[intake\] must be a table"),
        (RFC_REPO_TOML + "\n[intake]\n", r"\[intake\]: missing key.*trusted_authors"),
        (
            RFC_REPO_TOML + '\n[intake]\ntrusted_authors = ["octo"]\nlabels = ["ready"]\n',
            r"\[intake\]: unknown",
        ),
        (RFC_REPO_TOML + '\n[intake]\ntrusted_authors = "octo"\n', "must be a list"),
        (RFC_REPO_TOML + '\n[intake]\ntrusted_authors = ["-octo"]\n', "GitHub login"),
        (RFC_REPO_TOML + '\n[intake]\ntrusted_authors = ["octo cat"]\n', "GitHub login"),
        (RFC_REPO_TOML + '\n[intake]\ntrusted_authors = [""]\n', "non-empty string"),
        (RFC_REPO_TOML + "\n[intake]\ntrusted_authors = [42]\n", "non-empty string"),
        (RFC_REPO_TOML + f'\n[intake]\ntrusted_authors = ["{"a" * 40}"]\n', "GitHub login"),
    ):
        with pytest.raises(ConfigError, match=pattern):
            load_repo_config(write(tmp_path, text))


def test_budget_accepts_integer_usd(tmp_path: Path) -> None:
    text = replace_line(RFC_REPO_TOML, "max_builder_budget_usd", "max_builder_budget_usd = 5")
    assert load_repo_config(write(tmp_path, text)).budgets.max_builder_budget_usd == 5.0


def test_expands_home_in_paths(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("HOME", str(tmp_path / "home"))
    text = replace_line(RFC_REPO_TOML, "repo_path", 'repo_path = "~/Codes/jev"')
    text = replace_line(text, "toolchain_path", 'toolchain_path = "~/bin"')
    text = replace_line(text, "deps_cache_dir", 'deps_cache_dir = "~/.hstack/deps"')
    config = load_repo_config(write(tmp_path, text))
    assert config.repo_path == tmp_path / "home" / "Codes/jev"
    assert config.toolchain_path == tmp_path / "home" / "bin"
    assert config.setup.deps_cache_dir == tmp_path / "home" / ".hstack/deps"


@pytest.mark.parametrize(
    ("table", "extra"),
    [
        (None, "auto_merge = true"),
        (None, "anti_ouroboros = true"),
        (None, "skills = []"),
        ("drivers", "auto_merge = true"),
        ("drivers", 'fallback_verifier_driver = "claude"'),
        ("budgets", "max_verifier_turns = 5"),
        ("setup", "max_parallel = 2"),
        ("verification", "tier2_commands = []"),
    ],
)
def test_rejects_unknown_keys(tmp_path: Path, table: str | None, extra: str) -> None:
    if table is None:
        text = f"{extra}\n{RFC_REPO_TOML}"
        where = "repo config"
    else:
        text = RFC_REPO_TOML.replace(f"[{table}]\n", f"[{table}]\n{extra}\n", 1)
        where = f"[{table}]"
    assert text != RFC_REPO_TOML
    with pytest.raises(ConfigError, match=re.escape(where) + ": unknown key"):
        load_repo_config(write(tmp_path, text))


def test_rejects_unknown_table(tmp_path: Path) -> None:
    with pytest.raises(ConfigError, match="unknown key"):
        load_repo_config(write(tmp_path, RFC_REPO_TOML + "\n[anti_ouroboros]\nenabled = true\n"))


@pytest.mark.parametrize(
    "key",
    [
        "repo_id",
        "repo_path",
        "default_base_branch",
        "forge_account",
        "toolchain_path",
        "builder_driver",
        "builder_model",
        "builder_effort",
        "verifier_driver",
        "verifier_model",
        "verifier_effort",
        "max_fix_rounds",
        "max_builder_turns",
        "max_builder_budget_usd",
        "max_worker_timeout_s",
        "deps_cache_dir",
        "lockfiles",
        "install_commands",
        "tier1_commands",
        "protected_paths",
        "protected_existing_paths",
        "protected_package_json_keys",
        "sandbox_allow",
    ],
)
def test_rejects_missing_key(tmp_path: Path, key: str) -> None:
    with pytest.raises(ConfigError, match=f"missing key.*{key}"):
        load_repo_config(write(tmp_path, drop_line(RFC_REPO_TOML, key)))


def without_table(table: str) -> str:
    text, count = re.subn(rf"^\[{table}\]\n(?:.+\n)*", "", RFC_REPO_TOML, count=1, flags=re.M)
    assert count == 1, table
    return text


@pytest.mark.parametrize("table", ["drivers", "budgets", "setup", "verification"])
def test_rejects_missing_table(tmp_path: Path, table: str) -> None:
    with pytest.raises(ConfigError, match=f"missing key.*{table}"):
        load_repo_config(write(tmp_path, without_table(table)))


@pytest.mark.parametrize("table", ["drivers", "budgets", "setup", "verification"])
def test_rejects_non_table_section(tmp_path: Path, table: str) -> None:
    text = f'{table} = "claude"\n{without_table(table)}'
    with pytest.raises(ConfigError, match=rf"\[{table}\] must be a table"):
        load_repo_config(write(tmp_path, text))


@pytest.mark.parametrize(
    ("key", "line"),
    [
        ("max_fix_rounds", "max_fix_rounds = true"),
        ("max_builder_turns", "max_builder_turns = false"),
        ("max_builder_budget_usd", "max_builder_budget_usd = true"),
        ("max_worker_timeout_s", "max_worker_timeout_s = true"),
        ("max_fix_rounds", "max_fix_rounds = 2.0"),
        ("max_worker_timeout_s", 'max_worker_timeout_s = "600"'),
        ("max_builder_budget_usd", "max_builder_budget_usd = inf"),
        ("max_builder_budget_usd", "max_builder_budget_usd = nan"),
        ("max_fix_rounds", "max_fix_rounds = -1"),
        ("max_builder_turns", "max_builder_turns = 0"),
        ("max_builder_budget_usd", "max_builder_budget_usd = 0.0"),
    ],
)
def test_rejects_bad_budget_values(tmp_path: Path, key: str, line: str) -> None:
    with pytest.raises(ConfigError):
        load_repo_config(write(tmp_path, replace_line(RFC_REPO_TOML, key, line)))


@pytest.mark.parametrize(
    ("key", "line"),
    [
        ("sandbox_allow", 'sandbox_allow = ["localhost", "network_all"]'),
        ("sandbox_allow", 'sandbox_allow = ["Localhost"]'),
        ("sandbox_allow", 'sandbox_allow = "localhost"'),
        ("tier1_commands", "tier1_commands = []"),
        ("install_commands", 'install_commands = [[]]'),
        ("tier1_commands", 'tier1_commands = [["npm", ""]]'),
        ("tier1_commands", 'tier1_commands = ["npm test"]'),
        ("protected_paths", 'protected_paths = ["../outside"]'),
        ("protected_paths", 'protected_paths = ["."]'),
        ("protected_paths", 'protected_paths = ["./"]'),
        ("protected_paths", 'protected_paths = ["./scripts/**"]'),
        ("protected_paths", 'protected_paths = ["scripts//x"]'),
        ("protected_paths", 'protected_paths = ["scripts/"]'),
        ("protected_paths", 'protected_paths = ["package-lock.json "]'),
        ("lockfiles", 'lockfiles = [" package-lock.json"]'),
        ("lockfiles", 'lockfiles = ["package-lock.json\\u0000"]'),
        ("lockfiles", 'lockfiles = ["./package-lock.json"]'),
        ("protected_existing_paths", 'protected_existing_paths = ["tests/./a"]'),
        ("repo_path", 'repo_path = "/Users/x\\u0000/repo"'),
        ("forge_account", 'forge_account = "-hugues"'),
        ("forge_account", 'forge_account = "--hostname=evil"'),
        ("forge_account", 'forge_account = "hugues vnsgn"'),
        ("forge_account", 'forge_account = "hugues\\n"'),
        ("default_base_branch", 'default_base_branch = "-main"'),
        ("default_base_branch", 'default_base_branch = "--upload-pack=x"'),
        ("default_base_branch", 'default_base_branch = "main dev"'),
        ("default_base_branch", 'default_base_branch = "main\\t"'),
        ("builder_model", 'builder_model = "claude-   "'),
        ("verifier_model", 'verifier_model = "gemini-4-neon "'),
        ("protected_paths", 'protected_paths = ["/etc/passwd"]'),
        ("protected_package_json_keys", 'protected_package_json_keys = [""]'),
        ("lockfiles", 'lockfiles = "package-lock.json"'),
        ("repo_id", 'repo_id = "../evil"'),
        ("repo_id", 'repo_id = ""'),
        ("repo_path", 'repo_path = "relative/repo"'),
        ("toolchain_path", 'toolchain_path = ""'),
        ("deps_cache_dir", 'deps_cache_dir = "cache"'),
        ("default_base_branch", 'default_base_branch = "   "'),
        ("forge_account", "forge_account = 7"),
        ("builder_driver", 'builder_driver = "codex"'),
        ("builder_effort", 'builder_effort = "max"'),
        ("verifier_effort", 'verifier_effort = "HIGH"'),
    ],
)
def test_rejects_bad_values(tmp_path: Path, key: str, line: str) -> None:
    with pytest.raises(ConfigError):
        load_repo_config(write(tmp_path, replace_line(RFC_REPO_TOML, key, line)))


@pytest.mark.parametrize(
    "commands",
    [
        '[["npm", "ci"], []]',
        '[["npm", "ci"], [""]]',
        '[["npm", "ci"], "npm ci"]',
        '[["npm", 1]]',
    ],
)
def test_rejects_bad_install_command_element(tmp_path: Path, commands: str) -> None:
    text = replace_line(RFC_REPO_TOML, "install_commands", f"install_commands = {commands}")
    with pytest.raises(ConfigError, match="install_commands"):
        load_repo_config(write(tmp_path, text))


@pytest.mark.parametrize(
    ("builder", "verifier"),
    [
        (("claude", "claude-opus-5-5"), ("claude", "claude-sonnet-5-5")),
        (("agy", "gemini-4-neon"), ("agy", "gemini-4-carbon")),
        (("agy", "claude-opus-5-5"), ("agy", "claude-sonnet-5-5")),
        (("claude", "gemini-4-neon"), ("agy", "gemini-4-carbon")),
        (("claude", "claude-opus-5-5"), ("agy", "claude-sonnet-5-5")),
        (("claude", "gpt-6"), ("agy", "gemini-4-neon")),
    ],
)
def test_rejects_invalid_driver_pairing(
    tmp_path: Path, builder: tuple[str, str], verifier: tuple[str, str]
) -> None:
    text = replace_line(RFC_REPO_TOML, "builder_driver", f'builder_driver = "{builder[0]}"')
    text = replace_line(text, "builder_model", f'builder_model = "{builder[1]}"')
    text = replace_line(text, "verifier_driver", f'verifier_driver = "{verifier[0]}"')
    text = replace_line(text, "verifier_model", f'verifier_model = "{verifier[1]}"')
    with pytest.raises(ConfigError, match=r"\[drivers\]"):
        load_repo_config(write(tmp_path, text))


def test_accepts_cross_vendor_agy_builder_and_verifier_pairing(tmp_path: Path) -> None:
    text = replace_line(RFC_REPO_TOML, "builder_driver", 'builder_driver = "agy"')
    config = load_repo_config(write(tmp_path, text))
    assert (config.drivers.builder_driver, config.drivers.builder_vendor) == ("agy", "anthropic")
    assert (config.drivers.verifier_driver, config.drivers.verifier_vendor) == ("agy", "google")


def claude_only_toml(opt_in: str = "") -> str:
    text = replace_line(RFC_REPO_TOML, "verifier_driver", 'verifier_driver = "claude"')
    return replace_line(text, "verifier_model", f'verifier_model = "claude-opus-5-6"\n{opt_in}')


def test_a_same_vendor_verifier_needs_the_opt_in_key(tmp_path: Path) -> None:
    path = write(tmp_path, claude_only_toml())
    with pytest.raises(ConfigError) as refused:
        load_repo_config(path)
    assert str(refused.value) == (
        f"{path}: [drivers]: builder and verifier share vendor 'anthropic'; verification must be "
        "cross-vendor unless allow_same_vendor_verifier = true, which makes a verifier PASS "
        "advice only"
    )
    text = claude_only_toml("allow_same_vendor_verifier = false")
    with pytest.raises(ConfigError, match="share vendor"):
        load_repo_config(write(tmp_path, text))
    text = claude_only_toml("allow_same_vendor_verifier = true")
    config = load_repo_config(write(tmp_path, text))
    assert config.drivers.allow_same_vendor_verifier is True
    assert config.drivers.review == "same-vendor"


@pytest.mark.parametrize("value", ['"true"', "1"])
def test_the_opt_in_key_must_be_a_boolean(tmp_path: Path, value: str) -> None:
    text = claude_only_toml(f"allow_same_vendor_verifier = {value}")
    with pytest.raises(ConfigError, match="allow_same_vendor_verifier must be true or false"):
        load_repo_config(write(tmp_path, text))


CRATE = ".cargo/registry/src/index.crates.io-1949cf8c6b5b557f/axum-0.8.1"


@pytest.fixture
def owner(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    home = tmp_path.resolve() / "Users" / "owner"
    monkeypatch.setenv("HOME", str(home))
    monkeypatch.setenv("HSTACK_HOME", str(tmp_path / "data" / "hstack"))
    for folder in (
        *(CRATE, ".hstack/holdouts", ".claude/projects", ".claude-work", ".ssh", ".gnupg", ".aws"),
        *(".config/gh", "Library/Keychains", "Codes/app/src"),
        "../../data/hstack/holdouts",
    ):
        (home / folder).mkdir(parents=True)
    return home


def _load_with_folders(tmp_path: Path, owner: Path, *folders: str) -> tuple[Path, ...]:
    text = replace_line(RFC_REPO_TOML, "repo_path", f'repo_path = "{owner}/Codes/app"')
    effort = f'verifier_effort = "high"\nread_only_dirs = {json.dumps(folders)}'
    text = replace_line(text, "verifier_effort", effort)
    return load_repo_config(write(tmp_path, text)).drivers.read_only_dirs


def test_read_only_dirs_are_empty_by_default_and_resolved_when_set(
    tmp_path: Path, owner: Path
) -> None:
    assert load_repo_config(write(tmp_path, RFC_REPO_TOML)).drivers.read_only_dirs == ()
    assert _load_with_folders(tmp_path, owner) == ()
    crate = owner / CRATE
    link = tmp_path / "link"
    link.symlink_to(crate)
    assert _load_with_folders(tmp_path, owner, f"~/{CRATE}", str(crate), str(link)) == (crate,)


@pytest.mark.parametrize("through_symlink", [False, True], ids=["direct", "symlink"])
@pytest.mark.parametrize(
    ("folder", "reason"),
    [
        ("~", "home folder"),
        ("~/..", "home folder"),
        ("/", "home folder"),
        *(
            (folder, "hold or lie in")
            for folder in (
                "~/.hstack",
                "~/.hstack/holdouts",
                "~/.claude",
                "~/.claude/projects",
                "~/.claude-work",
                "~/.ssh",
                "~/.gnupg",
                "~/.aws",
                "~/.config/gh",
                "~/Library",
                "~/Library/Keychains",
                "~/Codes",
                "~/Codes/app",
                "~/Codes/app/src",
                "~/../../data",
                "~/../../data/hstack",
                "~/../../data/hstack/holdouts",
            )
        ),
    ],
)
def test_a_read_only_dir_may_not_expose_a_private_place(
    tmp_path: Path, owner: Path, folder: str, reason: str, through_symlink: bool
) -> None:
    if through_symlink:
        link = tmp_path / "link"
        link.symlink_to(Path(folder).expanduser())
        folder = str(link)
    with pytest.raises(ConfigError, match=rf"read_only_dirs\[0\] must not (be or )?.*{reason}"):
        _load_with_folders(tmp_path, owner, folder)


def test_a_read_only_dir_may_not_reach_a_private_place_that_is_a_symlink(
    tmp_path: Path, owner: Path
) -> None:
    keys = tmp_path / "dotfiles" / "ssh"
    keys.mkdir(parents=True)
    (owner / ".ssh").rmdir()
    (owner / ".ssh").symlink_to(keys)
    for folder in (keys, keys.parent):
        with pytest.raises(ConfigError, match="must not hold or lie in"):
            _load_with_folders(tmp_path, owner, str(folder))


def test_a_private_place_in_another_case_is_refused(tmp_path: Path, owner: Path) -> None:
    if not (owner / ".SSH").exists():
        pytest.skip("this file system tells upper and lower case apart")
    with pytest.raises(ConfigError, match="must not hold or lie in"):
        _load_with_folders(tmp_path, owner, "~/.SSH")


@pytest.mark.parametrize(
    ("folder", "reason"),
    [
        ("~/.cargo/registry/src/gone", "existing folder"),
        ("~/.cargo/registry/src/*", "existing folder"),
        ("~/file.txt", "existing folder"),
        ("registry/src", "absolute path"),
        ('~/od"d', "unsafe in a sandbox profile"),
    ],
)
def test_a_read_only_dir_must_be_an_existing_absolute_folder(
    tmp_path: Path, owner: Path, folder: str, reason: str
) -> None:
    (owner / "file.txt").write_text("x")
    (owner / 'od"d').mkdir()
    with pytest.raises(ConfigError, match=rf"read_only_dirs\[1\].*{reason}"):
        _load_with_folders(tmp_path, owner, f"~/{CRATE}", folder)


def test_read_only_dirs_need_a_claude_worker(tmp_path: Path, owner: Path) -> None:
    text = replace_line(RFC_REPO_TOML, "builder_driver", 'builder_driver = "agy"')
    effort = f'verifier_effort = "high"\nread_only_dirs = ["~/{CRATE}"]'
    with pytest.raises(ConfigError, match="needs a claude builder or verifier"):
        load_repo_config(write(tmp_path, replace_line(text, "verifier_effort", effort)))


def test_rejects_invalid_toml(tmp_path: Path) -> None:
    with pytest.raises(ConfigError, match="invalid TOML"):
        load_repo_config(write(tmp_path, "repo_id = \n"))


def test_rejects_missing_file(tmp_path: Path) -> None:
    with pytest.raises(ConfigError, match="cannot read"):
        load_repo_config(tmp_path / "absent.toml")


def test_default_hstack_home(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.setenv("HSTACK_HOME", str(tmp_path / "custom"))
    assert default_hstack_home() == tmp_path / "custom"
    monkeypatch.setenv("HSTACK_HOME", "~/custom-hstack")
    assert default_hstack_home() == tmp_path / "custom-hstack"
    for unset in ("", "   ", "\t\n"):
        monkeypatch.setenv("HSTACK_HOME", unset)
        assert default_hstack_home() == tmp_path / ".hstack"
    monkeypatch.delenv("HSTACK_HOME")
    assert default_hstack_home() == tmp_path / ".hstack"


def test_resolve_repo_config_reads_from_home(tmp_path: Path) -> None:
    (tmp_path / "repos").mkdir()
    write(tmp_path / "repos", RFC_REPO_TOML)
    assert resolve_repo_config("jev-ios-bridge", tmp_path).repo_id == "jev-ios-bridge"


def test_resolve_repo_config_uses_hstack_home_env(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (tmp_path / "repos").mkdir()
    write(tmp_path / "repos", RFC_REPO_TOML)
    monkeypatch.setenv("HSTACK_HOME", str(tmp_path))
    assert resolve_repo_config("jev-ios-bridge").repo_path.name == "jev-ios-bridge"


def test_resolve_repo_config_rejects_mismatched_repo_id(tmp_path: Path) -> None:
    (tmp_path / "repos").mkdir()
    write(tmp_path / "repos", RFC_REPO_TOML, name="other-repo.toml")
    with pytest.raises(ConfigError, match="does not match"):
        resolve_repo_config("other-repo", tmp_path)


@pytest.mark.parametrize(
    "repo_id",
    ["../jev-ios-bridge", "a/b", "..", ".", "", "Jev", "jev ios", "jev.toml", "/abs", "-x"],
)
def test_resolve_repo_config_rejects_unsafe_repo_id(tmp_path: Path, repo_id: str) -> None:
    with pytest.raises(ConfigError, match="slug"):
        resolve_repo_config(repo_id, tmp_path)


TITLE = "title: Fix edge case in CLI argument parser"
PATHS = "allowed_protected_paths: []"


def spec(tmp_path: Path, text: str) -> Path:
    return write(tmp_path, text, name="wi.md")


def test_loads_the_rfc_spec(tmp_path: Path) -> None:
    path = spec(tmp_path, RFC_SPEC)
    item = load_work_item_spec(path)
    assert item.work_item_id == "wi-001-example-fix"
    assert item.repo_id == "jev-ios-bridge"
    assert item.title == "Fix edge case in CLI argument parser"
    assert item.base_branch == "main"
    assert item.allowed_protected_paths == ()
    assert item.body.startswith("\n## Problem\n")
    assert "covers the failing case." in item.body
    assert item.spec_path == path
    assert item.spec_sha256 == hashlib.sha256(RFC_SPEC.encode("utf-8")).hexdigest()
    assert item.source is None
    assert item.allowed_failing_base_commands == ()


@pytest.mark.parametrize(
    "line",
    [
        "source: https://github.com/acme/widgets/issues/42",
        'source: "https://github.com/Acme-Co/my.repo_v2/issues/7"',
    ],
)
def test_parses_optional_source_frontmatter_url(tmp_path: Path, line: str) -> None:
    text = RFC_SPEC.replace("base_branch: main\n", f"base_branch: main\n{line}\n", 1)
    item = load_work_item_spec(spec(tmp_path, text))
    expected = line.split(": ", 1)[1].strip('"')
    assert item.source == expected


@pytest.mark.parametrize(
    "line",
    [
        "source:",
        'source: ""',
        "source: http://github.com/acme/widgets/issues/42",
        "source: https://gitlab.com/acme/widgets/issues/42",
        "source: https://github.com/acme/widgets/pull/42",
        "source: https://github.com/acme/widgets/issues/0",
        "source: https://github.com/acme/widgets/issues/01",
        "source: https://github.com/acme/widgets/issues/42/",
        "source: https://github.com/acme/widgets/issues/42#issuecomment-1",
        "source: https://github.com/acme/widgets/issues/42?a=1",
        "source: https://github.com/acme/widgets.git/issues/42",
        "source: https://github.com/acme/a..b/issues/42",
    ],
)
def test_rejects_invalid_source_frontmatter_url(tmp_path: Path, line: str) -> None:
    text = RFC_SPEC.replace("base_branch: main\n", f"base_branch: main\n{line}\n", 1)
    with pytest.raises(ConfigError, match="source"):
        load_work_item_spec(spec(tmp_path, text))


@pytest.mark.parametrize(
    ("line", "expected"),
    [
        ('allowed_failing_base_commands: ["yarn lint"]', (("yarn", "lint"),)),
        (
            "allowed_failing_base_commands: [yarn lint, npm test]",
            (("yarn", "lint"), ("npm", "test")),
        ),
        ("allowed_failing_base_commands: []", ()),
        ('allowed_failing_base_commands: ["yarn   lint", "yarn lint"]', (("yarn", "lint"),)),
        (
            'allowed_failing_base_commands: ["sh -c \'yarn lint --quiet\'"]',
            (("sh", "-c", "yarn lint --quiet"),),
        ),
        (
            'allowed_failing_base_commands: [\'sh -c "echo hi"\']',
            (("sh", "-c", "echo hi"),),
        ),
        (
            "allowed_failing_base_commands:\n"
            "  - yarn lint\n"
            '  - "./gradlew testDebugUnitTest"',
            (("yarn", "lint"), ("./gradlew", "testDebugUnitTest")),
        ),
    ],
)
def test_parses_allowed_failing_base_commands(
    tmp_path: Path, line: str, expected: tuple[tuple[str, ...], ...]
) -> None:
    text = RFC_SPEC.replace(PATHS, f"{PATHS}\n{line}", 1)
    assert load_work_item_spec(spec(tmp_path, text)).allowed_failing_base_commands == expected


@pytest.mark.parametrize(
    "line",
    [
        "allowed_failing_base_commands: yarn lint",
        'allowed_failing_base_commands: [""]',
        "allowed_failing_base_commands: ['\"\"']",
        'allowed_failing_base_commands: ["sh -c \'   \'"]',
        'allowed_failing_base_commands: ["sh -c \'unterminated"]',
        'allowed_failing_base_commands: ["yarn lint", ""]',
    ],
)
def test_rejects_bad_allowed_failing_base_commands(tmp_path: Path, line: str) -> None:
    text = RFC_SPEC.replace(PATHS, f"{PATHS}\n{line}", 1)
    with pytest.raises(ConfigError):
        load_work_item_spec(spec(tmp_path, text))


def test_rejects_duplicate_allowed_failing_base_commands_key(tmp_path: Path) -> None:
    text = RFC_SPEC.replace(
        "allowed_protected_paths: []",
        'allowed_failing_base_commands: ["yarn lint"]\nallowed_failing_base_commands: ["npm test"]',
        1,
    )
    with pytest.raises(ConfigError, match="duplicate"):
        load_work_item_spec(spec(tmp_path, text))


def test_spec_sha256_changes_with_any_byte(tmp_path: Path) -> None:
    first = load_work_item_spec(spec(tmp_path, RFC_SPEC)).spec_sha256
    second = load_work_item_spec(spec(tmp_path, RFC_SPEC + "\n")).spec_sha256
    assert first != second


@pytest.mark.parametrize(
    ("line", "expected"),
    [
        (
            'allowed_protected_paths: ["tsconfig.json", "scripts/**"]',
            ("tsconfig.json", "scripts/**"),
        ),
        ("allowed_protected_paths: [tsconfig.json, scripts/**]", ("tsconfig.json", "scripts/**")),
        ("allowed_protected_paths: ['tsconfig.json']", ("tsconfig.json",)),
        ("allowed_protected_paths: [ ]", ()),
        ('allowed_protected_paths: ["a,b.json"]', ("a,b.json",)),
        ("allowed_protected_paths: [ 'x y/**' , \"z\" ]", ("x y/**", "z")),
        ("allowed_protected_paths:\n  - 'a,b.json'", ("a,b.json",)),
        (
            "allowed_protected_paths:\n  - tsconfig.json\n  - \"scripts/**\"\n- .github/**",
            ("tsconfig.json", "scripts/**", ".github/**"),
        ),
    ],
)
def test_parses_allowed_protected_paths_lists(
    tmp_path: Path, line: str, expected: tuple[str, ...]
) -> None:
    text = RFC_SPEC.replace("allowed_protected_paths: []", line, 1)
    assert load_work_item_spec(spec(tmp_path, text)).allowed_protected_paths == expected


def test_block_list_is_followed_by_more_keys(tmp_path: Path) -> None:
    text = RFC_SPEC.replace("allowed_protected_paths: []\n", "", 1).replace(
        "id: wi-001-example-fix\n",
        "id: wi-001-example-fix\nallowed_protected_paths:\n  - tsconfig.json\n",
        1,
    )
    item = load_work_item_spec(spec(tmp_path, text))
    assert item.allowed_protected_paths == ("tsconfig.json",)
    assert item.repo_id == "jev-ios-bridge"


def test_optional_keys_default(tmp_path: Path) -> None:
    text = RFC_SPEC.replace("base_branch: main\n", "", 1).replace(
        "allowed_protected_paths: []\n", "", 1
    )
    item = load_work_item_spec(spec(tmp_path, text), default_base_branch="release/1.2")
    assert item.base_branch == "release/1.2"
    assert item.allowed_protected_paths == ()


def test_spec_base_branch_wins_over_default(tmp_path: Path) -> None:
    item = load_work_item_spec(spec(tmp_path, RFC_SPEC), default_base_branch="develop")
    assert item.base_branch == "main"


def test_quoted_scalars_are_unquoted(tmp_path: Path) -> None:
    text = RFC_SPEC.replace(
        "title: Fix edge case in CLI argument parser", 'title: "Fix: parser edge case"', 1
    )
    assert load_work_item_spec(spec(tmp_path, text)).title == "Fix: parser edge case"


@pytest.mark.parametrize(
    ("line", "expected"),
    [
        (r'title: "Fix \"--sha\" flag"', 'Fix "--sha" flag'),
        ("title: 'Don''t skip'", "Don't skip"),
        (r'title: "tab\tand \\ slash"', "tab\tand \\ slash"),
        ("title: Fix: colon in title", "Fix: colon in title"),
        ("title: Don't skip", "Don't skip"),
        ("title: Fix [bug] in parser", "Fix [bug] in parser"),
        ('title: "  padded  "', "  padded  "),
    ],
)
def test_parses_title_scalars(tmp_path: Path, line: str, expected: str) -> None:
    text = RFC_SPEC.replace(TITLE, line, 1)
    assert load_work_item_spec(spec(tmp_path, text)).title == expected


@pytest.mark.parametrize("default", ["   ", "-main", "main dev", "main\n"])
def test_rejects_bad_default_base_branch(tmp_path: Path, default: str) -> None:
    text = RFC_SPEC.replace("base_branch: main\n", "", 1)
    with pytest.raises(ConfigError, match="base_branch"):
        load_work_item_spec(spec(tmp_path, text), default_base_branch=default)


def test_crlf_spec_parses(tmp_path: Path) -> None:
    path = tmp_path / "wi.md"
    path.write_bytes(RFC_SPEC.replace("\n", "\r\n").encode("utf-8"))
    assert load_work_item_spec(path).title == "Fix edge case in CLI argument parser"


@pytest.mark.parametrize(
    ("text", "message"),
    [
        (RFC_SPEC.replace("base_branch: main\n", "skills: [tdd]\n", 1), "unknown frontmatter key"),
        (RFC_SPEC.replace("base_branch: main\n", "auto_merge: true\n", 1), "unknown"),
        (RFC_SPEC.replace("base_branch: main\n", "id: wi-002\n", 1), "duplicate"),
        (
            RFC_SPEC.replace("base_branch: main\n", "allowed_protected_paths: [a]\n", 1),
            "duplicate",
        ),
        (RFC_SPEC.replace("id: wi-001-example-fix\n", "", 1), "missing frontmatter key.*id"),
        (RFC_SPEC.replace("repo: jev-ios-bridge\n", "", 1), "missing frontmatter key.*repo"),
        (RFC_SPEC.replace("title: Fix edge case in CLI argument parser\n", "", 1), "title"),
        (RFC_SPEC.replace("title: Fix edge case in CLI argument parser", "title:", 1), "empty"),
        (RFC_SPEC.replace("title: Fix edge case in CLI argument parser", 'title: ""', 1), "empty"),
        (RFC_SPEC.split("---\n\n", 1)[0] + "---\n", "body is empty"),
        (RFC_SPEC.split("---\n\n", 1)[0] + "---\n  \n\t\n", "body is empty"),
        (RFC_SPEC.removeprefix("---\n"), "must start"),
        ("\n" + RFC_SPEC, "must start"),
        ("---\nid: wi-1\nrepo: r\ntitle: t\n", "not closed"),
        ("", "must start"),
        (RFC_SPEC.replace("id: wi-001-example-fix", "id: ../escape", 1), "slug"),
        (RFC_SPEC.replace("repo: jev-ios-bridge", "repo: Jev/Bridge", 1), "slug"),
        (
            RFC_SPEC.replace("allowed_protected_paths: []", "allowed_protected_paths: tsconfig", 1),
            "must be a list",
        ),
        (
            RFC_SPEC.replace("allowed_protected_paths: []", "allowed_protected_paths: [a,,b]", 1),
            "empty",
        ),
        (
            RFC_SPEC.replace(
                "allowed_protected_paths: []", 'allowed_protected_paths: ["../x"]', 1
            ),
            "repository-relative",
        ),
        (RFC_SPEC.replace("repo: jev-ios-bridge", "  repo: jev-ios-bridge", 1), "unsupported"),
        (RFC_SPEC.replace("repo: jev-ios-bridge", "- jev-ios-bridge", 1), "unsupported"),
        (RFC_SPEC.replace("repo: jev-ios-bridge", 'repo: "jev-ios-bridge', 1), "quotes"),
        (RFC_SPEC.replace("repo: jev-ios-bridge", "repo: jev-ios-bridge'", 1), "quotes"),
        (RFC_SPEC.replace(TITLE, 'title: "npm test" fails on "phase4"', 1), "after the closing"),
        (RFC_SPEC.replace(TITLE, "title: 'it's broken'", 1), "after the closing"),
        (RFC_SPEC.replace(TITLE, 'title: "bad \\q escape"', 1), "escape"),
        (RFC_SPEC.replace(TITLE, 'title: "unterminated \\"', 1), "quotes"),
        (RFC_SPEC.replace(TITLE, "title: nul\x00byte", 1), "NUL"),
        (RFC_SPEC.replace(TITLE, 'title: ends with quote"', 1), "quotes"),
        (RFC_SPEC.replace("base_branch: main", "base_branch: -main", 1), "base_branch"),
        (RFC_SPEC.replace("base_branch: main", "base_branch: main dev", 1), "base_branch"),
        (RFC_SPEC.replace(PATHS, "allowed_protected_paths: [[a]]", 1), "list"),
        (RFC_SPEC.replace(PATHS, "allowed_protected_paths: [a] [b]", 1), "after"),
        (RFC_SPEC.replace(PATHS, 'allowed_protected_paths: ["a", ]', 1), "empty"),
        (RFC_SPEC.replace(PATHS, "allowed_protected_paths: [a, b", 1), "list"),
        (RFC_SPEC.replace(PATHS, "allowed_protected_paths: [a]]", 1), "after"),
        (RFC_SPEC.replace(PATHS, "allowed_protected_paths: [a[b]]", 1), "list"),
        (RFC_SPEC.replace(PATHS, 'allowed_protected_paths: [a"b]', 1), "list"),
        (RFC_SPEC.replace(PATHS, "allowed_protected_paths: ['a]", 1), "quotes"),
        (RFC_SPEC.replace(PATHS, 'allowed_protected_paths: ["a" "b"]', 1), "list"),
        (RFC_SPEC.replace(PATHS, "allowed_protected_paths: ['.']", 1), "repository-relative"),
        (RFC_SPEC.replace(PATHS, "allowed_protected_paths: [./x]", 1), "repository-relative"),
        (RFC_SPEC.replace(PATHS, 'allowed_protected_paths: [" x"]', 1), "repository-relative"),
        (RFC_SPEC.replace(PATHS, "allowed_protected_paths:\n  - [a]", 1), "list"),
        (RFC_SPEC.replace("repo: jev-ios-bridge", 'repo: "', 1), "quotes"),
    ],
)
def test_rejects_bad_specs(tmp_path: Path, text: str, message: str) -> None:
    with pytest.raises(ConfigError, match=message):
        load_work_item_spec(spec(tmp_path, text))


def test_missing_base_branch_without_default_fails(tmp_path: Path) -> None:
    text = RFC_SPEC.replace("base_branch: main\n", "", 1)
    with pytest.raises(ConfigError, match="base_branch"):
        load_work_item_spec(spec(tmp_path, text))


def test_rejects_non_utf8_spec(tmp_path: Path) -> None:
    path = tmp_path / "wi.md"
    path.write_bytes(b"---\nid: wi-1\nrepo: r\ntitle: \xff\n---\nbody\n")
    with pytest.raises(ConfigError, match="UTF-8"):
        load_work_item_spec(path)


def _home_with_rfc_repo(tmp_path: Path, default_base: str) -> Path:
    home = tmp_path / "home"
    (home / "repos").mkdir(parents=True)
    text = replace_line(
        RFC_REPO_TOML, "default_base_branch", f'default_base_branch = "{default_base}"'
    )
    write(home / "repos", text)
    return home


def test_load_spec_and_repo_falls_back_to_the_repo_default_base(tmp_path: Path) -> None:
    home = _home_with_rfc_repo(tmp_path, "release/2.0")
    spec_path = write(tmp_path, RFC_SPEC.replace("base_branch: main\n", ""), name="spec.md")
    spec, repo = load_spec_and_repo(spec_path, home)
    assert repo.repo_id == spec.repo_id == "jev-ios-bridge"
    assert spec.base_branch == "release/2.0"
    assert spec == load_work_item_spec(spec_path, default_base_branch="release/2.0")


def test_load_spec_and_repo_keeps_an_explicit_base(tmp_path: Path) -> None:
    home = _home_with_rfc_repo(tmp_path, "release/2.0")
    spec, _ = load_spec_and_repo(write(tmp_path, RFC_SPEC, name="spec.md"), home)
    assert spec.base_branch == "main"


def test_load_spec_and_repo_needs_the_repo_config(tmp_path: Path) -> None:
    spec_path = write(tmp_path, RFC_SPEC, name="spec.md")
    with pytest.raises(ConfigError, match="cannot read repo config"):
        load_spec_and_repo(spec_path, tmp_path / "empty-home")
