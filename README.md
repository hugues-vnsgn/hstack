# hStack AI Software Factory

hStack ships two parts from this repository, in one release.

- **The skills.** `plugin/` holds 68 skills and two agents for Claude Code, Codex, Cursor, Google Antigravity and omp. The `hugues-mode` skill matches each coding task to a playbook, such as Bug fix or Feature, and ends the task in evidence you can check.
- **The factory.** `crates/factory/` is a Rust program, the `hstack` command. It turns a Markdown work item spec into a verified, human-approved pull request and squash merge.

Since 0.11.0, both parts have the same version and the tag `v<version>`. Up to 0.3.1, the factory was a Python program with tags of its own, `factory-v<version>`. Its source is at the tag `factory-v0.3.1`.

The Factory run playbook in `hugues-mode` joins the two parts. With it, a coding agent drives one factory work item from spec to merge, and the owner approves each write, publish and merge.

Branch `legacy/0.5` is frozen at 0.5.18 as history and takes no new commits. `docs/` keeps the notes of the newest release. The [releases page](https://github.com/hugues-vnsgn/hstack/releases) has the older ones.

New to hStack? Read the [developer guide](https://hugues-vnsgn.github.io/hstack/GUIDE.html). It covers the setup, a first task, prompts to copy, and what to do when a run stops. Its source is [`docs/GUIDE.html`](docs/GUIDE.html).

## Get hStack

Install the skills in each host you use, such as Claude Code or Codex. Install the factory to run work items with `hstack`. The Factory run playbook needs both.

### Install the skills

Pin each host to a release tag. A host that follows `main` with no ref gets skills changes that no release has checked. Each command carries a label. Observed means that it ran on the maintainer's Mac.

Claude Code, Google Antigravity, Orca and omp have full support. The skills of every release run live in each of them first.

#### Claude Code

Add the pinned marketplace, then install the plugin. Observed on 2026-12-29: the host installed `hstack` 0.12.0 with 68 skills.

If the [releases page](https://github.com/hugues-vnsgn/hstack/releases) does not list v0.13.0 yet, use the commands of the [0.12.0 README](https://github.com/hugues-vnsgn/hstack/blob/v0.12.0/README.md).

```sh
claude plugin marketplace add hugues-vnsgn/hstack#v0.13.0
claude plugin install hstack@hstack
```

If an `hstack` marketplace is already configured, run `claude plugin marketplace remove hstack` first. The remove also uninstalls the plugin, so run both commands above after it. Then restart Claude Code and start a new session. Observed on 2026-12-29 from 0.11.1 to 0.12.0. A new session then ran a skill of the installed 0.12.0.

#### Codex

Add the pinned marketplace, then add the plugin. Observed on 2026-12-29: Codex cached `hstack` 0.12.0 with 68 skills. A Codex session that uses a skill of 0.10.0 or newer is unobserved.

```sh
codex plugin marketplace add https://github.com/hugues-vnsgn/hstack.git --ref v0.13.0
codex plugin add hstack@hstack
```

Keep the `--ref`. A Codex marketplace entry without a ref follows `main`. If an `hstack` entry exists, run `codex plugin marketplace remove hstack` first, then both commands above. Observed on 2026-12-29 from 0.11.1 to 0.12.0.

#### Google Antigravity

Install the release from GitHub. Observed on 2026-12-29 with `v0.12.0`, over an installed 0.11.1. A new session then ran a skill of the installed 0.12.0.

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.13.0/plugin
```

The install replaces an installed copy in place, so you do not need to uninstall it first. After the install, `agy plugin list` must show `hstack` at 0.13.0 with `Source: antigravity`. Observed on 2026-12-29 for the update from 0.11.1 to 0.12.0. To install from a checkout instead, follow [the plugin README](plugin/README.md#install).

#### Cursor

Cursor loads hStack from the Claude Code install. Install the skills for Claude Code, then reload the Cursor window. Observed with 0.5.8 on 2026-11-01, unobserved with newer versions.

#### omp

omp (Oh My Pi) needs hStack 0.10.0 or newer. It cannot pin a marketplace to a release tag, so clone the tag and add the clone. Observed on 2026-12-29 with `v0.12.0` and omp 19.8.16. A new session read and used a skill of the installed 0.12.0. A playbook run with an installed copy is unobserved.

```sh
git clone --depth 1 --branch v0.13.0 https://github.com/hugues-vnsgn/hstack.git "/absolute/path/to/clone"
omp plugin marketplace add "/absolute/path/to/clone" && omp plugin install hstack@hstack
```

Keep the `&&`. If the marketplace is missing, `omp plugin install hstack@hstack` looks for the npm package `hstack`, which belongs to someone else. After the install, `omp plugin list` must show `hstack@hstack` at 0.13.0. omp copies the plugin into its own cache.

To update an installed copy, clone the new tag as above, remove the marketplace, add the new clone, and install with `--force`:

```sh
omp plugin marketplace remove hstack
omp plugin marketplace add "/absolute/path/to/new-clone" && omp plugin install hstack@hstack --force
```

Keep the `&&` here too. Without `--force`, `omp plugin install hstack@hstack` fails with `already installed` after the remove and the new clone. Observed on 2026-12-29 with omp 19.8.16: `--force` updated the installed copy from 0.11.1 to 0.12.0.

Then type `/skill:hugues-mode` and the task. Workers run through the `claude` CLI and `agy`, so install and log in to at least one of them. Without either, workers run on your omp session's model, and hStack holds the final review until a Claude or Gemini model can do it.

From any host except an Orca bot chat, a role can also run another vendor's model through omp, such as DeepSeek, but only if you name that model in `.hstack/models.md`, and your provider bills you per token. Observed on 2026-12-27 from Claude Code and omp, and on 2026-12-28 from Antigravity in Orca. Codex is unobserved.

### Install the factory

If the [releases page](https://github.com/hugues-vnsgn/hstack/releases) does not list v0.13.0 yet, use the commands of the [0.12.0 README](https://github.com/hugues-vnsgn/hstack/blob/v0.12.0/README.md).

The factory is one program for a Mac with Apple silicon, or for Linux on x86_64 or arm64. It needs no Python and no `uv`. The Factory run playbook needs it.

#### Requirements

- **macOS:** a Mac with Apple silicon. The program is built for macOS 11 or newer. Live runs were on macOS 27 only. The 104 whole-run tests of 0.11.0 also pass on macOS 15 and 26 at GitHub, with stand-ins for the workers. On an Intel Mac you can try to [build it from source](docs/FACTORY.md#build-from-source), which is unobserved.
- **Linux:** an x86_64 or arm64 processor. The program is static and needs no C library. Only Ubuntu is tested. On 2026-12-30, at GitHub, all crate tests, the 65 tests of the attack suite and the 163 scenarios passed with stand-ins on Ubuntu 24.04 x64, Ubuntu 24.04 arm64 and Ubuntu 26.04 x64. In WSL2 with Ubuntu 24.04, on Windows Server 2025 x64, only the 65 tests of the attack suite were run and passed. Real runs with live workers ran on Ubuntu 24.04 arm64 in a virtual machine. Native Windows is not supported yet. The cage needs `/usr/bin/bwrap` from `bubblewrap`. Still not seen: real workers on x64 or Ubuntu 26.04; crate tests, scenarios, `hstack doctor` and real workers in WSL2; a merge by `hstack merge` from Linux; a download of a Linux release file; and `agy` on a desktop with a password store.
- An authenticated `agy` CLI, `claude` CLI, or both. Each one can run the builder and the verifier.
- An authenticated `gh` CLI, version 2.50.0 or later, for the target GitHub forge account.

#### Install on macOS

If the Python version is installed, [remove it first](docs/FACTORY.md#update-from-031). Then download the program, check it, and unpack it into a folder on your `PATH`, such as `~/.local/bin`:

```bash
cd "$(mktemp -d)" &&
gh release download v0.13.0 --repo hugues-vnsgn/hstack &&
shasum -a 256 -c SHA256SUMS &&
mkdir -p ~/.local/bin &&
tar -xzf hstack-0.13.0-aarch64-apple-darwin.tar.gz -C ~/.local/bin hstack &&
~/.local/bin/hstack --version
```

The last command must print `hstack 0.13.0`. Without `gh`, download both files with `curl`, check the archive, and unpack it:

```bash
cd "$(mktemp -d)" &&
curl -fLO https://github.com/hugues-vnsgn/hstack/releases/download/v0.13.0/hstack-0.13.0-aarch64-apple-darwin.tar.gz &&
curl -fLO https://github.com/hugues-vnsgn/hstack/releases/download/v0.13.0/SHA256SUMS &&
grep "  hstack-0.13.0-aarch64-apple-darwin.tar.gz$" SHA256SUMS | shasum -a 256 -c - &&
mkdir -p ~/.local/bin &&
tar -xzf hstack-0.13.0-aarch64-apple-darwin.tar.gz -C ~/.local/bin hstack &&
~/.local/bin/hstack --version
```

Do not download the program with a browser. It has no Apple developer signature and is not notarized, so macOS may block a copy that a browser saved. macOS does not mark files from `gh` or `curl` that way.

To update, run the same commands with the new version. Observed on 2026-12-29 on macOS 27.2 with `v0.12.0`: the download with `gh` and with `curl`, the check, the unpacking, the start, and the update from 0.11.1. The update from 0.3.1 was observed with `v0.11.0`.

#### Install on Linux

Choose the file for your processor: `hstack-0.13.0-x86_64-unknown-linux-musl.tar.gz` for x86_64, and `hstack-0.13.0-aarch64-unknown-linux-musl.tar.gz` for arm64. If the Python version is installed, [remove it first](docs/FACTORY.md#update-from-031). Then download the files with `curl`, check the archive for your processor with `sha256sum`, and unpack it into `~/.local/bin`. Each command runs only if the one before it worked:

```sh
target="$(uname -m)-unknown-linux-musl"
cd "$(mktemp -d)" &&
curl -fLO "https://github.com/hugues-vnsgn/hstack/releases/download/v0.13.0/hstack-0.13.0-$target.tar.gz" &&
curl -fLO https://github.com/hugues-vnsgn/hstack/releases/download/v0.13.0/SHA256SUMS &&
grep "  hstack-0.13.0-$target.tar.gz$" SHA256SUMS | sha256sum -c - &&
mkdir -p ~/.local/bin &&
tar -xzf "hstack-0.13.0-$target.tar.gz" -C ~/.local/bin hstack &&
~/.local/bin/hstack --version
```

The last command must print `hstack 0.13.0`. A new login session on Ubuntu finds `hstack` by its short name.

Next install the cage and log in. Install `bubblewrap` first:

```sh
sudo apt update
sudo apt install bubblewrap
```

On Ubuntu 24.04, allow `bubblewrap` to make a cage. These are the three commands that `~/.local/bin/hstack doctor` prints:

```sh
sudo apt install apparmor-profiles
sudo cp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
```

Log in to `claude` or `agy`, or both, and to `gh`. Over SSH, `agy` logs in with `--no-browser`:

```sh
claude auth login
agy login --no-browser
gh auth login
```

Then check the setup:

```sh
~/.local/bin/hstack doctor
```

Until a repo config exists, `repos` is `FAIL` (`no *.toml repo configs under ~/.hstack/repos`), and `doctor` also checks `claude`, `agy` and `agy_quota:gemini-4-neon-high`; a CLI you did not install, or an `agy` quota that cannot be read, shows `FAIL` there, while `sandbox` and `sqlite_ledger` must show `PASS`, and the final `doctor: FAIL` is expected.

See [the cage on Linux](docs/FACTORY.md#the-cage-on-linux).

To build the program yourself, follow [Build from source](docs/FACTORY.md#build-from-source).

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

- `hstack doctor [--repo <repo_id>]` checks repo configs, required CLIs (`claude` and/or `agy`), `agy` quota groups, `gh auth token --user <forge_account>`, the sandbox (`sandbox-exec` on macOS or `sandbox` with `bubblewrap` on Linux), and SQLite ledger health.
- `hstack run <spec.md>` runs `INTAKE -> BASELINE_CHECKING -> EXECUTING -> DIFF_GATE -> TIER1_CHECKING -> TIER3_REVIEWING -> VERIFIED` in a fresh clone and sandboxed depth-1 checkout, then stops locally without pushing.
- `hstack status [<run_id>]` lists runs newest-first or prints one run's state, head SHA, PR link, attempts, draft title, and next command. `--watch` and `--json` show the [Factory Board](docs/FACTORY.md#factory-board), which tells a live worker from a dead one.
- `hstack mcp` serves the same read-only board to a chat over stdio MCP.
- `hstack publish <run_id> --sha <head_sha>` verifies preconditions, brackets `git push` and `gh pr create` with persisted `pending_action` intents, and transitions `VERIFIED -> PR_OPENED`.
- `hstack resume <run_id>` reaps orphaned worker process groups, reconciles pending `push`, `pr_create`, or `pr_merge` actions against GitHub, reconciles `PR_OPENED` drift, merges, or closes, and resumes eligible blocked or crashed runs.
- `hstack override-verifier <run_id> --sha <head_sha> --reason <text>` is the owner's command. A builder or coding agent never runs it. It records a single-line human override when a run is `BLOCKED_VERIFIER_UNAVAILABLE`, verifies pinned `spec_sha256`, writes an override PR draft, and transitions the run to `VERIFIED`.
- `hstack merge <run_id> --sha <head_sha>` requires `PR_OPENED`, a passing Tier-3 verdict or matching `override_sha`, matching live `headRefOid`, the run's own pull request, open against the base branch of the run, and at least one check with none of them cancelled, failed or pending, then runs `gh pr merge --squash --match-head-commit=<head_sha>` and records `MERGED` only when GitHub shows it merged.
- `hstack close <run_id> --reason "<text>"` ends a run that the owner will not publish. An agent runs it only on the owner's go-ahead. It moves the run to `ABORTED`, which takes the run off the Factory Board, and deletes nothing.
- `hstack ingest gh <repo_id> <issue_number> [--refresh]` fetches one GitHub issue from the configured repo's `origin`, checks the intake trust gate, writes a work item spec under `<hstack_home>/specs/<repo_id>/`, and prints its path.
- `hstack check-holdout <repo_id> <name> [--base-branch <branch>]` runs a holdout set on the base, alone and with each reference patch, to [prove that the set can pass](docs/FACTORY.md#prove-that-a-set-can-pass). It starts no worker and records no run.

## Security and isolation invariants

- SQLite `STRICT` WAL ledger at `~/.hstack/ledger.db` with `SCHEMA_VERSION = 5`, `foreign_keys = ON`, `synchronous = FULL`, `busy_timeout = 5000`, `0o600` file permissions, and an atomic, one-way migration from v1 to v4 that first keeps a copy of the old ledger. [Way back after an upgrade](docs/FACTORY.md#isolation-and-safety-properties) says how to restore it.
- Per-repo `RepoLock` at `~/.hstack/locks/<repo_id>.lock` (`0o600`, `O_NOFOLLOW | O_CLOEXEC`, a `flock` that never waits) that fails fast on contention.
- Cross-vendor separation enforced by the repo config, SQLite `CHECK` constraints, and insert/update triggers requiring `builder_vendor != verifier_vendor`, unless the repo sets `allow_same_vendor_verifier = true`.
- The `agy` builder runs with `--mode accept-edits --settings '{"permissions":{"deny":["command(*)"]}}' --disable-slash-commands` so shell commands return a tool error instead of aborting the turn.
- The `agy` verifier runs with `--mode plan` inside a fresh empty temporary directory (`cwd`) and fails closed if any `init` event omits `plan` or adds extra slash commands.
- The `claude` verifier runs with read tools only, in a checkout of the head commit that it cannot write to.
- Tier-1 verification runs inside a depth-1 checkout under the system cage: macOS `sandbox-exec`, or `bubblewrap` on Linux. It is default-deny except explicitly configured `sandbox_allow` entries on macOS; Linux accepts the same entries and gives each check its own namespaces.
- Git and `gh` subprocesses receive `GH_TOKEN` per subprocess with `GH_CONFIG_DIR` and `XDG_CONFIG_HOME` stripped, and secrets are redacted before truncation in logs, errors, and events.

See [docs/FACTORY.md](docs/FACTORY.md) for the full operator guide.

## Development

```bash
./scripts/check-all.sh
```

`check-all.sh` needs `uv` and Rust 1.100 or newer. For the Rust program in `crates/` it runs `scripts/check_os_rule.py`, `cargo fmt`, `cargo clippy` and `cargo test`. On macOS and Linux the last one also runs the 163 [scenarios](crates/scenarios/README.md) against the program. For the skills and the scripts it runs `scripts/check_whitespace.py`, `ruff check tests`, `mypy --strict tests`, and `pytest tests` on up to six cores at once.

## License

MIT. See [LICENSE](LICENSE).
