# hStack AI Software Factory

hStack ships two parts from this repository, each on its own release line.

- **The skills.** `plugin/` holds 67 skills and two agents for Claude Code, Codex, Cursor, Google Antigravity and omp. The `hugues-mode` skill matches each coding task to a playbook, such as Bug fix or Feature, and ends the task in evidence you can check. Skills releases tag `v<version>`.
- **The factory.** `factory/` is a stdlib-only Python Control Plane that installs the `hstack` command. It turns a Markdown work item spec into a verified, human-approved pull request and squash merge. Factory releases tag `factory-v<version>`.

The Factory run playbook in `hugues-mode` joins the two parts. With it, a coding agent drives one factory work item from spec to merge, and the owner approves each write, publish and merge.

Branch `legacy/0.5` is frozen at 0.5.18 as history and takes no new commits. `docs/` keeps the notes of the newest skills release and the newest factory release. The [releases page](https://github.com/hugues-vnsgn/hstack/releases) has the older ones.

New to hStack? Read the [developer guide](https://hugues-vnsgn.github.io/hstack/GUIDE.html). It covers the setup, a first task, prompts to copy, and what to do when a run stops. Its source is [`docs/GUIDE.html`](docs/GUIDE.html).

## Get hStack

Install the skills in each host you use, such as Claude Code or Codex. Install the factory to run work items with `hstack`. The Factory run playbook needs both.

### Install the skills

Pin each host to a release tag. A host that follows `main` with no ref gets skills changes that no release has checked. Each command carries a label. Observed means that it ran on the maintainer's Mac.

Claude Code, Google Antigravity, Orca and omp have full support. Every skills release is run live in each of them first.

#### Claude Code

Add the pinned marketplace, then install the plugin. Observed on 2026-12-28: the host installed `hstack` 0.10.0 with 67 skills.

```sh
claude plugin marketplace add hugues-vnsgn/hstack#v0.10.0
claude plugin install hstack@hstack
```

If an `hstack` marketplace is already configured, run `claude plugin marketplace remove hstack` first. The remove also uninstalls the plugin, so run both commands above after it. Then restart Claude Code and start a new session. Observed on 2026-12-28 from 0.9.0, with a new session that ran a 0.10.0 skill.

#### Codex

Add the pinned marketplace, then add the plugin. Observed on 2026-12-28: Codex cached `hstack` 0.10.0 with 67 skills. A Codex session that uses a 0.10.0 skill is unobserved.

```sh
codex plugin marketplace add https://github.com/hugues-vnsgn/hstack.git --ref v0.10.0
codex plugin add hstack@hstack
```

Keep the `--ref`. A Codex marketplace entry without a ref follows `main`. If an `hstack` entry exists, run `codex plugin marketplace remove hstack` first, then both commands above. Observed on 2026-12-28 from 0.9.0.

#### Google Antigravity

Install the release from GitHub. Observed on 2026-12-28 with `v0.10.0`, and a new session that ran a 0.10.0 skill.

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.10.0/plugin
```

The install replaces an installed copy in place, so you do not need to uninstall it first. After the install, `agy plugin list` must show `hstack` at 0.10.0 with `Source: antigravity`. Observed on 2026-12-28 for the update from 0.9.0. To install from a checkout instead, follow [the plugin README](plugin/README.md#install).

#### Cursor

Cursor loads hStack from the Claude Code install. Install the skills for Claude Code, then reload the Cursor window. Observed with 0.5.8 on 2026-11-01, unobserved with 0.10.0.

#### omp

omp (Oh My Pi) needs hStack 0.10.0 or newer. It cannot pin a marketplace to a release tag, so clone the tag and add the clone. Observed on 2026-12-28 with omp 19.8.14, and on 19.8.15 a new session ran a 0.10.0 skill. A playbook run with the installed copy is unobserved. The live run before the release loaded the skills from a folder with `omp --plugin-dir`. The SQLite page and the help text of `worker.py` changed after it.

```sh
git clone --depth 1 --branch v0.10.0 https://github.com/hugues-vnsgn/hstack.git "/absolute/path/to/clone"
omp plugin marketplace add "/absolute/path/to/clone" && omp plugin install hstack@hstack
```

Keep the `&&`. If the marketplace is missing, `omp plugin install hstack@hstack` looks for the npm package `hstack`, which belongs to someone else. After the install, `omp plugin list` must show `hstack@hstack` at 0.10.0. omp copies the plugin into its own cache. An update of an installed copy is unobserved.

Then type `/skill:hugues-mode` and the task. Workers run through the `claude` CLI and `agy`, so install and log in to at least one of them. Without either, workers run on your omp session's model, and hStack holds the final review until a Claude or Gemini model can do it.

From any host except an Orca bot chat, a role can also run another vendor's model through omp, such as DeepSeek, but only if you name that model in `.hstack/models.md`, and your provider bills you per token. Observed on 2026-12-27 from Claude Code and omp, and on 2026-12-28 from Antigravity in Orca. Codex is unobserved.

### Install the factory

Install the factory from a checkout of tag `factory-v0.3.1`, or of `main`. The Factory run playbook needs at least `factory-v0.2.0`, because it uses `hstack ingest gh`, holdout sets and the `next` line that `hstack status` prints for a blocked run.

#### Requirements

- Python 3.13 or newer and `uv`.
- macOS with `/usr/bin/sandbox-exec` for Tier-1 execution and every worker CLI. Linux runs only static checks and unit tests. There `hstack doctor` skips the `sandbox_exec` check and shows it as passed, but no worker can start.
- Authenticated `agy` CLI, `claude` CLI, or both. Each one can run the builder and the verifier.
- Authenticated `gh` CLI, version 2.50.0 or later, for the target GitHub forge account.

#### Install

Install into a virtual environment outside the repository. Observed on 2026-12-21 on macOS with uv 0.13.9 and Python 3.15.2, with the environment in a scratch folder.

```bash
export UV_PROJECT_ENVIRONMENT="${XDG_CACHE_HOME:-$HOME/.cache}/hstack-factory-venv"
uv sync --locked --no-dev
uv run --locked --no-dev hstack --help
```

Or install the `hstack` command globally as a `uv` tool. Observed the same day, with the uv tool and bin folders in a scratch folder.

```bash
uv tool install .
```

## Quick start

Create `~/.hstack/repos/<repo_id>.toml`. The `repo_id` must be a lowercase slug matching the filename stem. Both `builder_driver = "agy"` and `builder_driver = "claude"` are supported, and so are both verifier drivers, as long as `builder_vendor != verifier_vendor`. To let one vendor do both, [opt in per repository](docs/FACTORY.md#review-with-the-builders-vendor). Its `PASS` is then advice only.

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

Write a work item spec Markdown file with YAML frontmatter. Required keys are `id`, `repo`, and `title`. Optional keys are `base_branch`, `allowed_protected_paths`, `allowed_failing_base_commands`, `source`, and `holdouts`. [The factory guide](docs/FACTORY.md) explains each one.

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

All eleven commands accept `--home <dir>` before or after the subcommand (default `$HSTACK_HOME` or `~/.hstack`).

- `hstack doctor [--repo <repo_id>]` checks repo configs, required CLIs (`claude` and/or `agy`), `agy` quota groups, `gh auth token --user <forge_account>`, macOS `sandbox-exec`, and SQLite ledger health.
- `hstack run <spec.md>` runs `INTAKE -> BASELINE_CHECKING -> EXECUTING -> DIFF_GATE -> TIER1_CHECKING -> TIER3_REVIEWING -> VERIFIED` in a fresh clone and sandboxed depth-1 checkout, then stops locally without pushing.
- `hstack status [<run_id>]` lists runs newest-first or prints one run's state, head SHA, PR link, attempts, draft title, and next command. `--watch` and `--json` show the [Factory Board](docs/FACTORY.md#factory-board), which tells a live worker from a dead one.
- `hstack mcp` serves the same read-only board to a chat over stdio MCP.
- `hstack publish <run_id> --sha <head_sha>` verifies preconditions, brackets `git push` and `gh pr create` with persisted `pending_action` intents, and transitions `VERIFIED -> PR_OPENED`.
- `hstack resume <run_id>` reaps orphaned worker process groups, reconciles pending `push`, `pr_create`, or `pr_merge` actions against GitHub, reconciles `PR_OPENED` drift, merges, or closes, and resumes eligible blocked or crashed runs.
- `hstack override-verifier <run_id> --sha <head_sha> --reason <text>` is the owner's command. A builder or coding agent never runs it. It records a single-line human override when a run is `BLOCKED_VERIFIER_UNAVAILABLE`, verifies pinned `spec_sha256`, writes an override PR draft, and transitions the run to `VERIFIED`.
- `hstack merge <run_id> --sha <head_sha>` requires `PR_OPENED`, a passing Tier-3 verdict or matching `override_sha`, matching live `headRefOid`, and at least one check with none of them cancelled, failed or pending (up to `factory-v0.3.0`, a cancelled check does not stop it), then runs `gh pr merge --squash --match-head-commit=<head_sha>`.
- `hstack close <run_id> --reason "<text>"` ends a run that the owner will not publish. An agent runs it only on the owner's go-ahead. It moves the run to `ABORTED`, which takes the run off the Factory Board, and deletes nothing.
- `hstack ingest gh <repo_id> <issue_number> [--refresh]` fetches one GitHub issue from the configured repo's `origin`, checks the intake trust gate, writes a work item spec under `<hstack_home>/specs/<repo_id>/`, and prints its path.
- `hstack check-holdout <repo_id> <name> [--base-branch <branch>]` runs a holdout set on the base, alone and with each reference patch, to [prove that the set can pass](docs/FACTORY.md#prove-that-a-set-can-pass). It starts no worker and records no run.

## Security and isolation invariants

- SQLite `STRICT` WAL ledger at `~/.hstack/ledger.db` with `SCHEMA_VERSION = 4`, `foreign_keys = ON`, `synchronous = FULL`, `busy_timeout = 5000`, `0o600` file permissions, and an atomic, one-way migration from v1, v2 and v3 that first keeps a copy of the old ledger. [Way back after an upgrade](docs/FACTORY.md#isolation-and-safety-properties) says how to restore it.
- Per-repo `RepoLock` at `~/.hstack/locks/<repo_id>.lock` (`0o600`, `O_NOFOLLOW | O_CLOEXEC`, `fcntl.flock(LOCK_EX | LOCK_NB)`) that fails fast on contention.
- Cross-vendor separation enforced by `DriversConfig`, SQLite `CHECK` constraints, and insert/update triggers requiring `builder_vendor != verifier_vendor`, unless the repo sets `allow_same_vendor_verifier = true`.
- `AgyBuilderDriver` runs with `--mode accept-edits --settings '{"permissions":{"deny":["command(*)"]}}' --disable-slash-commands` so shell commands return a tool error instead of aborting the turn.
- `AgyVerifierDriver` runs with `--mode plan` inside a fresh empty temporary directory (`cwd`) and fails closed if any `init` event omits `plan` or adds extra slash commands.
- `ClaudeVerifierDriver` runs with read tools only, in a checkout of the head commit that it cannot write to.
- Tier-1 verification runs inside a depth-1 checkout under macOS `sandbox-exec` with default-deny rules except explicitly configured `sandbox_allow` entries.
- Git and `gh` subprocesses receive `GH_TOKEN` per subprocess with `GH_CONFIG_DIR` and `XDG_CONFIG_HOME` stripped, and secrets are redacted before truncation in logs, errors, and events.

See [docs/FACTORY.md](docs/FACTORY.md) for the full operator guide.

## Development

```bash
./scripts/check-all.sh
```

`check-all.sh` needs `uv` and Rust 1.100 or newer. For Python it runs `scripts/check_whitespace.py`, `ruff check factory tests`, `mypy --strict factory tests`, and `pytest tests` on up to six cores at once, using an external `UV_PROJECT_ENVIRONMENT`. For the Rust rewrite in `crates/`, which no release contains yet, it runs `scripts/check_os_rule.py`, `cargo fmt`, `cargo clippy` and `cargo test`. On macOS the last one also runs the 104 [scenarios](crates/scenarios/README.md) against the Rust program.

## License

MIT. See [LICENSE](LICENSE).
