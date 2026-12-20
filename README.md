# hStack AI Software Factory

> **Looking for the legacy 0.5.x plugin?** It lives on branch `legacy/0.5` (cut from `v0.5.18`, `907f408`) with all skills, manifests, adapters, and historical release notes. Historical `docs/RELEASE-0.*.md` files remain on `main` for older GitHub release links.

hStack (`0.1.0`) is a stdlib-only Python Control Plane under `factory/`. It turns a Markdown work item spec into a verified, human-approved pull request and squash merge.

## Requirements

- Python 3.13 or newer and `uv`.
- macOS with `/usr/bin/sandbox-exec` for Tier-1 execution. Linux runs static checks and unit tests, and `hstack doctor` reports a failure when `sandbox-exec` is absent.
- Authenticated `agy` CLI (builder and verifier) and/or `claude` CLI (builder).
- Authenticated `gh` CLI for the target GitHub forge account.

## Install

Install from a checkout into a virtual environment outside the repository:

```bash
export UV_PROJECT_ENVIRONMENT="${XDG_CACHE_HOME:-$HOME/.cache}/hstack-factory-venv"
uv sync --locked --no-dev
uv run --locked --no-dev hstack --help
```

Or install the `hstack` command globally as a `uv` tool:

```bash
uv tool install .
```

## Quick start

Create `~/.hstack/repos/<repo_id>.toml`. The `repo_id` must be a lowercase slug matching the filename stem. Both `builder_driver = "agy"` and `builder_driver = "claude"` are supported, as long as `builder_vendor != verifier_vendor`.

```toml
repo_id = "jev-ios-bridge"
repo_path = "/path/to/jev-ios-bridge"
default_base_branch = "main"
forge_account = "hugues-vnsgn"
toolchain_path = "/opt/homebrew/bin"

[drivers]
builder_driver = "agy"
builder_model = "claude-opus-5-5"
builder_effort = "high"
verifier_driver = "agy"
verifier_model = "gemini-4-neon"
verifier_effort = "high"

[budgets]
max_fix_rounds = 2
max_builder_turns = 30
max_builder_budget_usd = 5.0
max_worker_timeout_s = 600

[setup]
deps_cache_dir = "/path/to/.hstack/deps-cache/jev-ios-bridge"
lockfiles = ["package-lock.json"]
install_commands = [["npm", "ci", "--prefer-offline"]]

[verification]
tier1_commands = [
  ["npm", "run", "typecheck"],
  ["npm", "test"],
]
protected_paths = [".github/**", "package-lock.json", "scripts/**"]
protected_existing_paths = ["tests/**"]
protected_package_json_keys = ["scripts"]
sandbox_allow = ["localhost", "tmpdir_unix_sockets", "private_tmp_write", "bin_ps_no_sandbox"]
```

Write a work item spec Markdown file with YAML frontmatter. Required keys are `id`, `repo`, and `title`. Optional keys are `base_branch` and `allowed_protected_paths`.

```markdown
---
id: wi-001
repo: jev-ios-bridge
title: Return a clear error on empty input
base_branch: main
allowed_protected_paths: []
---

Reject empty strings in the request parser and return a validation error before calling the bridge.
```

Run the pipeline:

```bash
hstack doctor --repo jev-ios-bridge
hstack run path/to/wi-001.md
hstack status <run_id>
hstack publish <run_id> --sha <head_sha>
hstack merge <run_id> --sha <head_sha>
```

## Commands

All seven commands accept `--home <dir>` before or after the subcommand (default `$HSTACK_HOME` or `~/.hstack`).

- `hstack doctor [--repo <repo_id>]` checks repo configs, required CLIs (`claude` and/or `agy`), `agy` quota groups, `gh auth token --user <forge_account>`, macOS `sandbox-exec`, and SQLite ledger health.
- `hstack run <spec.md>` runs `INTAKE -> BASELINE_CHECKING -> EXECUTING -> DIFF_GATE -> TIER1_CHECKING -> TIER3_REVIEWING -> VERIFIED` in a fresh clone and sandboxed depth-1 checkout, then stops locally without pushing.
- `hstack status [<run_id>]` lists runs newest-first or prints one run's state, head SHA, PR link, attempts, draft title, and next command.
- `hstack publish <run_id> --sha <head_sha>` verifies preconditions, brackets `git push` and `gh pr create` with persisted `pending_action` intents, and transitions `VERIFIED -> PR_OPENED`.
- `hstack resume <run_id>` reaps orphaned worker process groups, reconciles pending `push`, `pr_create`, or `pr_merge` actions against GitHub, reconciles `PR_OPENED` drift, merges, or closes, and resumes eligible blocked or crashed runs.
- `hstack override-verifier <run_id> --sha <head_sha> --reason <text>` records a single-line human override when a run is `BLOCKED_VERIFIER_UNAVAILABLE`, verifies pinned `spec_sha256`, writes an override PR draft, and transitions the run to `VERIFIED`.
- `hstack merge <run_id> --sha <head_sha>` requires `PR_OPENED`, a passing Tier-3 verdict or matching `override_sha`, matching live `headRefOid`, and passing `gh pr checks`, then runs `gh pr merge --squash --match-head-commit=<head_sha>`.

## Security and isolation invariants

- SQLite `STRICT` WAL ledger at `~/.hstack/ledger.db` with `SCHEMA_VERSION = 2`, `foreign_keys = ON`, `synchronous = FULL`, `busy_timeout = 5000`, `0o600` file permissions, and atomic v1 to v2 migration.
- Per-repo `RepoLock` at `~/.hstack/locks/<repo_id>.lock` (`0o600`, `O_NOFOLLOW | O_CLOEXEC`, `fcntl.flock(LOCK_EX | LOCK_NB)`) that fails fast on contention.
- Cross-vendor separation enforced by `DriversConfig`, SQLite `CHECK` constraints, and insert/update triggers requiring `builder_vendor != verifier_vendor`.
- `AgyBuilderDriver` runs with `--mode accept-edits --settings '{"permissions":{"deny":["command(*)"]}}' --disable-slash-commands` so shell commands return a tool error instead of aborting the turn.
- `AgyVerifierDriver` runs with `--mode plan` inside a fresh empty temporary directory (`cwd`) and fails closed if any `init` event omits `plan` or adds extra slash commands.
- Tier-1 verification runs inside a depth-1 checkout under macOS `sandbox-exec` with default-deny rules except explicitly configured `sandbox_allow` entries.
- Git and `gh` subprocesses receive `GH_TOKEN` per subprocess with `GH_CONFIG_DIR` and `XDG_CONFIG_HOME` stripped, and secrets are redacted before truncation in logs, errors, and events.

See [docs/FACTORY.md](docs/FACTORY.md) for the full operator guide.

## Development

```bash
./scripts/check-all.sh
```

`check-all.sh` runs `scripts/check_whitespace.py`, `ruff check factory tests`, `mypy --strict factory tests`, and `pytest tests` using an external `UV_PROJECT_ENVIRONMENT`.

## License

MIT. See [LICENSE](LICENSE).
