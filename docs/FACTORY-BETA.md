# hStack Software Factory Beta (`0.1.0b1`)

The hStack Software Factory (`factory/`) is a stdlib-only Python Control Plane that turns a Markdown work item spec into a verified, human-approved pull request and squash merge. The existing plugin tree under `plugin/` stays untouched during this beta.

## Requirements

- macOS with `/usr/bin/sandbox-exec` for Tier-1 execution (Linux runs static checks and unit tests, and `hstack doctor` reports a non-macOS skip note for Tier 1).
- Python 3.13 or newer and `uv`.
- Authenticated `claude` CLI (builder), `agy` CLI (cross-vendor Tier-3 reviewer), and `gh` CLI (GitHub forge account).

## Install

Install from a local checkout into an isolated virtual environment outside the repository:

```bash
export UV_PROJECT_ENVIRONMENT="${XDG_CACHE_HOME:-$HOME/.cache}/hstack-factory-venv"
uv sync --locked --no-dev
uv run --locked --no-dev hstack --help
```

Or install the `hstack` command globally as a `uv` tool from a local checkout:

```bash
uv tool install .
```

## Configure a repository

Create `~/.hstack/repos/<repo_id>.toml` for each managed repository. The `repo_id` must be a lowercase slug matching the filename stem.

```toml
repo_id = "jev-ios-bridge"
repo_path = "/path/to/jev-ios-bridge"
default_base_branch = "main"
forge_account = "hugues-vnsgn"
toolchain_path = "/opt/homebrew/bin"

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

Write a work item spec Markdown file with YAML frontmatter (`id`, `repo`, `title`, and optional `base_branch` and `allowed_protected_paths`) and a task body.

## Commands

All seven commands accept `--home <dir>` before or after the subcommand (default `$HSTACK_HOME` or `~/.hstack`).

- `hstack doctor [--repo <repo_id>]` checks repo configs, `claude --version`, `agy --version`, `agy` quota, `gh auth token --user <forge_account>`, macOS `sandbox-exec` default-deny enforcement, and WAL SQLite ledger health.
- `hstack run <spec.md>` runs the local pipeline (`INTAKE -> BASELINE_CHECKING -> EXECUTING -> DIFF_GATE -> TIER1_CHECKING -> TIER3_REVIEWING -> VERIFIED`) inside a fresh clone and sandboxed depth-1 checkout. It stops locally at `VERIFIED` and never pushes.
- `hstack status [<run_id>]` lists runs newest-first or prints one run's state, head SHA, PR link, attempts, draft title, and next command. Existing M1 `runs/*/status.json` files auto-import idempotently into `~/.hstack/ledger.db`.
- `hstack publish <run_id> --sha <head_sha>` verifies preconditions, brackets `git push` and `gh pr create` with persisted `pending_action` intents, and transitions `VERIFIED -> PR_OPENED`.
- `hstack resume <run_id>` reaps any orphaned worker process group, reconciles pending `push`, `pr_create`, or `pr_merge` actions against GitHub (`git ls-remote`, `gh pr list --state=all`, `gh pr view`), reconciles `PR_OPENED` drift, merges, or closes, and resumes quota-blocked, verifier-unavailable, or mid-run crashed states.
- `hstack override-verifier <run_id> --sha <head_sha> --reason <text>` records a single-line human override when a run is `BLOCKED_VERIFIER_UNAVAILABLE`, verifies pinned `spec_sha256`, writes an override PR draft, and transitions the run to `VERIFIED` with `override_sha` set.
- `hstack merge <run_id> --sha <head_sha>` requires `PR_OPENED`, a passing Tier-3 verdict or matching `override_sha`, matching live `headRefOid` (transitioning to `BLOCKED_PR_DRIFTED` on mismatch, even if already merged), passing `gh pr checks`, and runs `gh pr merge --squash --match-head-commit=<head_sha>`.

## Isolation and safety properties

- **Control Plane SQLite ledger.** `~/.hstack/ledger.db` uses three `STRICT` tables (`runs`, `attempts`, `events`), `WAL` mode, `foreign_keys = ON`, `synchronous = FULL`, `busy_timeout = 5000`, `user_version = 1`, `0o600` atomic file creation via `mkstemp` plus `os.link`, and `UNIQUE INDEX idx_one_verdict_per_sha`.
- **Per-repo locking.** Mutating commands hold `~/.hstack/locks/<repo_id>.lock` (`0o600`, `fcntl.flock(LOCK_EX | LOCK_NB)`, `O_NOFOLLOW | O_CLOEXEC`) and fail fast with `RepoLockedError` on contention.
- **Cross-vendor separation.** SQLite `CHECK` constraints and triggers enforce `builder_vendor != verifier_vendor` and matching per-role vendors on insert and update.
- **Worker isolation.** Builders run without shell access and never commit or push. Tier-1 checks run in a depth-1 checkout under macOS `sandbox-exec` with default-deny filesystem and network rules (except explicitly configured `sandbox_allow` exemptions). Tier-3 `agy` runs in `--mode plan` inside a fresh empty temporary directory and fails closed if any file is written there or if any `init` event omits `plan`.
- **Forge token isolation.** Git and `gh` subprocesses receive `GH_TOKEN` per subprocess from `gh auth token --user <forge_account>` with `GH_CONFIG_DIR` and `XDG_CONFIG_HOME` stripped. Secrets are redacted before truncation in logs, errors, and events.

## Known beta limitations

- Tier-1 sandboxing requires macOS `sandbox-exec`. Linux is tested for Control Plane logic, SQLite, git, and `gh` integration, not Tier-1 sandboxing.
- Live Proving Ground #1 verification covered M1 `run` and `publish` (`e5413ed`) followed by M2 `doctor`, M1-to-SQLite `status` import, `PR_OPENED` `resume`, live squash `merge`, and a standalone live empty-`cwd` `agy 1.6.1 --mode plan` check (`0890c13`). A full live M2 `hstack run` plus `hstack publish`, live M2 fix-round loop, live `override-verifier`, and live crash/drift `resume` against GitHub remain unobserved and are currently proved by deterministic integration tests.
- Repositories with zero configured GitHub status checks have not been observed live with `gh pr checks` during `hstack merge`.
- Phase-2 capabilities (`auto_merge`, `anti_ouroboros`, `skill-pack/`, Holdouts, and additional proving-ground repos beyond `jev-ios-bridge`) are intentionally out of scope for `0.1.0b1`.
- The existing hStack plugin (`plugin/`, `docs/upstream/`, `provenance/`, and `.github/workflows/release.yml`) is unchanged in this beta.
