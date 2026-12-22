# hStack AI Software Factory `v0.2.0`

Release `factory-v0.2.0` (`hstack-factory` version `0.2.0`) is Phase 2 of the hStack AI Software Factory. It adds GitHub issue intake, a macOS sandbox around every worker CLI, work items that fix a red base, hidden holdout suites, Gradle and Android repos, and base fetches over GitHub HTTPS. `hstack status` now names a next step for every stopped run.

Every behavior claim below carries a label. Observed means that it ran on the maintainer's Mac on the date given. Unobserved means that only tests cover it, or nothing does.

## The skills ship on their own line

The hStack skills ship from `plugin/` on `main` again, on their own `v*` release line, per ADR-0012, PRs #240 to #243 and #245 to #248. Skills 0.6.0 shipped on 2026-12-21 as tag `v0.6.0` ([notes](https://github.com/hugues-vnsgn/hstack/blob/v0.6.0/docs/RELEASE-0.6.0.md)). Its Factory run playbook uses `hstack ingest gh`, holdout sets and the `next` lines of `hstack status`. This release is the first factory tag that has all three.

`.github/workflows/release.yml` now takes a `line` input, `skills` or `factory` ([PR #243](https://github.com/hugues-vnsgn/hstack/pull/243)). Observed on 2026-12-21: the `skills` line released `v0.6.0`. Unobserved: a run of the `factory` line. Releasing `factory-v0.2.0` is its first run.

## Changes since `factory-v0.1.0`

### GitHub issue intake ([PR #232](https://github.com/hugues-vnsgn/hstack/pull/232), `42f3d03`)

- `hstack ingest gh <repo_id> <issue_number> [--refresh]` reads one issue with `gh api` and writes a work item spec to `~/.hstack/specs/<repo_id>/gh-<n>-<slug>.md`.
- It refuses an author outside `[intake] trusted_authors`, which defaults to the repo's `forge_account`. It also refuses a closed issue, a pull request, an empty or multi-line title, and an empty body or one over 64 KiB.
- The spec records the issue in a `source` key. The PR draft then ends its `## Why` with `Closes owner/repo#n.`, so the merge closes the issue.
- Observed on 2026-12-20 on macOS, on public repo `hugues-vnsgn/jev-ios-bridge`. Ingesting issue #112 wrote the spec at mode `0600`, and a rerun left the file unchanged. The run reached `VERIFIED`, `hstack publish` opened PR #113, and `hstack merge` merged it. GitHub then closed issue #112 as completed.

### Worker sandbox ([PR #233](https://github.com/hugues-vnsgn/hstack/pull/233), `22a9153`)

- Every worker CLI runs under `sandbox-exec` with a default-deny profile that the Control Plane renders per attempt. That covers the `agy` builder, the `claude` builder, the `agy` verifier and each attempt's `agy usage` quota check. There is no opt-out. Off macOS, a worker spawn fails with `could not start`.
- `agy` runs in a fresh `0700` home that holds only a `0600` copy of its OAuth token. The Control Plane deletes that home after the attempt. It writes a refreshed token back only when the copy is a regular, single-link file that parses as a JSON object, and the owner's token has not changed.
- `claude` keeps the owner's home, but reads there only the keychain paths, `~/.claude.json` and `~/.CFUserTextEncoding`, plus two lock files under `~/.claude`.
- Observed on 2026-12-20 on macOS with agy 1.6.1 and claude 2.1.348, through the real driver entry points. An `agy` builder and a `claude` builder each edited their workspace, and an `agy` verifier returned `PASS`. Each worker was told to read a holdout file outside its workspace. The kernel denied the reads, and the marker reached no output. One `agy` run refreshed its token inside the sandbox, and later runs used the token written back.
- Observed on 2026-12-21 in the full Gradle run described below. The sandbox denied the `claude` builder reads under `~/.claude`, `~/.config` and `~/.docker`, and denied its credential saves at startup. The builder still finished, and the run reached `VERIFIED`.
- Unobserved: a `claude` token refresh inside the sandbox.

### Work items that fix a red base ([PR #234](https://github.com/hugues-vnsgn/hstack/pull/234), `81a1ee5`)

- A spec may set `allowed_failing_base_commands`, the Tier 1 commands that the base is expected to fail. Each entry must match a configured `tier1_commands` argv exactly, or the run stops before it takes the repo lock.
- A listed command that fails on the base gets no flake rerun. Its redacted output tail goes into the builder and verifier briefs. Every builder head must still pass every Tier 1 command.
- Observed on 2026-12-21 on macOS, on a private web app repo whose `yarn lint` failed on the base. The spec listed that command. The run reached `VERIFIED` locally with 0 fix rounds, and `yarn lint` passed on the head. The factory has not published this run. See [Known gaps](#known-gaps).

### Holdout suites ([PR #235](https://github.com/hugues-vnsgn/hstack/pull/235), `1def587`)

- A spec may name `holdouts`. Each set lives at `<hstack_home>/holdouts/<repo_id>/<name>/`, and no worker profile can read it.
- At intake the Control Plane pins each set by SHA-256. On every builder head, after `tier1_commands` pass, it runs each set in a fresh depth-1 checkout and then deletes that checkout. A set edited during a run fails closed.
- A head that puts any file at an overlay path goes straight to `BLOCKED_CIRCUIT_BREAKER`. Fix-round feedback names only the failed set and the head.
- `hstack override-verifier` refuses a run with holdouts unless every pinned set passed at that head.
- The Control Plane now kills the process group of each Tier 1, holdout and setup command when the command exits.
- Observed on 2026-12-21 on macOS, on `hugues-vnsgn/jev-ios-bridge`, once with each builder driver. Each run reached `VERIFIED`, and its holdout set passed in Tier 1. Each builder's read of the set was refused twice, by its own CLI permission layer and by the kernel sandbox. The marker string appeared 0 times in the run's artifacts.
- Observed on 2026-12-21 on macOS, in the full Gradle run described below. A holdout set ran one test class 5 times through Gradle in Tier 1 and passed.
- Unobserved: a holdout set that fails inside a live run, the fix-round feedback that follows, the shadow-file block, and any live probe of the covert channels that [docs/FACTORY.md](FACTORY.md#holdout-suites) lists.

### Gradle and Android repos ([PR #236](https://github.com/hugues-vnsgn/hstack/pull/236), `06b1bfe`)

- `[setup] cache_dirs` names folders under `$HOME`, such as the Gradle user home and the Android SDK. Setup fills them once, and each Tier 1 and holdout run gets its own copy-on-write copy.
- `[setup.env]` adds environment variables to setup, Tier 1 and holdout commands. A value names a path only through `{home}` or `{tmp}`.
- `sandbox_allow = ["sqlite_jdbc_native_lib"]` lets sqlite-jdbc write its native library into the user's macOS temp directory.
- A failed `gradlew` command reruns once with `--tests <class>`, and only when every failure is a failing test class that the JUnit XML names.
- Observed on 2026-12-21 on macOS, on a private Kotlin Multiplatform and Android repo, by calling the setup and Tier 1 functions directly. Setup downloaded Gradle 9.8.1 and the Android build tools into an empty cache and filled about 2.4 GiB. Tier 1 then ran 1702 JUnit tests offline in the sandbox, and `assembleDebug` built. A real flaky test failed once and passed its narrowed rerun.
- Observed on 2026-12-21 on macOS, on the same repo, a full `hstack run` reached `VERIFIED` in about 14 minutes with 0 fix rounds. The `claude` builder ran `claude-opus-5-5` at `high`. The `agy` verifier ran `gemini-4-neon` at `high` and returned `PASS` with 0 findings. `hstack publish` opened the PR. `hstack merge` merged it at the verified head, after it gated on two commit statuses from the owner's local CI.
- Unobserved: `hstack resume` on a Gradle repo, and a repo that compiles Kotlin in the Kotlin daemon.

### Base fetch over GitHub HTTPS ([PR #237](https://github.com/hugues-vnsgn/hstack/pull/237), `5344954`)

- `hstack run` fetches the base from `https://github.com/<owner>/<repo>.git` with the forge account's `gh` token. An SSH `git@github.com:` origin is fetched the same way.
- The credential helper offers the token only to `https://github.com`. Every factory git call runs with `HOME=/dev/null`, so git sends no `~/.netrc` credentials.
- Observed on 2026-12-21 on macOS: the full Gradle run fetched the base of its private repo this way.

### Next steps in `hstack status` ([PR #244](https://github.com/hugues-vnsgn/hstack/pull/244), `f11d75c`)

- `hstack status` prints a `next` line for each of the 8 blocked and failed states. The two resumable states point at `hstack resume`. The six final states say that the run is final, name the fix, and end with `hstack run <spec>`, except `BLOCKED_PR_DRIFTED`. [Reading a blocked run](FACTORY.md#reading-a-blocked-run) lists each step.
- `hstack --version` prints the package version.
- Tests seed a run in each state and check its `next` line, and a test checks `--version` against `pyproject.toml`. Unobserved: a `next` line on a run that a live pipeline blocked, and `hstack --version` on an install of this tag.

### Documentation ([PR #238](https://github.com/hugues-vnsgn/hstack/pull/238), [PR #239](https://github.com/hugues-vnsgn/hstack/pull/239), [PR #249](https://github.com/hugues-vnsgn/hstack/pull/249))

- `docs/FACTORY.md` records the Phase 2 observations and lists every resume path that is tested but unobserved live.
- `README.md` has one Get hStack section that installs both the skills and the factory.
- The README, `docs/FACTORY.md` and the `hstack override-verifier` help text say that only the owner runs `override-verifier`.

## Upgrade notes

- A repo config or spec that sets none of the new keys loads unchanged. Tests check that its briefs and PR drafts keep the bytes that the code produced before each change.
- A run now stops before the fetch when its origin is not a GitHub repo that the factory can parse. That includes `ssh://` URLs, `https://user@github.com/...` URLs, SSH host aliases, other forges and local paths. Before, such a run built a change it could never publish.
- Off macOS, every worker spawn now fails with `could not start`.
- A setup step that relies on a daemon that outlives its command now loses that daemon when the command exits.

## Verification summary

Observed at the release commit on macOS with Python 3.15.2:

- `./scripts/check-all.sh` passed: `check_whitespace.py`, `ruff check`, `mypy --strict` and 1767 `pytest` tests.
- `python3 scripts/release_check.py --tags-from-git -- factory 0.2.0` exited 0.

## Known gaps

- **The private web app run is unpublished.** Its run reached `VERIFIED` locally on 2026-12-21. Its publish waits for the owner's go-ahead, so no PR exists for it.
- **L5 is held.** `auto_merge` waits for 20 clean L4 merges, per ADR-0001. The count is 4: `hugues-vnsgn/jev-ios-bridge` PRs #110, #111 and #113, and the Gradle run's PR.
- **No `anti_ouroboros` toggle ships**, per ADR-0007. A repo config that sets the key is refused.
- **Builder guides are deferred.** No builder or verifier brief copies skill text.
- **No new driver.** Additional drivers are held by owner ruling until a run needs one.
- **Sandboxing is macOS only.** Tier 1 and every worker need `/usr/bin/sandbox-exec`. Linux CI covers Control Plane logic, SQLite, git and `gh` integration only.
- **Resume paths are unobserved live.** `hstack resume` was observed only on an open PR. These paths are covered by tests and unobserved live:
  - a PR merged or closed outside the factory;
  - a PR whose head moved, which blocks the run in `BLOCKED_PR_DRIFTED`;
  - a push, PR create or merge that a crash cut off;
  - a quota-blocked, verifier-unavailable or crashed run.
- **`hstack override-verifier` is unobserved live.**
- **`hstack merge` on a PR with no check runs and no commit statuses is unobserved.**
- **Holdout covert channels stay open.** POSIX shared memory, `/private/tmp` under `private_tmp_write` and loopback under `localhost` can carry data between Tier 1 commands. A child that calls `setsid` escapes the process-group kill.
- **The red-base path is unobserved on a Gradle repo.** The Gradle run listed its flaky test command, but that command passed on the base.

## Documentation

See [README.md](../README.md), [docs/FACTORY.md](FACTORY.md) and [the skills 0.6.0 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.6.0/docs/RELEASE-0.6.0.md).
