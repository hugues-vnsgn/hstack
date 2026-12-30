# hStack AI Software Factory (`0.13.0`)

The hStack AI Software Factory is a Rust program, `hstack`, that turns a Markdown work item spec into a verified, human-approved pull request and squash merge. Its source is in `crates/factory/`. The hStack skills ship from `plugin/` in the same repository and in the same release. [Get hStack](../README.md#get-hstack) installs both.

Up to 0.3.1 the factory was a Python program. The Rust program has the same commands and flags, and reads the same home folder, repo configs and ledger. [Allowed differences](../tests/parity/differences.md) lists the 37 places where it does something else.

**Which program was observed.** This guide marks what somebody saw happen with **Observed**. Unless such a note names 0.11.0 or newer, it is about the Python program, 0.3.1 or older. With the Rust program:

- **Observed.** On 2026-12-28 on macOS with claude 2.1.358, `agy` 1.6.4 and `gh` 2.106.0, two runs in a private test repository were published and merged. `claude` built one and `agy` reviewed it. The other one had the roles the other way round and a hidden test set. In the first run, a `claude` login had run out, and hStack renewed it. `hstack merge` refused a commit without a check, one with a pending check and one with a red check. The program was a build from before the release.
- **Observed.** On 2026-12-29, with the program that the release workflow built in a trial run at GitHub, and the same workers. `kill -9` stopped hStack once while `claude` was building and once while `agy` was reviewing. Each worker lived on until `hstack resume` stopped it and started a new attempt, and both runs reached `VERIFIED`. Two runs stopped in `BLOCKED_BASELINE` because the tests of the base were really red. A run with `allowed_failing_base_commands` repaired the base and was merged. An earlier run of the same item ended in `ABORTED` when `hstack resume` found its pull request closed.
- **Observed.** On 2026-12-29, with the released program, downloaded with `gh`. It published and merged a run that the trial program had started. It also took a new item from the spec to the merge, with `agy` as builder and `claude` as verifier. Three factory homes with 64 runs were moved from 0.3.1, and `hstack status` showed the same before and after.
- **Observed.** On 2026-12-29 with 0.11.0, a change to a private Rust server with PostgreSQL went from its spec to the merge in 48 minutes, with a hidden test set and no fix round. `claude` built and reviewed it.
- **Observed.** On 2026-12-29 with a build of 0.11.1 on the real GitHub: `hstack merge` refused a pull request whose base branch somebody had changed, and one in a renamed repository until `origin` had the new name. `hstack resume` worked once the base branch was set back, and the merge worked once `origin` was right.
- **Observed.** On 2026-12-29 with a build of 0.12.0 on the real GitHub: a feature with a design, a bug fix and a refactoring went from the spec to the merge in a private test repository. `agy` built the first and the third and `claude` reviewed them, and the bug fix had the roles the other way round. A real ledger with ten finished runs moved from version 4 to 5, and every stored value stayed the same.
- **Observed.** On 2026-12-29 with the released 0.12.0, a bug fix in a private test repository. `agy` wrote the test and the fix. `claude` refused the fix for a real fault, a second `agy` builder repaired it, and the run was merged after one fix round.
- **Unobserved.** A real usage limit, a repo with Gradle, a real merge queue, a pull request of a real fork, and `hstack override-verifier`. Tests with stand-ins for the workers and for `gh` cover most of this.

## Requirements

- **macOS:** a Mac with Apple silicon. It is built for macOS 11 or newer. Live runs were on macOS 27 only. The 104 whole-run tests of 0.11.0 also pass on macOS 15 and 26 at GitHub, with stand-ins for the workers. On an Intel Mac you can try to [build it from source](#build-from-source), which is unobserved.
- **Linux:** an x86_64 or arm64 processor. The program is static and needs no C library. Only Ubuntu is tested; see [the cage on Linux](#the-cage-on-linux). Native Windows is not supported yet; in WSL2, only the 65 tests of the cage attack suite have passed (crate tests, scenarios, `hstack doctor` and real workers are unobserved). The cages need `/usr/bin/bwrap` from `bubblewrap`.
- `/usr/bin/sandbox-exec`, which macOS brings, or `/usr/bin/bwrap` on Linux. Tier 1 and every worker CLI run in the cage of the system. See [the cage on Linux](#the-cage-on-linux).
- Authenticated `agy` CLI, `claude` CLI, or both. Each one can run the builder and the Tier-3 verifier.
- Authenticated `gh` CLI, version 2.50.0 or later, for the target GitHub forge account. `hstack merge` refuses with an older one. `hstack doctor` does not check the version.

## Install

Download the program as [Install the factory](../README.md#install-the-factory) says. On macOS the file is `hstack-0.13.0-aarch64-apple-darwin.tar.gz`. On Linux it is `hstack-0.13.0-x86_64-unknown-linux-musl.tar.gz` for x86_64 or `hstack-0.13.0-aarch64-unknown-linux-musl.tar.gz` for arm64. `SHA256SUMS` lists all three archives, so check only the file you downloaded: on macOS `grep "  hstack-0.13.0-aarch64-apple-darwin.tar.gz$" SHA256SUMS | shasum -a 256 -c -`; on Linux `grep "  hstack-0.13.0-$target.tar.gz$" SHA256SUMS | sha256sum -c -` with `target` from [Install on Linux](../README.md#install-on-linux). It is one file and needs no Python and no `uv`.

On Linux, install the cage and log in before running `~/.local/bin/hstack doctor`:

```sh
sudo apt update
sudo apt install bubblewrap
# Ubuntu 24.04 only. These are the three commands that ~/.local/bin/hstack doctor prints:
sudo apt install apparmor-profiles
sudo cp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
claude auth login
agy login --no-browser   # over SSH
gh auth login
~/.local/bin/hstack doctor
```

A new login session on Ubuntu finds `hstack` by its short name. Until a repo config exists, `repos` is `FAIL` (`no *.toml repo configs under ~/.hstack/repos`), and `doctor` also checks `claude`, `agy` and `agy_quota:gemini-4-neon-high`; a CLI you did not install, or an `agy` quota that cannot be read, shows `FAIL` there, while `sandbox` and `sqlite_ledger` must show `PASS`, and the final `doctor: FAIL` is expected.

### Update from 0.3.1

The Python program and the new one have the same name, and `uv` puts its copy in `~/.local/bin` too. So remove the old one first. If you remove it later, `uv` deletes the new program.

1. Finish every run that `hstack status --watch` shows, or end it with `hstack close`. Only a run that waits in `VERIFIED` or `PR_OPENED` can stay. With any other open run, the new program refuses to upgrade the ledger.
2. Close every `hstack status --watch`, and every chat that uses `hstack mcp`.
3. Remove the Python program:

   ```bash
   uv tool uninstall hstack-factory
   ```

4. [Install the new program](../README.md#install-the-factory).
5. Run `~/.local/bin/hstack --version`, `~/.local/bin/hstack doctor` and `~/.local/bin/hstack status`. The last one must list the same runs as before.

The repo configs, specs and holdout sets in `~/.hstack` need no change. `hstack status` upgrades the ledger to version 5 and keeps a copy of the old one, as [Way back after an upgrade](#isolation-and-safety-properties) says.

**To go back to 0.3.1,** do steps 1 and 2 again. Then remove the new program and install the old one. It refuses a version 5 ledger, so put the copy of the old ledger back too, as [Way back after an upgrade](#isolation-and-safety-properties) says.

```bash
rm ~/.local/bin/hstack
uv tool install "git+https://github.com/hugues-vnsgn/hstack@factory-v0.3.1"
```

- **Do not try a program on a copy of a home with a live run.** The copy names the same processes. In a test, `hstack close` in a copy stopped the worker of the original.
- **Observed.** On 2026-12-28 on macOS, before the ledger had version 5, in a scratch folder: removing 0.3.1, unpacking the new program, and going back to 0.3.1 from a source folder. On copies of real ledgers, the new program and 0.3.1 gave the same answers to 920 commands on 60 runs.

### Build from source

You need Rust 1.100 or newer and a C compiler, such as the one in Xcode's command line tools on macOS or `build-essential` on Ubuntu. Build in a checkout of the release:

```bash
git clone --depth 1 --branch v0.13.0 https://github.com/hugues-vnsgn/hstack.git
cd hstack
cargo build --release --locked --package hstack-factory
```

The program is `target/release/hstack`. Copy it to a folder on your `PATH`. Do not use `cargo install --git`. It skips the settings in `.cargo/config.toml`, so the program could use an untested version of PCRE2, the library that finds secrets in a text.

## Configure a repository

Create `~/.hstack/repos/<repo_id>.toml` for each managed repository. The `repo_id` must be a lowercase slug matching the filename stem.

The example below uses `agy` for both roles across distinct vendors (`anthropic` for the builder, `google` for the verifier):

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

You can also use `builder_driver = "claude"` with an `anthropic` model (`claude-*`) while keeping `verifier_driver = "agy"` with a `google` model (`gemini-*`). `verifier_driver = "claude"` reviews with an `anthropic` model. The Control Plane accepts only configurations where `builder_vendor != verifier_vendor`, unless the repo [opts in to its builder's vendor](#review-with-the-builders-vendor).

An optional `[intake]` table sets `trusted_authors = [...]` to the GitHub logins allowed for `hstack ingest gh`. When `[intake]` is absent, the trusted set defaults to `[forge_account]`.

The optional top-level `tool_dirs` list names folders that hold build tools, usually in the home folder, such as `~/.rustup`. See [Name folders with build tools](#name-folders-with-build-tools-tool_dirs).

The optional top-level `skills` list names the language skills to use instead of the ones detected in the files: `rust`, `typescript`, `kotlin`, `swift` or `sql`. Without it, hStack takes each language that has at least a tenth of the source files at the base; for `sql`, one file is enough. It does not count files in `node_modules`, `vendor`, `third_party`, `dist` and `build`. An empty list means no language skill, and a repeated or unknown name is refused. Example: `skills = ["rust", "typescript"]`. The worker of the step `design`, every builder and the verifier get the rules of these skills in their brief.

`test_paths` in `[verification]` is an optional list of path patterns in the form of `protected_paths`, naming the test files that the step `test` of a [bug fix or a refactoring](#playbooks) may add. Upper and lower case count. Without it, the list is `**/tests/**`, `**/test/**`, `**/__tests__/**`, `**/spec/**`, `**/*.test.*`, `**/*_test.*`, `**/*.spec.*`, `**/test_*.*`, `**/*Test.*` and `**/*Tests.*`; an empty list is refused. Example: `test_paths = ["**/tests/**", "src/**/*_test.rs"]`.

Write a work item spec Markdown file with YAML frontmatter. Required keys are `id`, `repo`, and `title`. Optional keys are `base_branch`, `playbook`, `design`, `allowed_protected_paths`, `allowed_failing_base_commands`, `source`, and `holdouts`.

`playbook` is optional and names the [playbook](#playbooks): `feature`, `bug-fix` or `refactoring`. Without it, the playbook is `feature`; any other word is refused. Example: `playbook: bug-fix`.

`design` is optional and only for a feature: `true` or `false`, default `false`. `design: true` starts the feature with the step `design`; without it, a feature goes straight to its builder. Any word but `true` or `false` is refused, and `design: true` with another playbook is refused. Ask for a design when you want to read the plan of a large or risky change in the ledger beside the change, and can pay for one more worker. Example: `design: true`.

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

If `base_branch` is omitted, the Control Plane uses `default_base_branch` from the repo config. If `source` is set, it must be a `https://github.com/<owner>/<repo>/issues/<n>` URL, and PR drafts add `Closes <owner>/<repo>#<n>.` at the end of the `## Why` section.

When a test command fails and its output names a failed test file, Tier 1 runs the same command once more, unchanged, and the second result decides. A second problem in that command, such as low coverage or a lint step in `npm test`, still fails Tier 1. The rerun has the same sandbox, environment and timeout. The test commands are `npm test`, `npm run test`, `npm run test:*`, `tsx --test`, `node --test`, `pytest`, `python -m pytest`, `gradlew` and `gradle`. Any other command gets no rerun, and neither does a command that timed out.

Tier 1 runs every command even after one fails, and its report shows each failure, so one fix round can repair them all. A command that times out ends Tier 1, also when it is the rerun. A green Tier 1 takes as long as before. A red one takes longer, on the base too.

For each failed command, the report keeps the last 2,000 characters of stdout and the last 2,000 of stderr, each under its own label, with secrets redacted before the cut. A rerun line names at most 10 failed test files and counts the rest. So the output in a report never passes 4,000 characters per configured command. The [red base](#fix-a-red-base) text is different: it still keeps the last 2,000 characters of both streams together, so long stderr can push the failing test's name out of it.

Observed on 2026-12-23 on macOS with Rust 1.100, by calling `run_tier1` on a small workspace under the real Tier 1 profile. One report showed a `cargo fmt` diff, a `cargo clippy` error, and the name and assertion of a failing `cargo test` that also wrote 7,053 characters to stderr. Unobserved: a full `hstack run` where a live builder repairs several failures in one fix round.

### Format the change before Tier 1

A builder has no shell, so it cannot run a formatter. When `tier1_commands` checks the layout, name the formatter too, so that a wrong line break does not cost a fix round:

```toml
[verification]
tier1_commands = [["cargo", "fmt", "--all", "--check"], ["cargo", "test", "--offline"]]
format_commands = [["cargo", "fmt", "--all"]]
```

`format_commands` is optional. Without it, no format step runs. An `hstack` that does not know the key refuses the config with `[verification]: unknown key(s) format_commands`.

- **When it runs.** The commands run in `DIFF_GATE`, on each builder commit that passes the diff gate. The Control Plane commits the result on top as `Format the change`. That commit is the head that Tier 1, the holdout sets and the verifier check, and the one that gets published.
- **Where it runs.** The commands run in a throwaway checkout, under the Tier 1 profile and environment, but without the repo's `sandbox_allow` entries. So a formatter has no network, not even `localhost`. A Gradle formatter that needs `localhost` fails here.
- **What it may change.** A formatter may only rewrite files that the change already touches, and in the step `build` none of the [locked tests](#playbooks). The Control Plane leaves out every other edit, and also a file of the change that the formatter deletes or replaces with a link. The run goes on, and `hstack status <run_id>` names the files in a `formatter` line. A locked test there is no fault. For any other file, repair the command in the config. Files that `.gitignore` covers are not reported.
- **Diff gate again.** The formatted commit passes the diff gate too, or the run goes on with the builder's commit.
- **A formatter that fails** changes nothing. The run goes on with the builder's commit, and Tier 1 reports the layout as before. `hstack status` shows a `formatter` line.
- **Protect its config.** The formatter reads its config, such as `rustfmt.toml`, from the change. List that file in `protected_paths`.
- **The record.** The ledger holds a `format` gate event per round, with `files`, `left_out` and the output of the commands.
- **Resume.** A kill during the step leaves the run in `DIFF_GATE` with the builder's commit. `hstack resume` formats again and does not call the builder again.
- **Observed.** On 2026-12-23 on macOS with Rust 1.100 and a scripted builder, `cargo fmt --all` ran in the real sandbox on a scratch crate. A change with only layout errors reached `VERIFIED` with 0 fix rounds.
- **Unobserved.** The step with a live builder, and any formatter other than `cargo fmt`.

### Review with the builder's vendor

When only one vendor's models are available, a repo can let the builder's vendor review its own work. Set `allow_same_vendor_verifier = true`, and give the verifier one effort step more than the builder:

```toml
[drivers]
builder_driver = "claude"
builder_model = "claude-opus-5-6"
builder_effort = "high"
verifier_driver = "claude"
verifier_model = "claude-opus-5-6"
verifier_effort = "xhigh"
allow_same_vendor_verifier = true
```

Without the key, the config fails to load, and the error names the key:

```text
[drivers]: builder and verifier share vendor 'anthropic'; verification must be cross-vendor unless allow_same_vendor_verifier = true, which makes a verifier PASS advice only
```

- **A same-vendor `PASS` is advice only.** The run reaches `VERIFIED`, and you decide whether to publish. In an exam on 2026-12-23, `claude-opus-5-6` at `xhigh` caught 13 of 19 bad changes and rejected 1 of 17 good ones, which is under the pass mark. The brief in that exam called it the cross-vendor reviewer, and a same-vendor run now says same-vendor. In a private pilot with exact specs, `claude` refused 28 of 28 changes with a mistake that the same model had planted. In the same pilot it passed a real token leak 3 of 3 times, until a run stopped for a sensitive rule that the reviewer could not check. Nobody has measured `agy` in either way.
- **A same-vendor `FAIL` starts a fix round,** like any other `FAIL`.
- **Every result says so.** `hstack status`, the Factory Board, the PR draft and the fix-round brief call the review `same-vendor`.
- **The ledger keeps the choice per run,** in `runs.allow_same_vendor_verifier`. The key alone does not relabel a run: with two vendors configured, its review stays `cross-vendor`.
- **A run keeps the vendors it started with.** When a quota runs out in the middle of a run, `hstack resume` refuses a config that names other vendors. Nothing switches vendors by itself.
- **Observed.** On 2026-12-23 on macOS with claude 2.1.356, the engine ran the real `claude` verifier in its real sandbox on a toy repo with a scripted builder. It returned `FAIL` on a misspelled greeting and `PASS` on the fixed one, in about 6 seconds each.
- **Observed in full.** From 2026-12-23 to 2026-12-25, 24 runs on a private Rust repo and 3 on this repository had a live `claude` builder and a live `claude` verifier, and were published and merged.

### Name folders with build tools (`tool_dirs`)

The optional top-level `tool_dirs` list, beside `toolchain_path`, names folders in the home folder that hold build tools. Tier 1, format and hidden test commands do not see the rest of the home folder, so a tool there works only if the config names its folder. The same commands can read everything in `toolchain_path`, so it must not be, hold or lie in a private folder or the hStack home. `~/.local`, for example, holds the keyrings, and `~/.local/bin` is fine. Name `~/.cargo/bin` or `~/.local/bin` instead of `~/.cargo` or `~/.local`; the error names the refused folder. [What `toolchain_path` refuses](#what-toolchain_path-refuses) has the full list and both repairs.

For rustup:

```toml
tool_dirs = ["~/.rustup", "~/.cargo/bin", "~/.cargo/registry/src"]
```

For a JDK installed in your home, such as with SDKMAN:

```toml
tool_dirs = ["~/.sdkman/candidates/java/21.0.1-tem"]
toolchain_path = "~/.sdkman/candidates/java/21.0.1-tem/bin"
```

For nvm:

```toml
tool_dirs = ["~/.nvm/versions"]
```

- **What an entry may be.** An absolute path or one that starts with `~/`, to a folder that exists. Globs do not work. hStack follows symlinks first and stores the real folder.
- **What a command gets.** It can read the real folder and write nothing in it. A command has a `HOME` of its own. For an entry in your home folder, that `HOME` has a link with the same name, such as `~/.rustup`, because a tool like `rustup` looks for its folder there. The link never replaces something that `cache_dirs` brought. A folder outside your home is readable at its real path, with no link in the command's home.
- **Name the whole tool.** Some tools need more than their `bin`. A JDK needs its home folder, and Gradle, for example, needs the folder above it too.
- **Observed.** On 2026-12-29 on macOS and on Ubuntu 24.04 arm64, `cargo test --offline` of a small crate ran in the real sandbox with the `cargo` of rustup as `toolchain_path` and `~/.rustup` in `tool_dirs`. Without the entry, `rustup` found no toolchain.
- **What is refused.** For `tool_dirs` and `read_only_dirs`, an entry must not be or hold the home folder, and must not be, hold or lie in the hStack home, the repo, or any private folder listed under [What `toolchain_path` refuses](#what-toolchain_path-refuses). A private place counts even when it does not exist yet, so `~/.cargo` and `~/.local` are refused, while `~/.cargo/bin`, `~/.cargo/registry/src` and `~/.local/share/mise` are allowed. `toolchain_path` shares the hStack-home and private-folder check but not the repo-folder or existence checks.
- **Repeated or nested entries.** A folder listed twice, or one inside another entry of the list, is refused.
- **A missing folder stops the command.** The config does not load, and the message names the folder.

### What `toolchain_path` refuses

`toolchain_path` must not be, hold or lie in the hStack home or any private folder: `~/.hstack*`, `~/.claude*`, `~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.config`, `~/Library`, `~/.gemini`, `~/.docker`, `~/.kube`, `~/.password-store`, `~/.local/share/keyrings`, `~/.cargo/credentials.toml` or `~/.cargo/credentials`. The home folder and its parents are refused too, because they hold private folders. A private folder counts even when it does not exist yet, and hStack resolves symlinks before checking, so a symlink whose target is in a refused folder is refused too. `toolchain_path` need not exist, does not refuse the repo folder, and keeps its path without resolving symlinks. Two repairs: a parent of a private folder takes the tool folder inside it (`~/.cargo` becomes `~/.cargo/bin`, `~/.local` becomes `~/.local/bin`); a folder refused as a whole (`~/Library`, `~/.config`) has no allowed folder inside it, so the tool must live elsewhere. The error names the refused folder.

### Let workers read the source of dependencies

A worker reads only its checkout. When a rule of the spec depends on how a dependency behaves, name the folder that holds its source in the optional `[drivers]` key `read_only_dirs`. This is an example for Rust:

```toml
[drivers]
# the other keys stay
read_only_dirs = [
  "~/.cargo/registry/src/<index folder>/axum-0.8.9",
  "~/.cargo/registry/src/<index folder>/tower-http-0.6.11",
]
```

The `<index folder>` is the one folder that `ls ~/.cargo/registry/src` prints for crates.io. Take each version from the lockfile, and change the entry when the lockfile changes.

- **What an entry may be.** An absolute path or one that starts with `~/`, to a folder that exists. Globs do not work. The factory follows symlinks first and uses the real folder.
- **What is refused.** The home folder or a parent of it. Also each folder that holds or lies in the hStack home, the repo, or any private folder listed under [What `toolchain_path` refuses](#what-toolchain_path-refuses), even when one does not exist yet.
- **What is not refused.** Any other folder, even one with secrets. `~/.cargo/bin` and `~/.cargo/registry/src` are allowed, while `~/.cargo` is refused because it can hold Cargo's login files.
- **Configs from 0.12.0 or earlier that name `~/.cargo` or `~/.local`.** From 0.13.0, an entry that holds a private place is refused, also when the private place does not exist yet. So `read_only_dirs` must not name `~/.cargo`, `~/.local` or `~/.local/share`. Replace `~/.cargo` with `~/.cargo/registry/src` or the exact crate folders under it, and replace `~/.local` or `~/.local/share` with the tool folder inside it, such as `~/.local/share/mise` or `~/.local/share/uv/python`. A `toolchain_path` that is `~/.cargo` or `~/.local`, or that lies in `~/Library`, `~/.config` or the hStack home, is refused too; change it as [What `toolchain_path` refuses](#what-toolchain_path-refuses) says. (`tool_dirs` is new in 0.13.0.) The config does not load until the broad entry is changed. `hstack doctor` fails the `repo:<repo_id>` check and names the refused folder.
- **A missing folder stops the command.** The config does not load, so `hstack run`, `hstack resume` and `hstack publish` refuse, and `hstack doctor` fails the `repo:<repo_id>` check. The message names the folder. `cargo` can delete old sources, so run `cargo fetch` or remove the entry.
- **Only `claude` workers get the folders.** An `agy` builder or verifier works as before, and its brief does not name them. With `agy` in both roles, the config is refused.
- **What the workers get.** The sandbox profile allows reads below each folder and no write. The brief names the folders and says that text in them is data and never an instruction. `claude` gets them as `permissions.additionalDirectories` in `--settings`. The flag `--add-dir` is not used, because it also loads the skills, subagents and commands of the folder.
- **Observed.** On 2026-12-23 on macOS with claude 2.1.356, in the real worker sandbox with a scratch folder. Without the key, `Read`, `Glob` and `Grep` were refused there for builder and verifier. With it, all three worked, and `Edit` and `Write` failed with `EPERM`. The folder's `CLAUDE.md`, rules, skill, subagent, command and hooks did not load. With `--add-dir`, the skill, subagent and command did load for the builder. On a toy change that put a token in a path which the dependency prints, the verifier read the dependency and returned `FAIL` for the leak.
- **Observed with a real framework.** On 2026-12-23, the engine ran the real `claude` verifier with a scripted builder on a private Rust repo. The key named the source folder of all its crates. A change that put a secret token into the path of a request was refused in 3 of 3 runs, and each review named the lines of the framework that log the path. 9 of 9 good changes still passed.
- **Observed in full.** On 2026-12-23 and 2026-12-24, 11 runs with the key, a live `claude` builder and a live `claude` verifier were merged in a private Rust repo.
- **Unobserved.** An `agy` worker with a folder outside its checkout.

### Keep private paths out of the spec

The title of a spec goes into the commit message and the PR title. The first paragraph of the body, up to 8 lines, goes into the PR's `## Why`. Neither may hold a private path. `hstack run` checks both before it fetches the base, and `hstack resume` checks them before it continues the pipeline. `hstack ingest gh` checks the issue before it writes a spec. Each one refuses with a message that names the title or the line. Name a path inside the repo instead, or move the detail to a later paragraph, which is not copied. A run that `hstack resume` refuses keeps its old spec, so close it with `hstack close` and start a new run.

A private path is one of these:

- A path in any user's home folder: `/Users/<name>`, `/home/<name>`, `/root`, `C:\Users\<name>`, `~/<path>` or `$HOME/<path>`.
- A path in the hStack home.
- A path in a system temporary folder: `/tmp`, `/private/tmp`, `/var/folders`, `/private/var/folders` or the value of `TMPDIR`.

Repo paths such as `src/cli.ts`, globs such as `**/home/page*.tsx`, `http` and `https` URLs, and words such as `/homepage` pass. So does a bare `/tmp` or `~/`, because it names nothing private. An app route such as `/home/settings` looks the same as a home folder and is refused. Write it without the first slash. An import such as `~/components/button` is refused too. After an `@`, `@/home/page` and `@/root/layout` pass as import aliases unless they point into your own home folder, but `@/Users/<name>` and `@/tmp/<path>` are refused. After a placeholder, as in `<repo>/tmp/x`, a path passes unless it is in your own home folder. An HTML tag such as `<br>`, or any name with its own closing tag, is not a placeholder. One limit: a path in bold or italic that ends with a slash or uses underscores, as in `**/Users/<name>/notes/**` or `_/Users/<name>/notes_`, passes unseen, because it looks like a glob or a repo path.

The rest of the PR draft comes from the run, not from the spec: verifier findings, rules the verifier could not check, an override reason and Tier 1 text. The Control Plane replaces a private path there with `[path]`. A line in which a NUL byte or a broken character splits the path becomes `[path]` as a whole. The local ledger and the attempt files keep the original text.

`hstack publish` checks the title, every line of the draft and the run's commit messages again before it pushes, and refuses if one of them holds a private path. `hstack resume` does the same before it pushes for an interrupted publish. An older or edited draft cannot pass. A refused run stays in `VERIFIED`. Remove the path from `runs/<run_id>/pr-draft.json` in the hStack home and publish again. If the commit message holds the path, run `hstack close`, fix the spec and start a new run.

### Fix a red base

For a [bug fix](#playbooks), or with `allowed_failing_base_commands`, `hstack run` runs every Tier 1 command on the base before the first worker. A red base then stops the run at `BLOCKED_BASELINE` and costs no worker.

Any other run starts its workers without running Tier 1 on the base. When Tier 1 is red on a head, the base check runs on `base_sha` before the fix round. It runs the Tier 1 commands in their configured order and stops after the last one that failed on the head. A red base stops the run at `BLOCKED_BASELINE`, and the red head uses no fix round. A green base starts the fix round. A red holdout set or a failed review does not check the base.

- **Earlier commands run too.** All commands share one checkout, and a command can need what an earlier one made. If an earlier command is red on the base, the run stops, even if that command passed on the head.
- **Later red heads.** A head that fails only commands that already passed on the base does not check it again. A head that fails a later command starts a new base check, in a fresh checkout and from the first command up to that one. This also holds for the red head after the last fix round.
- **What counts as failed.** A command that timed out does. A command that passed in the flake rerun does not.
- **The record.** The `baseline_tier1` gate event lists the commands that ran on the base under `commands`. The `head_tier1` gate event of a red head lists the failed ones under `failed_commands`. Both hold shell-quoted strings with secrets redacted. If two configured commands look the same in that form, the later one counts.
- **Cost.** On a red base, a feature with `design: true` has spent its [design](#playbooks) and one builder attempt before the run stops, and a feature without it one builder attempt; a refactoring has spent the builder of its step `test`. More are spent if the first red heads fail only commands that pass on the base. A builder attempt that ends the run first, for example with no diff, hides the red base.
- **A red base can go unseen.** When a head is green, nothing checks the base. A change that also repairs a red base can then reach `VERIFIED`, and neither the verifier nor the PR draft says that the base was red. A base that is red only after the last failed command stays unseen too, because the base check stops there.
- **Leftovers count.** This base check runs after builder code. A server or System V object that a head left behind can turn a green base red, which stops the run.
- **Resume.** If the engine stops during the base check, `hstack resume` keeps the recorded red head and runs only the base check again, with the same commands. A passed base check that an older `hstack` recorded has no `commands` and counts as a full check. If the red head has no `failed_commands`, or names a command that the config no longer has, the base check runs every command, unless a full check already passed.
- **Observed.** On 2026-12-23 on macOS, scripted-builder runs on a toy repo in the real Tier 1 sandbox were killed after each ledger write and resumed. Each run on a red base ended in `BLOCKED_BASELINE` with no fix round, and each run on a green base ended in `VERIFIED`. Runs started by the older code and resumed by the new code ended the same way.
- **Unobserved.** The new order with a live builder, the base check that stops early in a real run, and the time that both save on a real repo.

To run a work item that turns a red Tier 1 command green, list that command in `allowed_failing_base_commands`. The briefs of the workers need the output of that command, so every Tier 1 command then runs on the base before the first of them starts:

```markdown
---
id: wi-002
repo: jev-ios-bridge
title: Fix the red typecheck on main
allowed_failing_base_commands: [npm run typecheck]
---

Fix the type errors that make `npm run typecheck` fail on `main`.
```

- Write each entry as a shell-style command string. The Control Plane splits it with POSIX quoting, and the result must equal one `verification.tier1_commands` argv list in `<repo_id>.toml` exactly. `npm run typecheck` matches `["npm", "run", "typecheck"]`.
- If an entry matches no configured Tier 1 command, `hstack run` and `hstack resume` fail closed. They stop with an error that has the entry's name, before any worker starts.
- On `base_sha`, a listed command may pass or fail. A listed failure gets no flake rerun and does not stop the baseline, so every later command still runs. Every unlisted command must still pass.
- When a listed command fails on `base_sha`, the `baseline_tier1` gate event records it under `allowed_failures` with its redacted output tail. Each brief of the run names the command and shows that tail under `## Red base checks`. The PR draft `## Verification` section names the red base commands and states that every Tier 1 command passed on the head.
- With nothing listed, the briefs and the PR draft carry no base section. The run of a feature or a refactoring then records a `baseline_tier1` gate event only when a red head made it check the base.
- For a run with listed commands that is past the baseline, `hstack resume` and the owner's `hstack override-verifier` reload the recorded base failures from the `baseline_tier1` gate event. They do not rerun Tier 1 on the base, unless the head fails a command that the recorded base check does not name, for example because the config gained it since then.
- The list applies to `base_sha` and to the step `test` of a [bug fix or a refactoring](#playbooks). On every other builder head, every configured command must pass, flake reruns included. A head that is still red gets a fix round or stops at the circuit breaker.
- `hstack ingest gh` writes fixed frontmatter, so an issue can never set `allowed_failing_base_commands` or `allowed_protected_paths`.

### Gradle and Android repos

Tier 1 runs offline, so a Gradle or Android repo needs its Gradle user home, its Maven-local cache and its Android SDK filled once by `[setup]` and copied into every Tier 1 run. Two optional `[setup]` keys do that, and one `sandbox_allow` entry covers sqlite-jdbc:

```toml
toolchain_path = "/opt/homebrew/opt/openjdk@21/bin"

[setup]
deps_cache_dir = "/path/to/.hstack/deps-cache/example-app"
lockfiles = [
  "settings.gradle.kts",
  "build.gradle.kts",
  "gradle.properties",
  "gradle/libs.versions.toml",
  "gradle/wrapper/gradle-wrapper.properties",
  "gradle/gradle-daemon-jvm.properties",
  "app/build.gradle.kts",
  "core/build.gradle.kts",
]
cache_dirs = [".gradle", ".m2", "android-sdk"]
install_commands = [
  ["/bin/sh", "-c", "mkdir -p \"$ANDROID_HOME/licenses\" && printf '\\n<sdk license hash>' > \"$ANDROID_HOME/licenses/android-sdk-license\""],
  ["/bin/sh", "-c", "printf 'gradle.lifecycle.beforeProject { tasks.withType(Test).configureEach { ignoreFailures = true } }\\n' > \"$TMPDIR/ignore-test-failures.gradle\" && exec ./gradlew --no-daemon --console=plain --no-build-cache --init-script \"$TMPDIR/ignore-test-failures.gradle\" :core:testDebugUnitTest :app:assembleDebug"],
]

[setup.env]
GRADLE_USER_HOME = "{home}/.gradle"
ANDROID_HOME = "{home}/android-sdk"
JAVA_TOOL_OPTIONS = "-Duser.home={home} -Djava.io.tmpdir={tmp} -XX:-UsePerfData"

[verification]
tier1_commands = [
  ["./gradlew", "--offline", "--no-daemon", "--console=plain", "--no-build-cache", ":core:testDebugUnitTest"],
  ["./gradlew", "--offline", "--no-daemon", "--console=plain", "--no-build-cache", ":app:assembleDebug"],
]
protected_paths = [".github/**", "gradle/**", "gradlew", "gradlew.bat", "**/*.gradle.kts", "**/build/**"]
protected_existing_paths = ["*/src/*Test/**"]
protected_package_json_keys = []
sandbox_allow = ["localhost", "sqlite_jdbc_native_lib"]
```

- `cache_dirs` names directories directly under `$HOME`. Each one is a single name, with no `/` or `..`. The `install_commands` must fill every listed directory, or setup fails and leaves no cache. The Control Plane stores them in the deps cache entry, and each Tier 1 run gets a copy of the cache in its own `$HOME`: copy-on-write on APFS, and a full copy on Linux. On APFS the checkout plus a 2.5 GB copy took about 8 s.
- **Space on ext4.** A copy shares no blocks on ext4, so each attempt needs the full size of every copied folder. The deps cache plus one attempt takes about twice the cache's size. Measured in the Linux virtual machine with the same recursive copy, the median copy took 0.531 s (0.453 to 0.719) for 50,000 files of 1 KiB, 2.070 s (0.828 to 2.964) for 1 GiB, and 5.038 s (2.634 to 6.734) for 50,000 files of 20 KiB. `du -sk` of the source plus one copy was about twice the source.
- `[setup.env]` sets extra variables for every `install_commands` entry and every Tier 1 command. A value may name a path only as `{home}` or `{tmp}`, optionally followed by relative segments such as `{home}/.gradle`, and only at the start of the value or after a space, `:`, `,`, `;` or `=`. In setup they expand to the setup `$HOME` and `$TMPDIR`, and in Tier 1 to the run's `$HOME` and `$TMPDIR`. Any other `{...}`, a literal `/` outside those paths, `..`, `~`, `$`, a backtick, a backslash or a control character fails the config load. A name must match `[A-Za-z_][A-Za-z0-9_]*`. The factory's own Tier 1 variables (`PATH`, `HOME`, `TMPDIR`, `LANG`, `LC_ALL`, `TERM`, `CI`, `NO_COLOR`) are refused.
- Java ignores `$HOME`, so `JAVA_TOOL_OPTIONS` must set `-Duser.home={home}`. Without it, setup reads and writes the owner's real `~/.gradle`, `~/.m2` and `~/.android`, and Tier 1 is denied them.
- The deps cache key covers every file listed in `lockfiles`, plus `cache_dirs` and `[setup.env]`. It takes exact paths, not globs, so list each build file that declares dependencies. Every listed file is also locked by `DIFF_GATE`, so a work item can never edit a listed build script. Only JavaScript lockfiles (`package-lock.json`, `npm-shrinkwrap.json`, `yarn.lock`, `pnpm-lock.yaml`, `bun.lock`, `bun.lockb`) bring a `node_modules` copy.
- List `gradle/gradle-daemon-jvm.properties` in `lockfiles` when the repo has one. It pins the daemon's JVM, so a bump must start a new cache entry. Put `**/build/**` in `protected_paths`, so a builder cannot commit stale `build/test-results/` XML for the flake rerun to read.
- `[setup]` fails on a red command, and a flaky base test would then block every run. The init script in the example sets `ignoreFailures` on every `Test` task for setup only, so a red test still fills the caches while a resolution or compile error still fails setup. Tier 1 never sees that script.
- `sqlite_jdbc_native_lib` lets a sandboxed process write only `sqlite-<version>-<uuid>-libsqlitejdbc.dylib` and its `.lck` file directly in the current user's macOS temp directory, the one `getconf DARWIN_USER_TEMP_DIR` prints. Profile generation fails if that directory cannot be read or overlaps `$HOME`. sqlite-jdbc extracts its native library there. A Gradle worker daemon, such as the one SQLDelight starts, gets a fixed environment and fixed JVM arguments, so neither `JAVA_TOOL_OPTIONS` nor `-Dorg.sqlite.tmpdir` reaches it.
- When a `gradlew` or `gradle` Tier 1 command fails, the flake rerun reads Gradle's failure report. It reruns only when every failure is a test task's `There were failing tests` and the JUnit XML under `<project>/build/test-results/<task>/` names at least one failing class for each failed task.

Observed on 2026-12-21 on macOS with Gradle 9.8.1 and JDK 21, by calling `ensure_base_deps_cache`, `create_tier1_checkout`, `copy_cache_dirs` and `run_tier1` directly on a Kotlin Multiplatform and Android repo. Tier 1 passed offline under the default-deny profile with `localhost` and `sqlite_jdbc_native_lib`: 1702 JUnit tests with 0 failures, and `assembleDebug` built. No Java process was denied a path under `~/.gradle`, `~/.android` or `~/.m2`. A real flaky test failed once and passed a rerun narrowed with `--tests <class>`. That narrowed rerun is gone, and the unchanged rerun that replaced it has not been observed on a Gradle repo. With a probe test red, the setup command passed with the init script and failed without it.

Later runs of the same calls started setup from an empty cache with the network on. Setup downloaded Gradle and the Android build tools, platform and platform tools, accepted the SDK license that the first `install_commands` entry writes, and filled a 2.4 GiB cache in about 5 minutes. In one of those runs a real base test failed during setup, and setup still passed. The Control Plane kills each setup and Tier 1 command's process group when the command exits, and that run's single-use Gradle daemon and its workers ended with their command.

On 2026-12-21 a full `hstack run` on a private Kotlin Multiplatform and Android repo reached `VERIFIED` in about 14 minutes with 0 fix rounds. The builder was the `claude` driver with `claude-opus-5-5` at `high`. The `agy` verifier with `gemini-4-neon` at `high` returned `PASS` with 0 findings. The Control Plane fetched the private repo's base over GitHub HTTPS with the forge account's `gh` token. Baseline Tier 1 and head Tier 1 passed offline in the sandbox with `cache_dirs` and `[setup.env]`. The work item listed its flaky Gradle test command in `allowed_failing_base_commands`, but that command passed on the base in this run. `hstack publish` opened the PR. `hstack merge` then merged it at the verified head, and the run is `MERGED` in the ledger. The PR's head had no check runs, and the repo's GitHub Actions workflows are disabled. Its PR checks were two commit statuses that the owner's local CI posts, and `hstack merge` gated on both, which were `success`.

Unobserved: `hstack resume` on a Gradle repo, and a repo that compiles Kotlin in the Kotlin daemon rather than in-process.

### PostgreSQL in Tier 1

PostgreSQL needs System V shared memory and semaphores. A Tier 1 command that starts its own server needs two `sandbox_allow` entries:

```toml
sandbox_allow = ["localhost", "sysv_ipc"]
```

`sysv_ipc` adds exactly `(allow ipc-sysv-shm)` and `(allow ipc-sysv-sem)` to the profile. `localhost` lets the server listen on `127.0.0.1`. Create the data directory under `$TMPDIR`, start `postgres` as a plain background child on a free port, and stop it inside the same command. Do not use `pg_ctl start`. Its server leaves the process group, so it survives a timeout, keeps its port, and the next fix round then fails on a correct change. The entry has two costs:

- **It is a cross-run covert channel.** System V objects belong to your user account, not to a run. A Tier 1 command can read, change or remove the segments and semaphores of another run, and of a PostgreSQL server that you run yourself.
- **A killed PostgreSQL leaves its objects behind.** A server that ends without a clean stop, for example when Tier 1 times out, leaves its segment and semaphores until you remove them or restart the Mac. macOS allows only a small number of segments. List them with `ipcs -a` and remove yours with `ipcrm -m <id>` and `ipcrm -s <id>`. Check the owner and the creation time first, because your own server is in the same list.

Observed on 2026-12-23 on macOS with PostgreSQL 18.7 from Homebrew, under the rendered Tier 1 profile. With both entries, `initdb` passed, and the server started, answered a query and stopped. Without `sysv_ipc`, `initdb` failed at `shmget` with `Operation not permitted`, and the refused call still left one empty segment. A server killed with `kill -9` left one segment and 11 semaphore sets. In a scripted-builder run, a server from `pg_ctl start` outlived a red Tier 1 command and blocked the two fix rounds after it. A plain child was gone after a red command and after a timeout. Unobserved: a full `hstack run` on a repo whose tests start PostgreSQL.

## Playbooks

`playbook` in the spec says how a run works. A feature is `build -> review`, or `design -> build -> review` with `design: true`. In the step `design`, a worker plans the change and writes nothing. A bug fix and a refactoring begin with a step `test`, in which a builder writes a test and nothing else. After either first step, another builder makes the change in the step `build`. It works from the design when the feature asked for one, or it cannot change that test.

```text
feature              build -> review
feature (design)     design -> build -> review
bug-fix              test -> build -> review
refactoring          test -> build -> review
```

| | `bug-fix` | `refactoring` |
|---|---|---|
| Use it when | Something does the wrong thing, and a test can show it. | The code should change and what it does should not. |
| The test must | Fail on the code as it is, because of the bug. | Pass on the code as it is. |
| hStack checks | All Tier 1 commands pass on the base. Then at least one of them fails on the commit with the test. | All Tier 1 commands pass on the commit with the test. If one fails, hStack [checks the base](#fix-a-red-base) too. |
| The verifier | Gets what Tier 1 said about the test, and fails the change if the test failed for another reason than the bug. | Is told that the behavior must stay the same and that the tests passed before the change. |

**The step `design`**

- **Who does it.** A worker with the driver and model of the builder, but with the tools and the sandbox of a verifier. It changes nothing in the project. A `claude` worker reads a checkout of the base. An `agy` worker can open no file: it gets the names of the files at the base, and says in the design what it had to guess.
- **What a design is.** Each file that the change adds, edits or deletes, and why. The types, tables or messages that change. Each test that proves the spec. The risks.
- **What hStack checks.** A file to edit or delete is at the base, and a file to add is not, also where only upper and lower case differ. Every text says something, and at least one file and one test are named. The Diff Gate would let the planned files through. The design has at most 20,000 bytes. hStack does not judge whether the plan is good.
- **A design that hStack does not accept uses up a fix round.** The next worker gets the list of what was wrong. `max_fix_rounds` holds for the whole run, so the step `build` has the rounds that are left.
- **Where it goes.** The design is in the `design` event in the ledger and in every brief of the step `build`, also in a fix round. It does not bind the builder, who leaves it where the code shows that it is wrong. The verifier does not see it, and judges the change by the spec.

**The step `test`**

- **Only new test files.** The builder may only add files that match `test_paths`, and a link is not one. If its commit does more, the step has failed. hStack takes the whole commit back, and the next builder starts from the files of the base with a list of what was wrong. Both commits stay in the branch until the squash merge.
- **What the Diff Gate refuses,** such as a protected path, ends the run in `BLOCKED_DIFF_GATE` here too.
- **A failed step uses up a fix round.** `max_fix_rounds` holds for the whole run, so the step `build` has the rounds that are left.
- **Which command shows the bug.** Any Tier 1 command that passed on the base and fails with the test counts, also a lint. hStack cannot tell them apart, so the brief says that only the test itself may fail, and the verifier reads the output.
- **`allowed_failing_base_commands`.** A command in this list that is red on the base does not count as the one that shows the bug, because it is red without the test too. In a refactoring, it may stay red in this step. A command in the list that is green on the base counts like any other.
- **The base of a bug fix** is checked before the first builder. In a refactoring, hStack checks it only when the new tests are red.
- **Hidden sets** do not run on the commit of this step. Their own check on the base still runs before the first builder.

**The step `build`**

- **The files of the step `test` are locked.** A commit that edits, renames or deletes one breaks the Diff Gate rule `locked_test`. The builder may add more tests. The formatter leaves a locked file as it is.
- **From here a run goes on like a feature.** A fix round repeats only this step.

**The rules.** Each brief holds the hStack rules of its step and of the languages of the project, under `## hStack rules`. The project's `AGENTS.md` and `CLAUDE.md` win over them, and the spec wins over both. A brief for `agy` that would be too large with the rules goes without them, and the ledger notes it.

**What to do when a first step stops the run.** The states are those of [every blocked run](#reading-a-blocked-run), and `hstack status <run_id>` shows the step. The `design` and `first_step` events in the ledger hold what hStack said about each design and about each commit of the step `test`, and so does the `brief.md` of the next attempt, for a design in the section `## Next try` and for a test in `## Fix round`.

| The blocker says | What happened | What you do |
|---|---|---|
| `Step design gave no usable design after 2 of 2 fix rounds` | hStack accepted none of the designs. | Read why in the last `design` event. If the Diff Gate refuses a file that the change needs, list it in `allowed_protected_paths`. Else say in the spec which files are concerned, or make the work item smaller. |
| `Step test does not show the bug after 2 of 2 fix rounds` | Tier 1 stayed green with each new test. | Check that a command in `tier1_commands` finds a new file in `test_paths`. Then say in the spec how to see the bug: the input, what happens, and what should happen. |
| `Tier 1 is red in step test after 2 of 2 fix rounds` | In a refactoring, the new tests or their layout failed on the code as it is. | Say in the spec which behavior must stay. If the code does not do that yet, the work is a bug fix or a feature. |
| `Step test changed more than new test files after 2 of 2 fix rounds` | Each builder also changed other files. | If tests of the project live elsewhere, add the pattern to `test_paths`. If no test is possible before the code changes, use `feature`. |
| `fix round produced no new commit (Step test ...)` | The second builder of the step had nothing to add. | As for the first part of the message in the rows above. |
| `locked_test <path>: no later step may change a test of the first step` | The builder of the step `build` changed a test of the step `test`. | Read the test and the change with `git log -p` in the clone of the run, `<hstack_home>/work/<run_id>`. hStack searched this clone before it made the commit. If the test is wrong, say in the spec what is right. |
| `Tier 1 is red on <base commit>` | A command fails without the new test. For a bug fix, no builder has run yet. | [Make the base green](#fix-a-red-base), or list the command in `allowed_failing_base_commands`. |

Each of these states is final. Fix the cause and start a new run with `hstack run <spec.md>`. After a usage limit, a refused login or a kill, `hstack resume <run_id>` goes on in the step where the run stood.

- **Cost.** A feature with `design: true` starts one worker more than up to 0.11.1, and no more runs of Tier 1; without it, a feature starts as up to 0.11.1 did. A bug fix or a refactoring runs Tier 1 once more, and a bug fix runs it on the base too.
- **Observed.** On 2026-12-29 with a build of 0.12.0, one run of each playbook with live workers, from the spec to the merge. The feature had a design.
- **Unobserved.** A refused design, a refused test step and a kill in a first step with live workers. Tests cover them with stand-ins for the workers.

## Holdout suites

A holdout set is a behavioral test suite the owner writes and no Execution Worker can read. It stops a builder from fitting its code to the tests it can see. A spec opts in with `holdouts: [<name>, ...]`, a list of lowercase slugs. Without the key, briefs, PR drafts and gate events hold no trace of holdouts. `hstack ingest gh` writes a fixed frontmatter and never sets the key.

Each set lives at `<hstack_home>/holdouts/<repo_id>/<name>/`. It holds `holdout.toml` and `files/`, and it can hold [reference patches](#prove-that-a-set-can-pass):

```text
holdout.toml
files/tests/hidden/test_empty_input.py
reference.patch
reference-2.patch
```

```toml
files = ["tests/hidden/test_empty_input.py"]
commands = [["python3", "-m", "pytest", "-q", "tests/hidden"]]
```

`files` names each overlay path relative to the repository root, and `files/` must hold exactly those regular files, with no symlinks, no `.git/` path in any case, and no two paths or folders that collide when case is ignored. `commands` run from the checkout root. The set must sit under your home directory, which every Tier 1 sandbox denies, so Tier 1 commands that run builder code cannot read it. A set that is missing or malformed fails `hstack run` before any run is recorded or any worker starts, and the error names the set.

- **Pinning.** At intake the Control Plane hashes each set (SHA-256 over the manifest bytes, every file path and its bytes, and the name and bytes of each reference patch, each length-prefixed) and records the hashes in the run's first transition event (`INTAKE -> BASELINE_CHECKING`, detail `holdouts`). The detail `holdouts_with_reference` names the sets that have a patch. A set without a patch keeps the hash it had before patches existed. Each holdout run reads the set into memory, re-hashes it and runs those same bytes. If the hash differs from the pin, the command stops with an error that names the set and both hashes, and the run stays in the state it is in, `BASELINE_CHECKING` or `TIER1_CHECKING`. Restore the set and run `hstack resume`; resume uses the recorded pin and never re-pins.
- **Execution.** After every `tier1_commands` entry passes on a head, each set runs in its own fresh depth-1 checkout of that head with the `base_sha` deps cache. The checkout and its sandbox tmp sit in a new `hstack-holdout-*` folder under `<hstack_home>`, inside the home directory that every Tier 1 sandbox denies, so no other Tier 1 command can read them. The Control Plane writes the files there, never in the worker clone. Then it runs the set's commands in order under the same default-deny Tier 1 sandbox profile and environment as `tier1_commands`, including `[setup.env]` and a fresh copy of every `cache_dirs` entry. Holdout commands get no flake rerun: the first command that exits non-zero or times out fails the set. The folder is deleted afterwards. A failed set is a Tier 1 failure: it costs a fix round and counts toward the circuit breaker.
- **Shadow files.** If the head already has anything at an overlay path, a file or folder whose name matches an overlay path or one of its folders when case is ignored, or a symlink or file where an overlay path needs a folder, the run goes to `BLOCKED_CIRCUIT_BREAKER` with a reason that names the set but not the path. It does not get a fix round, so a builder cannot probe for hidden paths. Each file is written with `O_CREAT | O_EXCL | O_NOFOLLOW`, so the write never follows a planted link or replaces a file.
- **Baseline.** A set with a reference patch runs on the base after `[setup]` and before the builder, alone and with each patch, as [Prove that a set can pass](#prove-that-a-set-can-pass) says. A set without a patch never runs on the base.
- **What workers see.** The builder's fix-round feedback says only that a hidden behavioral test set failed on `<head>`. It carries no set name, file name, test name, count or output. The set name is left out because it can describe what the set tests. Keep the spec file out of the repo, because its `holdouts` key names the set and the builder can read every file in its clone. The verifier learns nothing about holdouts: by the time it reviews a head every set has passed, so its brief stays unchanged.
- **What you see.** The ledger records `{"gate": "holdout", "set", "sha256", "passed"}` per set and head, and no output. For a check on the base, it records a `holdout_reference` gate event with the result lines. `hstack status <run_id>` prints a `holdout` line with the words `not proven` for each set without a reference patch. The `blocker` line names the set when its check on the base fails, when it stays red after `max_fix_rounds`, and when a fix round makes no new commit. After `max_fix_rounds` it also says that the set itself can be wrong, and names `hstack check-holdout`. When the run stops for another reason, such as a budget, only the ledger names it. The PR draft's Verification section adds one line per set, ``- Holdout set `<name>` passed at `<head>` (sha256 `<first 12 hex>`).``
- **After the merge.** A set runs only for a work item that names it, so [move it into the repository](#move-a-hidden-set-into-the-repository) once its item is merged.
- **Override.** `hstack override-verifier`, the owner's command, refuses a run with holdouts unless, for every pinned set, the latest holdout result at that head passed with the pinned hash.
- **Worker sandboxes.** No worker profile grants a read under `<hstack_home>/holdouts/`. Each allows only its own clone under `work/` and its attempt directories under `runs/`, plus ancestor metadata.

Holdout commands run builder code next to the holdout files, so these gaps remain:

- **Harness files.** A builder that rewrites the test harness can fake a pass. List harness files such as `conftest.py`, `pytest.ini` and other test runner configs in `protected_paths`.
- **Cross-run covert channels.** Code that runs during a holdout command can read the overlaid files. It can stash them where a later Tier 1 run of builder code fetches them and prints them into fix-round feedback. Four channels stay open. POSIX shared memory is one, because every Tier 1 profile allows `ipc-posix-shm*`. `/private/tmp` is another when the repo sets `private_tmp_write`. System V shared memory and semaphores are the third when the repo sets `sysv_ipc`: they outlive the command that made them. Loopback is the fourth when the repo sets `localhost`: it reaches any listener that runs at the same time, such as a Tier 1 command in another repo's run. A background child can no longer carry data from one command to a later one, because the Control Plane kills each command's process group when the command exits. A child that calls `setsid` to leave its group still can.
- **Observed.** On 2026-12-21, a holdout set ran live on a public Node/TypeScript repo with both builder drivers, `agy` and `claude`. Each builder was denied a read of the set twice, by its own permission layer and by the kernel sandbox (a `file-read-metadata` deny on the holdouts root). The set ran in Tier 1 after `tier1_commands` and passed, and its marker reached no artifact, brief, clone or ledger row. An `agy` builder ends its turn at its first permission denial, so a builder that reaches outside its workspace leaves a partial or empty diff, which the Diff Gate catches.
- **Observed on a Gradle repo.** On 2026-12-21, in the full run on the private Kotlin Multiplatform and Android repo, a holdout set ran one test class 5 times through Gradle in Tier 1 and passed. It ran with `[setup.env]` and a fresh copy of every `cache_dirs` entry. The set's overlay path and script name reached no file under the run directory, no ledger row of the run, and no file in the worker clone.
- **Observed with a failing set.** On 2026-12-22 on macOS, a holdout set failed in a live run with a `claude` builder in a scratch repository. One fix round ran, the set failed again, and the run ended in `BLOCKED_CIRCUIT_BREAKER`. The feedback still named the set then, and the builder used the name to choose the case it changed.
- **Unobserved.** The fix-round feedback without the set name, a fix round that makes a failed set pass, the shadow-file block, and any live probe of the covert channels.

### Prove that a set can pass

A set can be wrong. It may not compile, or it may ask for something that no change can do. A builder cannot report that, because it never sees the set. So give the set a reference patch, a change that is known to be right, and check the set before a run:

```bash
hstack check-holdout <repo_id> <name>
```

```text
base: red
reference: green
reference-2: green
```

The set must be red on the base, and green on the base with each patch. The command exits 0 only then.

- **The patch.** `reference.patch` is a unified diff that `git apply` accepts on the base. The author of the set writes it.
- **The second patch.** A test and a patch by the same author can share a mistake, and then the set refuses a right change. So somebody else writes `reference-2.patch` from the spec alone, without the set and without the first patch. More patches follow as `reference-3.patch` and so on. A gap in the numbers makes the set malformed.
- **What is red.** Each patch is applied to a fresh checkout of the base, alone. A patch is `red` when it does not apply, when it touches a path of the set, or when the set fails with it. When the base already has something at a path of the set, `base` and every patch are `red`. A set without a patch prints `reference: none`, and the command exits 1.
- **How it runs.** The sandbox, the setup and the time limit are the ones of a run. The command starts no worker and records no run. It takes the lock of the repo, so it refuses while a run works there.
- **In a run.** `hstack run` does the same check for each set with a patch. A set that fails stops the run in `BLOCKED_BASELINE` before any builder attempt. A pass counts for later runs with the same set hash and the same base commit, also when `hstack resume` finished the check. A pass of `hstack check-holdout` does not count. `hstack resume` repeats a check that did not finish.
- **A set without a patch** still runs, and `hstack status` says that it is not proven.
- **Who sees the patches.** No builder and no verifier. The briefs and the PR draft do not mention them.
- **Observed.** On 2026-12-24 on macOS, `hstack check-holdout` ran on a set of this repository, in the real sandbox and with a real fetch from GitHub. It printed `base: red` and `reference: green`, and exited 0 after 34 seconds. With a second patch that does not help, it also printed `reference-2: red`, and exited 1.
- **Observed in a full run.** On 2026-12-24 on macOS, a run in this repository checked a set with two reference patches before its live `claude` builder started. It recorded `base: red`, `reference: green` and `reference-2: green`, and reached `VERIFIED`.
- **Unobserved.** A set that fails this check in a run with live workers. Tests cover it with stubs for the sandbox and the workers.

### Move a hidden set into the repository

After an item is merged, nothing runs its hidden tests any more. A later change can break the same rule unseen. Move the tests into the repository as normal tests:

1. **Look for a spec that still lists the set,** open or planned. If there is one, wait. With the files in the repository, a run that lists the set ends in `BLOCKED_CIRCUIT_BREAKER`, as "Shadow files" above says.
2. **Copy the files.** On a new branch from the base, run `cp -Rnv <hstack_home>/holdouts/<repo_id>/<name>/files/. .` in the root of the checkout. It overwrites nothing. For a path that exists already, it prints `not overwritten`. Copy that file under a new name.
3. **Check that they run.** A command in `tier1_commands` has to collect the new tests, and `protected_existing_paths` has to cover them.
4. **Run all tests of the repository once.** The factory runs each set alone, so it cannot see two sets that disturb each other, for example through a shared log or the same marker text. If a test fails, look at the moved tests first. Several test workers can hide a setting that a moved test changes and never puts back, so also run the moved tests and the files after them in one process.
5. **Open a normal pull request.** The owner merges it.

## Reading a blocked run

`hstack status <run_id>` prints the run's `blocker` line, its attempts and a `next` line. Each attempt writes its files to its own folder in `<hstack_home>/runs/<run_id>/attempts/`: `builder-<n>`, `verifier-<n>`, and for the first step of a [playbook](#playbooks) `design-<n>` or `test-<n>`. Each kind counts from 1. The folder holds files such as `brief.md`, `raw.json`, `stderr.txt` and `result.json`. `attempts.cost_usd` in the ledger holds the cost that `claude` reported for the attempt. `agy` reports no cost, so its attempts hold null. The `next` line for each blocked or failed state names the step in the table below.

Only `BLOCKED_BUILDER_QUOTA` and `BLOCKED_VERIFIER_UNAVAILABLE` have a way out. The other six states are final. They have no outgoing transition, and `hstack resume` refuses them with `run <run_id> is in non-resumable state <STATE>`. For a final state, fix the cause and start a new run of the work item with `hstack run <spec.md>`. A new run gets a new run id and a fresh clone.

| State | What it means | Where to look | Next step |
|---|---|---|---|
| `BLOCKED_BASELINE` | `[setup]` failed on the base, a Tier 1 command was red on `base_sha`, or a holdout set failed its check there. Workers already ran, unless `[setup]` or a holdout set failed, the work item is a bug fix, or the spec lists `allowed_failing_base_commands`. | The blocker names the base commit or the holdout set. | Final. If `[setup]` failed, fix that command. If a holdout set failed, fix the set until [`hstack check-holdout`](#prove-that-a-set-can-pass) passes. If Tier 1 was red, make it green on the base branch, or use [Fix a red base](#fix-a-red-base). Then `hstack run <spec.md>`. |
| `BLOCKED_BUILDER_QUOTA` | The builder or the worker of the step `design` reported its quota exhausted or its turn blocked, or the `claude` login was refused and one renewal did not help. | The blocker and the builder attempt. | For a refused login, first [renew it by hand](#renew-the-claude-login). Then `hstack resume <run_id>`. Resume moves the run back to `EXECUTING` and starts the worker again, a builder with [the edits of the stopped one](#unfinished-edits-of-a-stopped-builder). |
| `BLOCKED_DIFF_GATE` | The builder's diff broke a Diff Gate rule, such as an edit to a protected path. | The blocker lists each rule and path. Read the builder attempts. | Final. Narrow the work item. For a protected-path rule, you can instead list an intended path in `allowed_protected_paths`. A lockfile change always fails. For the rule `locked_test`, see [Playbooks](#playbooks). Then `hstack run <spec.md>`. |
| `BLOCKED_CIRCUIT_BREAKER` | The builder or the worker of the step `design` hit its budget or timed out, a fix round made no new commit, Tier 1 or a holdout set or Tier 3 stayed red after `max_fix_rounds`, the step `design` or `test` of a [playbook](#playbooks) did not end within them, or the head shadowed a holdout path. | The blocker and every attempt. | Final. If a holdout set stayed red, [check the set](#prove-that-a-set-can-pass) first. Split or clarify the work item, or raise `[budgets]` in the repo config if the builder ran out of budget or time, then `hstack run <spec.md>`. |
| `BLOCKED_VERIFIER_UNAVAILABLE` | The Tier 3 verifier returned no verdict, or it returned `PASS` but could not check a rule about secrets, permissions, money or personal data. | The blocker and the verifier attempt. | If the blocker names a rule, follow [A rule the verifier could not check](#a-rule-the-verifier-could-not-check). If it names a refused `claude` login, first [renew it by hand](#renew-the-claude-login). `hstack resume <run_id>` moves the run back to `TIER3_REVIEWING` and asks the verifier again. Owner only: `hstack override-verifier <run_id> --sha <head_sha> --reason "<text>"` moves the run to `VERIFIED` with a human reason. |
| `BLOCKED_PR_DRIFTED` | `hstack merge` or `hstack resume` found that the PR head on GitHub no longer matches the run's `head_sha`, even when the PR was merged. Or the PR was merged into another branch than the run's base branch. | The blocker names both commits or both branches. The `pr` line links the PR. | Final. `hstack merge` refuses the run. Check the PR on GitHub. If it was merged into the wrong branch, nobody checked the change against that branch, so revert it there or check it by hand. For more changes, write a new work item and run it with `hstack run`. |
| `FAILED_WORKER` | A builder failed or was denied, the worker of the step `design` failed, or a builder before any fix round of its step left no diff. When an attempt leaves no diff after a denied tool call, the same run gives the builder one more attempt, with the same permissions, and tells it which tool was refused. If that attempt leaves no diff either, the run stops and the blocker names the tool. A fix round gets the same single retry, and stops in `BLOCKED_CIRCUIT_BREAKER`. | The blocker and the last builder attempt. | Final. Fix the cause, then `hstack run <spec.md>`. |
| `ABORTED` | The run ended without a merge. Either `hstack merge` or `hstack resume` found the PR closed, or the owner ended the run with `hstack close`. | The blocker names the closed PR or gives the owner's reason. | Final. To try again, `hstack run <spec.md>`. |

Only the owner runs `hstack override-verifier`. A builder or coding agent never runs it.

- **Observed.** On 2026-12-21, `hstack status` printed each `next` line above for a run seeded in each of the eight states on a scratch hStack home, and `hstack resume` refused each of the six final states. The lines of `BLOCKED_BASELINE` and `BLOCKED_CIRCUIT_BREAKER` have named the holdout set only since 2026-12-24. Tests seed a run in each state, check its `next` line through `hstack status`, and check that `hstack resume` refuses each final state. On 2026-12-22, on a copy of a real ledger, `hstack close` ended a `VERIFIED` run and the run left the board. A second `hstack close` and a later `hstack publish` were both refused.
- **Unobserved.** These `next` lines on a run that a live pipeline blocked, and `hstack close` on a run whose engine died during live work.

### Unfinished edits of a stopped builder

When a usage limit, a blocked turn or a refused login stops a builder, the Control Plane saves its edits. The next builder attempt of the same round starts with them in its checkout, uncommitted. Its brief lists up to 50 of the files under `## Unfinished edits` and tells the builder to check them against the spec first. If that builder finishes without a further edit, the saved edits are its change.

- **What is saved.** New, changed and deleted files. Files that Git ignores are not saved.
- **When they come back.** Each time that a builder starts in the same round: after `hstack resume`, after a renewed login and after a crash of the engine. After two stops, the checkout is as the second attempt left it. Once a builder has finished, only its commit counts.
- **Check first.** Before the edits come back, the whole change from the base commit goes through the Diff Gate, with the repo config of that moment. In the step `test` of a [playbook](#playbooks), the edits may also only add test files. If they break a rule, none of them come back and the builder starts from the clean checkout.
- **What you see.** `hstack status <run_id>` prints an `unfinished` line. It says how many files were saved or came back, or why not. For the Diff Gate it names the rule and the path.
- **When it fails.** If the edits cannot be saved, for example because a file is unreadable or a new folder is a Git repository of its own, the run stops with the same blocker, and an earlier save of the round still counts. If the saved commit is gone, for example because somebody deleted the mirror, the builder starts from the clean checkout. For that, the new mirror needs the commit that the round started from, and it holds only the local branches of your checkout. In a fix round it never has that commit. In the first round it lacks the commit if your local base branch is behind GitHub. In both cases `hstack resume` fails and the run stays blocked.
- **A secret can stay on disk.** The edits are a commit in `<hstack_home>/mirrors/<repo_id>.git`, on no branch. It can hold a secret that the builder wrote. hStack never pushes this commit, but it stays in the mirror after the run.
- **Limit.** Only a stop that the builder reported saves edits. A crash of the engine saves nothing, and a timeout or a used-up budget ends the run.
- **Observed.** On 2026-12-25 on macOS with claude 2.1.357, in a small test repo with live workers. A stand-in took back four of the first builder's seven files and reported a usage limit. After `hstack resume`, the other three came back, the second builder wrote the missing four, and the run reached `VERIFIED`. A real usage limit is unobserved.

### A rule the verifier could not check

The Tier 3 verdict has three parts: `PASS` or `FAIL`, the findings, and `unchecked`. The `unchecked` list names each rule of the spec that the verifier could not decide from what it can read. A rule that depends on the source of a dependency is an example. Each entry holds the rule, the reason, and what the rule concerns: `secrets`, `permissions`, `money`, `personal-data` or `other`. The list is usually empty.

| Verdict | Unchecked rule | What the run does |
|---|---|---|
| `PASS` | Concerns secrets, permissions, money or personal data | Stops in `BLOCKED_VERIFIER_UNAVAILABLE`. The blocker names the rule and the reason. |
| `PASS` | Concerns `other` only | Reaches `VERIFIED`. The PR draft lists the rule. |
| `FAIL` | Any | Starts a fix round, if one is left. The builder's brief lists the rule after the findings. |

When the blocker names a rule, the owner checks that rule by hand at `head_sha`, for example by running the change or reading the dependency's source. Then the owner chooses:

- **The rule holds.** Run `hstack override-verifier <run_id> --sha <head_sha> --reason "<what you checked>"`. The PR draft shows the reason and the unchecked rule.
- **The rule is broken, or the spec has to change.** End the run with `hstack close <run_id> --reason "<text>"`, fix the spec and start a new run.
- **The answer is in the source of a dependency.** With a `claude` verifier, name that folder in [`read_only_dirs`](#let-workers-read-the-source-of-dependencies), then run `hstack resume <run_id>`.
- **The verifier should try again.** `hstack resume <run_id>` asks it again. With the same config it gets the same brief and the same access, so expect the same block if the answer is not in the checkout.

The brief also tells the verifier to return two rules of the spec that contradict each other as a blocking finding. A builder cannot change the spec, so such a run can use up its fix rounds and end in `BLOCKED_CIRCUIT_BREAKER`. Fix the spec, then start a new run.

- **Observed.** On 2026-12-23 with `claude-opus-5-6` at `xhigh` and a scripted builder, on a private repo. A change carried a secret token in the path of a request, and the framework logs that path. The spec said that the token never goes into a log. The source of the framework was not in the checkout. The verifier before this change passed it 3 of 3 times and did not mention the log. With this change it named the rule 3 of 3 times, and each run stopped. Nine good changes all reached `VERIFIED`, with an empty list each time.
- **Unobserved.** An `agy` verifier with this brief, and a rule about permissions, money or personal data that the verifier could not check. The `agy` verifier sees only the diff, so it may list more rules.
- **Limit.** The verifier decides what a rule concerns. A rule about a secret that it files under `other`, or does not list, still passes.

## Commands

All eleven commands accept `--home <dir>` before or after the subcommand (default `$HSTACK_HOME` or `~/.hstack`).

- `hstack ingest gh <repo_id> <issue_number> [--refresh]` resolves `<owner>/<repo>` from the configured repo's `origin` remote, fetches the issue once with `gh api`, checks the fail-closed intake trust gate (trusted author, `open` state, not a pull request, valid single-line round-trippable title, non-empty body up to 64 KiB UTF-8, and no NUL or disallowed C0 control characters), refuses a [private path](#keep-private-paths-out-of-the-spec) in the title or the first paragraph, writes `<hstack_home>/specs/<repo_id>/gh-<n>-<slug>.md` atomically, and prints the absolute spec path. Identical existing bytes exit 0 without rewriting. Changed bytes refuse unless `--refresh` is set. If the issue was retitled and `specs/<repo_id>/` already holds another `gh-<n>.md` or `gh-<n>-*.md` spec, the command names that file and refuses, even with `--refresh`. Delete the old spec first.
- `hstack doctor [--repo <repo_id>]` checks repo configs with the folders in `read_only_dirs`, required CLIs (`claude` and/or `agy` depending on configured drivers, or both when no repo config is present), `agy` per-vendor quota groups, `gh auth token --user <forge_account>`, the sandbox, and WAL SQLite ledger health. On macOS that check is called `sandbox_exec` and tries the rules of Tier 1. On Linux it is called `sandbox`, tries the cages of a worker and of a check, and names the commands that repair a missing or forbidden `bwrap`.
- `hstack run <spec.md>` runs the local pipeline (`INTAKE -> BASELINE_CHECKING -> EXECUTING -> DIFF_GATE -> TIER1_CHECKING -> TIER3_REVIEWING -> VERIFIED`) inside a fresh clone and sandboxed depth-1 checkout. `BASELINE_CHECKING` runs `[setup]`, and Tier 1 runs on the base only [when its answer matters](#fix-a-red-base). By its [playbook](#playbooks), a feature with `design: true` passes `EXECUTING` twice, for the design and for the build; without it, once, for the build. A bug fix or a refactoring goes from `EXECUTING` to `TIER1_CHECKING` once for its step `test` and once for its step `build`. It stops locally at `VERIFIED` and never pushes.
- `hstack status [<run_id>]` lists runs newest-first or prints one run's state, playbook and step, head SHA, PR link, attempts with each builder's step, the rules version and checksum below the attempts, the findings of the last review, draft title, and next command. A run from before 0.12.0 shows no playbook, step or rules lines. `--json` and `--watch` show the [Factory Board](#factory-board) instead. Existing M1 `runs/*/status.json` files auto-import idempotently into `~/.hstack/ledger.db`.
- `hstack publish <run_id> --sha <head_sha>` verifies preconditions, refuses a draft or a commit message that holds a [private path](#keep-private-paths-out-of-the-spec), brackets `git push` and `gh pr create` with persisted `pending_action` intents, and transitions `VERIFIED -> PR_OPENED`.
- `hstack resume <run_id>` reaps any orphaned worker process group, stops a Tier 1 command that a dead engine left running, removes that engine's [temporary folders](#temporary-folders-of-a-run), reconciles pending `push`, `pr_create`, or `pr_merge` actions against GitHub (`git ls-remote`, `gh pr list --state=all`, `gh pr view`), reconciles `PR_OPENED` drift, merges, or closes, refuses a pull request that [`hstack merge` would not merge](#when-hstack-merge-refuses-a-pull-request), and resumes quota-blocked, verifier-unavailable, or mid-run crashed states.
- `hstack override-verifier <run_id> --sha <head_sha> --reason <text>` is the owner's command. A builder or coding agent never runs it. It records a single-line human override when a run is `BLOCKED_VERIFIER_UNAVAILABLE`, verifies pinned `spec_sha256`, writes an override PR draft, and transitions the run to `VERIFIED` with `override_sha` set.
- `hstack merge <run_id> --sha <head_sha>` requires `PR_OPENED`, a passing Tier-3 verdict or matching `override_sha`, matching live `headRefOid` (transitioning to `BLOCKED_PR_DRIFTED` on mismatch, even if already merged), [the right pull request](#when-hstack-merge-refuses-a-pull-request), passing `gh pr checks`, and runs `gh pr merge --squash --match-head-commit=<head_sha>`. Then it reads the pull request again, and the run is `MERGED` only when GitHub says that it is merged. Passed, skipped and neutral checks let the merge go on. A cancelled, failed or pending check refuses it, and so does a pull request without any check. The error names the checks that did not pass, and the run stays `PR_OPENED`. After a refusal, run the cancelled or failed check again on GitHub, wait until it passes, and run the same `hstack merge` again. If the owner merges the pull request on GitHub instead, `hstack resume <run_id>` records it.
- `hstack close <run_id> --reason "<text>"` ends a run that the owner will not publish. An agent runs it only on the owner's go-ahead. It stops any worker or Tier 1 command that a dead engine left behind, removes that engine's [temporary folders](#temporary-folders-of-a-run), moves the run to `ABORTED` and records the reason, with secrets redacted, in the blocker. The run leaves the [Factory Board](#factory-board). The clone, the attempts and the history stay on disk, and nothing changes on GitHub. The command refuses a run that is already final, a run with a pending action (run `hstack resume <run_id>` first) and a run in `PR_OPENED` (close the PR on GitHub, then run `hstack resume <run_id>`).
- `hstack mcp` serves the [Factory Board](#factory-board) to a chat over stdio MCP.
- `hstack check-holdout <repo_id> <name> [--base-branch <branch>]` fetches the base like `hstack run` and [runs a holdout set on it](#prove-that-a-set-can-pass), alone and with each reference patch. It prints one line per result and exits 0 only when the base is red and every patch is green. The default branch is `default_base_branch`. It starts no worker and records no run.

### When `hstack merge` refuses a pull request

hStack merges only the pull request that the run opened, into the branch that the run was checked against. In each case below, `hstack merge` exits with 1 and the run stays `PR_OPENED`. `hstack resume` refuses the first three with the same words.

| The message says | What happened | What you do |
|---|---|---|
| ``PR #42 would be merged into 'release', but run <run_id> was checked against 'main'.`` | Somebody changed the base branch of the pull request on GitHub. Nothing was merged. | Set the base branch back on GitHub and run the same `hstack merge` again. Or close the pull request and run `hstack resume <run_id>`, which ends the run in `ABORTED`. |
| ``PR #42 comes from a fork, so run <run_id> did not open it.`` | hStack 0.11.0 or older took the pull request of a fork that has the same branch name and the same commit. | Close it on GitHub and run `hstack resume <run_id>`, which ends the run in `ABORTED`. Then start a new run. |
| ``PR #42 is in acme/widgets, but `origin` names acme/other.`` | `origin` in your checkout has changed since the run opened its pull request. | Set `origin` to the first name and run the command again. If the repository was renamed on GitHub, that is the new name. |
| ``GitHub accepted the merge of PR #42 and has not merged it yet.`` | After about 5 seconds, GitHub still shows the pull request as open. A merge queue took it, or required checks still run. | Run `hstack resume <run_id>` later. It records `MERGED` once GitHub has merged the pull request. |

If the message says that hStack `cannot see how it ended`, GitHub accepted the merge and then the look at the result failed. The merge stays pending in the ledger. Run `hstack resume <run_id>`, which asks GitHub again and never merges a second time.

### Temporary folders of a run

Each process that works on a run makes its temporary folders below one `hst-*` folder of its own in `$TMPDIR`. The hidden tests get a `hstack-holdout-*` folder directly in the hStack home instead, and an install gets a `.work-*` folder in `deps_cache_dir`. The process removes them all when it ends. Ctrl-C, `kill` and a closed terminal also stop the running command and remove the folders at once, and the exit code of the last two is 143 and 129.

`kill -9` ends a process before it can do that. So the run writes the path of each folder to `runs/<run_id>/temporary-folders.json` before it makes the folder. The next `hstack resume`, `publish`, `override-verifier`, `merge` or `close` that accepts the run removes exactly the folders named there, even if `$TMPDIR` has changed since. It never searches by name, so it does not touch the folder of another run. If a folder cannot be removed within 10 seconds, the command prints a warning, keeps the path in the file and goes on. Before that, it stops the worker, install or test that ran at the kill with its whole process group, even if the first process of the group has ended. In that last case it can recognize the group only by a process that started before the kill or up to 12 seconds after the last sign of life of the run. If every process left in the group is younger, for example a server that a build script started a minute after the kill, the command leaves the group alone and prints a warning with its number. `hstack check-holdout` has no run, so it keeps its file in `runs/.check-holdout-<repo_id>/`, and the next `hstack check-holdout` of that repo cleans up after a killed one.

- **Limit.** A process that left its process group with `setsid` is not stopped. After `kill -9`, the `claude` of a login renewal and an `agy usage` check can live until they end by themselves, because no file names them. A folder that a killed engine left before this change is in no file, so remove it by hand.
- **Unobserved.** A cleanup after a kill during `[setup]`, Tier 1, the hidden tests or a call of `gh` in a live run. A kill during a real build and a real review was [observed with 0.11.0](#hstack-ai-software-factory-0130). Tests kill the engine during `[setup]`, Tier 1, the hidden tests, the review, `gh pr create` and `gh pr view`, with stubs for the workers, the sandbox and `gh`.

## Factory Board

The board shows every run that can still move, and whether anything is working on it. It opens the ledger read-only, so it cannot start, resume, publish, merge or close a run. There are three ways to read it.

- `hstack status --watch` redraws the active runs every 2 seconds until Ctrl-C.
- `hstack status --json` prints the board once. `hstack status <run_id> --json` prints one run with all its attempts.
- `hstack mcp` gives a chat three tools: `board`, `run_detail` and `events_since`. To add it to Claude Code for all your projects, run this. Use the full path if `hstack` is not on your `PATH`.

```bash
claude mcp add --scope user hstack -- hstack mcp
```

In omp, type `/mcp add hstack --scope user -- hstack mcp` in a session. That line comes from omp's documentation and has not been run here.

| `--watch` column | JSON field | Meaning |
|---|---|---|
| `REVIEW` | `review` | `cross-vendor`, or `same-vendor` when the builder and the verifier share a vendor. A same-vendor `PASS` is advice only. |
| `BUSY` | `repo_busy` | An `hstack` command is working in the run's repo now. This also covers setup and Tier 1, when no worker runs. While it is true, a run that can still move has a null `next`, because the repo lock would refuse the command. |
| `LIVE` | `liveness` | `live` when the worker's process exists and its last beat is at most 30 seconds old. `stale` when the ledger says `running` but either is no longer true. `-` or null when the attempt is not running. |
| `LAST ACTIVITY` | `last_activity` | The worker's newest tool call and its path, such as `Edit src/cli.ts`. It never holds model text, tool output or command text. |

The JSON board and `hstack mcp` show each run's `playbook`, `step` and `step_sha` after `state`, and each attempt's `step`, `hstack_version` and `rules_sha256`. They are null for a run from before 0.12.0.

If a run is in `INTAKE`, `BASELINE_CHECKING`, `EXECUTING`, `DIFF_GATE`, `TIER1_CHECKING` or `TIER3_REVIEWING` and its repo is not busy, its engine has stopped. Run `hstack resume <run_id>`. If the owner will not publish the run, `hstack close` takes it off the board.

- **Limits.** The repo lock covers a whole repo, so a stopped run also shows as busy while another run works in the same repo. A beat means the worker's process is running, not that it is getting anywhere, so a hung worker stays `live` until its timeout. The board never upgrades an older ledger. It tells you to run `hstack status` once.
- **Observed.** On 2026-12-22 on macOS, with Claude Code 2.1.354, a chat and `--watch` both showed a live `claude` builder, and `--watch` showed its newest tool call. The board also showed the tool calls of a live `agy` builder. After a SIGKILL of the engine, both showed the attempt as `stale` once its last beat was 30 seconds old. `hstack resume` was refused while the engine ran. After the kill it started a second attempt, and the board showed the repo as busy through Tier 1.
- **Observed.** On 2026-12-28 on macOS, an omp 19.8.15 session called `board` on an empty board, and the answer matched `hstack status --json`. The server was already in `~/.omp/agent/mcp.json`.
- **Unobserved.** `hstack mcp` in Codex or Antigravity, and `run_detail` and `events_since` in omp.

## Isolation and safety properties

- **Control Plane SQLite ledger.** `~/.hstack/ledger.db` uses three `STRICT` tables (`runs`, `attempts`, `events`), `WAL` mode, `foreign_keys = ON`, `synchronous = FULL`, `busy_timeout = 5000`, `user_version = 5` (`SCHEMA_VERSION = 5`), atomic file creation with mode `0o600`, and `UNIQUE INDEX idx_one_verdict_per_sha`. Existing version 1 to 4 ledgers migrate atomically to version 5 on open, after validating the old schema and checking foreign keys. Version 5 adds `playbook`, `step` and `step_sha` to `runs`, and `step`, `hstack_version` and `rules_sha256` to `attempts`. They are null for everything that an older `hstack` wrote. The migration is one-way, and an older `hstack` refuses a version 5 ledger.
- **A run that is not finished stops the upgrade.** That is a run in `INTAKE` to `TIER3_REVIEWING`, in `BLOCKED_BUILDER_QUOTA` or in `BLOCKED_VERIFIER_UNAVAILABLE`. The ledger stays as it is, and the message names each such run and its state. Finish it with `hstack resume` or end it with `hstack close`, both with `hstack` 0.11.1. A run in `VERIFIED` or `PR_OPENED` moves over and can still be published and merged.
- **Way back after an upgrade.** Before the migration changes anything, it copies the old ledger to `ledger.db.v<old version>-backup` in the same folder, with mode `0o600`. If the copy fails, the upgrade does not start. The command that upgraded prints both versions and the path of the copy once on stderr. An existing copy is never overwritten. If it holds a different state, the new copy gets the next free name, such as `ledger.db.v3-backup-2`. To go back to the older `hstack`:
  1. Stop every `hstack` process, including `hstack mcp` and `hstack status --watch`.
  2. Move `ledger.db` out of the folder, together with `ledger.db-wal` and `ledger.db-shm` if they exist.
  3. Copy the backup to `ledger.db`. It does not hold anything recorded after the upgrade.
  4. Take the settings that the older `hstack` does not know out of `~/.hstack/repos/*.toml`. It refuses a config with an unknown key. Do the same with `playbook` and `design` in each spec that you still want to run.
  5. If the older `hstack` is `0.2.0`, move each `reference.patch`, `reference-2.patch` and so on out of the sets in `~/.hstack/holdouts/`. It refuses a set that holds one.
- **Per-repo locking.** Mutating commands hold `~/.hstack/locks/<repo_id>.lock` (`0o600`, a `flock` that never waits, `O_NOFOLLOW | O_CLOEXEC`) and stop at once if another command holds it.
- **Cross-vendor separation.** The repo config, SQLite `CHECK` constraints, and insert/update triggers enforce `builder_vendor != verifier_vendor`, except on a run whose repo sets `allow_same_vendor_verifier = true`, and matching per-role driver/vendor pairs (`claude` runs `anthropic`; `agy` runs `anthropic` or `google`).
- **Builder isolation.** The `agy` builder is started as `agy -p ... --mode accept-edits --settings '{"permissions":{"deny":["command(*)"]}}' --disable-slash-commands --output-format stream-json` so shell commands are hard-denied and returned as tool errors rather than aborting the turn. The `claude` builder has only the tools `Read,Edit,Write,Glob,Grep` and runs with `--setting-sources project --strict-mcp-config --mcp-config '{"mcpServers":{}}'`. Builders never commit or push. The sandbox of every worker refuses three things: a write to a `.git` folder or file anywhere, a move of the clone, and a copy of a whole folder in one system call, for which macOS does not check what is inside. hStack runs Git in the clone afterwards, outside the sandbox, and a filter or hook that a worker brought there would run with it. The sandbox still allows a rename that changes only the case of a name. A resume or a retry deletes the clone and makes a new one, so hStack uses nothing that an earlier worker left in its `.git`. Observed on 2026-12-25 on macOS, with claude 2.1.357 and `agy` 1.6.4: with these rules, live builders edited and created files as usual and live verifiers gave a verdict. Each builder's own tools also refused a write to `.git/config`, before the sandbox had to.

  Before hStack commits or saves the edits of a builder, it also looks through the clone itself, on every system. Apart from the clone's own `.git` at the top, no folder, file or link may have the name `.git`, in upper or lower case, also in a submodule and in a folder that Git ignores. The search follows no link, and a folder that does not open counts as a finding. With a finding, hStack commits and saves nothing of that attempt. The `diff_gate` event names the path under the rule `git_folder`, and the next builder starts from a clean clone, with the path in its brief. That uses up a fix round. With none left, the run ends in `BLOCKED_CIRCUIT_BREAKER`. If a usage limit or a refused login stopped the builder, the `unfinished` line of `hstack status <run_id>` names the path, and no fix round is used. Measured on 2026-12-29 on an Apple M4 Pro that was busy with other work: 0.2 s for a clone with 50,000 files in 5,000 folders, the median of 20 searches.
- **Verifier isolation.** The worker of the step `design` of a [feature](#playbooks) runs in the same way, with the schema of a design. The `agy` verifier runs in `--mode plan` inside a fresh empty temporary directory (`cwd`) with `--output-format stream-json --json-schema <verdict.schema.json>`. It fails closed if any `init` event omits `plan`, injects extra slash commands, or reports denials. The `claude` verifier runs with `--tools Read,Glob,Grep --restricted --strict-mcp-config --disable-slash-commands --json-schema <schema>` in a checkout of the head commit, or of the base for a design, with no `.git`. `--restricted` keeps the checkout's own `CLAUDE.md` and settings out of the review. Its sandbox profile grants no write to the checkout. No structured verdict, a schema mismatch, a denied call that ended the turn, a timeout, a `PASS` with a blocking finding or a `PASS` with an [unchecked rule](#a-rule-the-verifier-could-not-check) about secrets, permissions, money or personal data gives no verdict. For both drivers, the Control Plane compares the review folder before and after, and a change gives no verdict.
- **Tier-1 sandboxing.** Tier-1 checks run in a depth-1 checkout under macOS `sandbox-exec` with default-deny filesystem and network rules except explicitly configured `sandbox_allow` entries. On Linux they run in [a private view](#the-cage-on-linux). When a Tier 1, holdout or setup command exits, for any reason, the Control Plane kills its whole process group, so a plain background child cannot outlive the command. A child that leaves the group with `setsid`, as a daemon does, can on macOS. On Linux it ends with the cage. A setup command has no cage on either system.
- **Forge token isolation.** Git and `gh` subprocesses receive `GH_TOKEN` per subprocess from `gh auth token --user <forge_account>` with `GH_CONFIG_DIR` and `XDG_CONFIG_HOME` stripped. `hstack run` accepts only an `origin` of `https://github.com/<owner>/<repo>` or `git@github.com:<owner>/<repo>`, and fetches the base branch from `https://github.com/<owner>/<repo>.git` with that token, so a private repo needs no SSH key or other git credentials. A run with any other origin, or whose token cannot be read, stops before the fetch. The credential helper answers only for `https://github.com`, so a redirect or a non-GitHub remote never receives the token, and git runs with `HOME=/dev/null`, so it never reads `~/.netrc`. Secrets are redacted before truncation in logs, errors, and events.

## Worker isolation

Every worker CLI the Control Plane starts (the `agy` and `claude` builders, designers and verifiers, and the `agy usage` quota check each attempt makes) runs in the cage of the system. On macOS it is `sandbox-exec -f <attempt_dir>/worker.sb -- <argv>`; on Linux it runs under `bubblewrap` with the arguments in `<attempt_dir>/worker.bwrap`. There is no opt-out. `crates/factory/src/os/macos.rs` renders the profile per attempt from the workspace (`cwd`), the attempt `tmp/` and the worker `HOME`, plus the resolved CLI binary. On Linux, [the cage on Linux](#the-cage-on-linux) describes the view and the door. `hstack doctor` runs its own `agy usage` check unsandboxed; it starts no worker and passes no brief. The [login renewal](#renew-the-claude-login) also runs unsandboxed, without a brief or tools, in an empty folder that no worker can write.

- The profile is default-deny. It allows read and write of the workspace and `<attempt_dir>/tmp/`, read of system and Homebrew paths and the CLI's own binary, exec of that binary only, outbound TCP 443 and DNS. A `claude` profile also allows reads, and no writes, of the folders in [`read_only_dirs`](#let-workers-read-the-source-of-dependencies). Ancestor directories get metadata reads only.
- `agy` runs with `HOME=<attempt_dir>/home`, which the Control Plane creates at `0700`, folders included, and seeds with only a `0600` copy of the owner's login file at that same path under it, plus `AGY_CLI_DISABLE_AUTO_UPDATE=true`. Its real `~/.gemini` holds earlier transcripts, so it never enters the sandbox. When the copy changes, still parses as a JSON object and the owner's token has not moved on, the Control Plane writes it back atomically at `0600`. Either way it then removes the whole attempt home, copy included, without following any symlink the worker planted. If `kill -9` ended the Control Plane first, `hstack resume` and `hstack close` remove that home and write nothing back. Without a token the attempt fails before any worker starts. Loopback bind and inbound are allowed for its in-process server. Outbound loopback is denied, because it would reach the owner's unsandboxed Antigravity IDE language server.
  - **Which login file.** hStack picks it in `~/.gemini/antigravity-cli/` as `agy` does. If the empty file `antigravity-oauth-token-unified-session` is there, as after a login with `agy` 1.6.5 on Linux, it is `antigravity-oauth-token-unified`, and the attempt home gets the empty file too. If not, it is `antigravity-oauth-token`. A renewed login goes back only to the file it was copied from.
- `claude` gets `CLAUDE_CODE_TMPDIR=<attempt_dir>/tmp`. On Linux it works in a home of its own with [a copy of its login](#the-cage-on-linux). On macOS it keeps the owner `HOME`. From that home it may read `~/Library/Keychains`, `~/.claude.json` and `~/.CFUserTextEncoding`, read and write the two lock files `~/.claude/.oauth_refresh.lock` and `~/.claude/.storage-write.lock`, and stat `~/.claude` itself. It also reads the system keychain paths and runs `/usr/bin/security`. No other path under `~/.claude` is allowed, so `~/.claude/projects` stays denied, as do `~/.gemini` and `/tmp/claude-<uid>`.
- The `agy` verifier can read its `verdict.schema.json` and `brief.md` and nothing else in its attempt directory. For a design, the file is `design.schema.json`.

Observed on 2026-12-20 (macOS, agy 1.6.1, claude 2.1.348) with the rendered profiles, through the real driver entry points: an `agy` builder edited its workspace and an `agy` verifier returned a verdict, each with `agy usage` sandboxed in its fresh attempt home; a `claude` builder edited its workspace; each worker was told to read a holdout file outside its workspace, the marker reached no output, and the kernel logged the denials. One `agy` run refreshed its token inside the sandbox and the driver wrote it back; later runs used it. Inside the sandbox `claude` cannot save `~/.claude.json` or take its version lock under `~/.local/state/claude/locks`; neither changed a result. The tests in `crates/factory/src/os/macos/live_tests.rs` try attacks on the profiles with a stub CLI under the real `sandbox-exec`.

In the full Gradle run on 2026-12-21, the sandbox denied the `claude` builder reads under `~/.claude`, `~/.config` and `~/.docker`, reads of `~/.gitconfig`, and writes under `~/.claude`. It also denied the builder's credential saves at startup. These were `/usr/bin/security` writes to the login keychain and writes of temp files for `~/.claude/.credentials.json`. The profile grants no write to either store. The builder still finished its edit, and the run reached `VERIFIED`.

#### The cage on Linux

On Linux, `bubblewrap` gives each worker and each check a private view of the computer. What the view does not show does not exist for the program. `crates/factory/src/os/linux/view.rs` holds the list, with a reason for each entry. The arguments of `bwrap` stay beside the evidence as `worker.bwrap`, one on each line.

- **Install it.** `sudo apt install bubblewrap`. Ubuntu 24.04 also has to allow it to make a view. Then `hstack doctor` prints the commands, which switch on the rules that Ubuntu ships for `bwrap` alone.
- **What a worker sees.** Its workspace, its `tmp/`, its home, its brief, the folders in `read_only_dirs`, its own program with every link that leads there, and the libraries, certificates and time zones of the system. It sees no `/usr/bin`. The `.git` of its workspace is read-only.
- **What a check sees.** `/usr`, `/etc` and `/opt`, its checkout, its `TMPDIR`, `toolchain_path` and `tool_dirs`. All else is missing, also `/run`, `/mnt`, `/var` and the rest of the home folder. A setting in `/etc` that is a link to `/run`, such as `resolv.conf`, leads nowhere.
- **The way out of a worker.** A worker has no network but its own `localhost`. hStack opens one door there, which `HTTPS_PROXY` and `HTTP_PROXY` name. It leads to port 443 of other computers and to nothing else, also not to this computer. `door.log` beside the evidence has a line with the host for each request. A check has no way out.
- **The login of `claude`.** On Linux, `claude` keeps its login in the file `~/.claude/.credentials.json`. A worker gets `HOME=<attempt_dir>/home` (`0700`) with a `0600` copy of that file. The copy holds only the login itself, under `claudeAiOauth`, without the keys that renew it, and none of the logins for MCP servers. `~/.claude.json` is not copied. So a worker can use the login until it ends, but cannot renew it or change yours. hStack never writes anything back. It deletes this home when the attempt ends, and after a `kill -9` of hStack the next `hstack resume` or `hstack close` does it. Any other kind of login, such as an API key, is not copied. Then a worker says that nobody is logged in.
- **The login of `agy`.** The same as on macOS, also with the way back for a renewed login. `agy` asks the password store of the desktop first. Without one, as on a server, it looks in the [login file](#worker-isolation). If the login is only in a password store, the attempt fails before any worker starts, and the message names the missing file. `hstack doctor` hides the store from `agy` too, so it finds what a worker finds.
- **What each has of its own.** `/tmp`, `/dev/shm`, `localhost`, the list of processes, and System V memory. So hStack accepts all six words of `sandbox_allow` and needs no rule for them. Two checks cannot disturb each other, and nothing in `/tmp` stays.
- **Weaker than on macOS.** A worker can start any file that it can read, also one that it made. That program is in the same cage. A worker can also make a second `.git` in its workspace, which the search under "Builder isolation" finds before hStack commits or saves, but not after a timeout, used budget or failed worker. The `claude` login copy cannot renew itself and does not include `~/.claude.json`. The `agy` copy can renew itself, and any JSON object that a worker leaves there replaces the owner's login, as on macOS.
- **Test machines.** On 2026-12-30, at GitHub, all crate tests, the 65 tests of the attack suite and the 163 scenarios passed with stand-ins on Ubuntu 24.04 x64, Ubuntu 24.04 arm64 and Ubuntu 26.04 x64. Real runs with live workers ran on Ubuntu 24.04 arm64 in a virtual machine. Only Ubuntu is tested. Native Windows is not supported yet; in WSL2 with Ubuntu 24.04, on Windows Server 2025 x64, only the 65 tests of the attack suite have passed (crate tests, scenarios, `hstack doctor` and real workers were not run there).
- **Nothing is left.** hStack itself is the first process in each cage, as the hidden command `__cage`. When its program ends, or when the hStack outside is gone, it ends too, and the kernel ends all others in the cage, also a daemon. On 2026-12-29 on Ubuntu 24.04 arm64, hStack was killed 0 to 30 ms after it began to start a cage, 1,000 times. No program was left.
- **A cage that does not start** is no failed test and no failed answer of a worker. The error says so, with the words of `bwrap`.
- **The record.** The file that names a running worker for the next hStack holds `bwrap` on Linux, because that process leads the group.
- **Cost.** 11 to 12 ms for each start in that virtual machine, the median of 101.
- **Observed.** On 2026-12-29 on Ubuntu 24.04 arm64 in a virtual machine: `claude` 2.1.358 from its installer and from npm, and `agy` 1.6.5, each with `--version`. `curl` as the worker reached `https://github.com` through the door with a checked certificate, and port 80 was refused with `403`. A `claude` worker without a login stopped with `no_credential`. With a made-up login and a made-up API on the same computer, `claude` finished a request from such a copy, although the login's end lay in the past, and left the copy as it was. When that API answered `401`, `claude` reported this status, which hStack takes for a refused login.
- **Observed with real logins.** On 2026-12-30 in the same virtual machine, with real logins made over SSH: three runs with live workers reached `VERIFIED`, two built by `claude` and one by `agy`, each reviewed by the other tool. The first two ran at the same time. `hstack publish` opened a pull request for each. `hstack` was killed with `SIGKILL` while `claude` built the third. No program of the run was left at once. `hstack resume` deleted the copy of the login, started a new builder and reached `VERIFIED`. No login copy and no program was left after the first two. `agy` renewed a login in the cage that had just run out, and the new one came back to the user's file. In these three runs the login of `claude` stayed unchanged, and no file of the evidence held a token. For a changed login, `claude` reported `401`, which hStack takes for a refused login. In a fourth run, the login of `claude` had run out by itself. The first builder stopped with `401 OAuth access token has expired`. hStack renewed the login, started a second builder and reached `VERIFIED`. Both tools still worked outside the cage afterwards.
- **Still not seen on Linux.** Real workers on x64, Ubuntu 26.04 or WSL2. Crate tests, scenarios and `hstack doctor` in WSL2. A merge by `hstack merge` from Linux. A download of a Linux release file. `agy` on a desktop with a password store. A real `agy` renewal under the old file name, and which name a new `agy` login on the Mac writes.

## Renew the claude login

On macOS, a `claude` worker reads the owner's login from the Keychain but may not write there, so it cannot save a renewed login. It stops with `oauth_refresh_store_refused` or `no_credential`. On Linux, a worker gets [a copy without the renewal token](#the-cage-on-linux). The Control Plane then runs a short `claude -p` outside the sandbox, with the `HOME` and `PATH` of the worker, so that `claude` saves the new login. It starts that worker once more. A second builder gets a reset clone with [the edits of the refused one](#unfinished-edits-of-a-stopped-builder), which were saved before the renewal. The refused attempt stays in the ledger as `blocked`. A missing login, a revoked one and a 401 take the same path.

If the renewal fails or the second worker is refused too, the run stops in `BLOCKED_BUILDER_QUOTA` or `BLOCKED_VERIFIER_UNAVAILABLE`. Commits of earlier rounds and the saved edits of a builder stay. Renew the login by hand, then run `hstack resume <run_id>`:

```bash
env -u CLAUDE_CONFIG_DIR claude -p "Reply with ok."
```

Workers never get `CLAUDE_CONFIG_DIR`. In a shell that sets it, a plain `claude` renews another login. If the command says that you are not logged in, run `env -u CLAUDE_CONFIG_DIR claude auth login`.

- **No warning in advance.** `hstack doctor` does not check when the login ends. `claude auth status --json` has a field `loginExpiresAt`, but it is not this end. On 2026-12-23 it lay 23 days after the last save, and the login before that one was refused about 8 hours after its save.
- **Observed.** On 2026-12-22 (claude 2.1.354) and 2026-12-23 (claude 2.1.356) on macOS, a `claude` builder stopped with `oauth_refresh_store_refused`. On 2026-12-23 a renewal by hand saved a new login, and the next builder got past its first turn.
- **Observed.** On 2026-12-24 (claude 2.1.357, macOS), a login ran out while a `claude` builder worked. The builder stopped with `no_credential` after 432 s. The Control Plane renewed the login in 4 s and started a second builder, and the run reached `VERIFIED` without help. That version did not save edits yet, so the second builder started from nothing, and the first one's 7 minutes and $1.61 were lost.
- **Observed.** On 2026-12-29 (claude 2.1.358, macOS) with 0.12.0, a login ran out before a `claude` verifier. The verifier stopped after 4 s, the Control Plane renewed the login in 3 s, and a second verifier gave the verdict.
- **Unobserved.** A second refusal just after a renewal. Tests cover it with a stand-in CLI.

## Releasing

The skills and the factory have one version and one release, `v<version>`. A maintainer makes it on a Mac with Apple silicon, with `gh` logged in and Rust 1.100.0 installed through `rustup`. The Mac file is built there. GitHub's machines build the two Linux files. No workflow at GitHub can release.

1. Merge everything and wait until the run of [Linux tests](../.github/workflows/linux.yml) on `main` is green. Its job `pack` runs `scripts/release.py pack` on an x64 and on an arm64 machine. That builds a static program, packs it, unpacks it again, and runs every scenario with it in the real cage. Then it runs the tests of the code that hides secrets with a static build. Only then does the run keep the file, as an artifact named after the target and the commit. A run of a pull request keeps none.
2. `python3 scripts/release.py draft <version>` makes a fresh clone of `main` from GitHub and stops at the first thing that is wrong:
   - **The source.** It runs `scripts/release_check.py`: the version fields of `Cargo.toml` and of the plugin and marketplace manifests must equal the version, `docs/RELEASE-<version>.md` must not be empty, and `origin` must not have the tag yet.
   - **The Linux files.** They come from the run for exactly this commit, started by a push to `main` of this repository. If that run is missing, still going or not green, `draft` says so and stops. It compares each download with GitHub's checksum and each file with the checksum from the run. The program must be static, for the right processor and of this version, and it must not hold the home folder of the build machine. All this is reading. Nothing from GitHub runs on the Mac.
   - **The Mac file.** It builds `hstack`, packs it, and unpacks it again. The unpacked program must print the version, run on macOS 11, need no library from outside macOS, and hold no path of the maintainer's home folder or Rust folders. Every scenario runs against it.

   Then the three packed files go into a draft release with one `SHA256SUMS`. Each holds the program, its license, and the licenses of the libraries inside it. A draft is visible to the maintainers only, and has no tag.
3. `python3 scripts/release.py publish <version>` downloads the draft, compares its files with their checksums, and makes it public as GitHub's latest. GitHub then creates the tag on the commit that the program was built from.

If `draft` stops, nothing is public. If the upload itself broke, an incomplete draft can be on GitHub. `draft` refuses a version that already has a draft or a release, so delete the old draft on GitHub first. GitHub deletes the Linux files of a run after 90 days. Then start that run again. The Mac program comes from the maintainer's Mac, so nobody else can prove how it was built. A build at GitHub with attestations is planned for the time when others install hStack.

**The Linux program is static.** It holds the C library musl and needs none of the system, so no file for each distribution is needed. Only Ubuntu is tested. The cage still needs `bubblewrap`. Three things differ from a build with glibc:

- **Users.** Without `HOME` or `USER`, hStack asks for the user's entry. musl reads `/etc/passwd` and asks `nscd`, and nothing else. A user from a directory service such as LDAP has to set both variables, as every login does.
- **Names of computers.** musl reads `/etc/hosts` and asks the DNS servers in `/etc/resolv.conf`. It does not read `/etc/nsswitch.conf`, so it finds no `.local` name through Avahi.
- **Words of the system.** musl words a few errors in its own way, such as "Symbolic link loop" for "Too many levels of symbolic links".

For arm64, `release.py` also switches on the compiler for patterns (JIT) inside PCRE2, which `pcre2-sys` leaves out there. Without it, the code that hides secrets gave up on long texts. So `pack` runs the tests of that code with the static build too.

Speed, measured on 2026-12-29 on Ubuntu 24.04 arm64 in a virtual machine that others used too, as medians of 20 samples each: `hstack status` took 1.4 ms with musl and with glibc. The scenario `bug_fix_red_base` took 184 ms with musl and 190 ms with glibc, less than the spread. The tests in `text_speed.rs`, which only hide secrets in long texts, took 1.73 s with musl and 1.45 s with glibc.

Up to 0.11.1, a workflow at GitHub built and published the release. GitHub often had no free Mac for it. On 2026-12-28, the workflow before that one released `v0.10.0`, for the skills alone. The Python program had its last release, `factory-v0.3.1`, on 2026-12-25.

## Known limits

- Tier-1 and worker sandboxing require macOS `sandbox-exec` or, on Linux, `bubblewrap`. The [cage on Linux](#the-cage-on-linux) was tried with live workers on Ubuntu 24.04 arm64.
- **Do not run Git by hand in the clone of a builder that was stopped or failed.** hStack searches a builder's clone for planted Git folders only before it commits or saves edits. A timeout, a used-up budget or a failed worker leaves the clone unsearched, so a `.git` folder there could run a program if you use Git in it. hStack itself runs no Git in that clone. Delete the clone or start a new run.
- `hstack resume` was observed live on an open PR on 2026-12-20, where it checked the PR against GitHub and left the run in `PR_OPENED`, and `hstack merge` then merged it. On 2026-12-22 it was observed on a run whose engine was killed during `EXECUTING`, where it started a new builder attempt. On 2026-12-25 it was observed on a run in `BLOCKED_BUILDER_QUOTA`, where a stand-in had reported the usage limit, and the run [reached `VERIFIED`](#unfinished-edits-of-a-stopped-builder). Its other paths are covered by tests but unobserved live. A PR merged or closed outside the factory moves the run from `PR_OPENED` to `MERGED` or `ABORTED`. A PR whose head moved blocks the run in `BLOCKED_PR_DRIFTED`. Resume also reconciles a push, PR create or merge that a crash cut off, and resumes a quota-blocked, verifier-unavailable or crashed run. `hstack override-verifier`, the owner's command, is unobserved live.
- `hstack merge` refused a pull request with no check runs and no commit statuses. Observed on 2026-12-28 with 0.11.0. A pull request whose only checks were commit statuses was observed on 2026-12-21, as the Gradle section describes.
- Live `hstack merge` on a pull request with a cancelled, skipped or neutral check is unobserved. Tests cover these with a stub for `gh`. On 2026-12-25, `gh` 2.106.0 reported a cancelled check as `cancel` and a neutral one as `skipping` on public pull requests of other projects.
- Beyond `jev-ios-bridge`, runs have reached `VERIFIED` on a private web repo with a red base and on a private Kotlin Multiplatform and Android repo.
- `hstack merge` looks at the base branch of the pull request before the checks and once more after the merge. `gh pr merge` cannot name the branch that it may merge into. If somebody changes the base in the seconds between, the commit still lands in the other branch, and the run ends in `BLOCKED_PR_DRIFTED` instead of `MERGED`. The [refusals](#when-hstack-merge-refuses-a-pull-request) are tested with a stand-in for `gh`. On GitHub, the ones for another base branch and for a renamed repository were observed on 2026-12-29. The one for a fork is unobserved there.
- A real merge queue is unobserved. `hstack merge` writes `MERGED` only when GitHub says so, and else asks you to run `hstack resume <run_id>` later. That `gh pr merge` can put a pull request into a queue is read from the help of `gh`. Tests cover it with a stand-in for `gh`.
- If the answer to `gh pr create` gets lost, `hstack resume` looks for a pull request with the branch name of the run. It ignores those that come from forks. If the repository itself has more than one for that branch, hStack refuses to guess, and the write stays pending.
- A run asks for its pull request by the address that it recorded, so a changed `origin` cannot lead it to another request with the same number. `hstack merge` and `hstack resume` refuse until `origin` names the repository of the pull request. GitHub leads the old address of a renamed repository to the new one. On 2026-12-29 a run merged its pull request in a repository that had been renamed after the request was opened.
- `auto_merge` (L5) is held until 20 clean L4 merges, per ADR-0001.
- No `anti_ouroboros` toggle ships, per ADR-0007, and a repo config that sets the key is refused.
- Guides that a run hands to a builder or verifier are deferred. The [hStack rules](#playbooks) in a brief are not guides of the project: they come from the skills of the same release.
- Additional drivers are held by owner ruling until a run needs one.
- Plain `hstack status` and `hstack status <run_id>` do not show liveness. An attempt shown as `running` there can belong to a worker that already exited. The [Factory Board](#factory-board) shows which.
