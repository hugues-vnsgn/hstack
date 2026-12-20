# hStack AI Software Factory `v0.1.0-beta.1`

Pre-release `factory-v0.1.0-beta.1` (`hstack-factory` version `0.1.0b1`) ships the Milestone 1 and Milestone 2 hStack Software Factory Control Plane (`factory/`) together with Milestone 3 live Proving Ground #1 verification on `hugues-vnsgn/jev-ios-bridge`. The existing hStack plugin tree (`plugin/`, `docs/upstream/`, `provenance/`, and `.github/workflows/release.yml`) is untouched in this pre-release.

## What shipped

### Milestone 1 ([PR #226](https://github.com/hugues-vnsgn/hstack/pull/226), merged at `c758ed7`)
- Stdlib-only Python >=3.13 Control Plane package (`factory/`) with zero runtime dependencies.
- Config and spec loaders (`factory/config.py`, `factory/types.py`) enforcing cross-vendor builder/verifier pairs, slug validation, and `spec_sha256` pinning.
- Isolated git mirror, base dependency cache, independent worker clone, and depth-1 Tier-1 checkout (`factory/clone.py`).
- Diff Gate and macOS `sandbox-exec` Tier-1 runner (`factory/gates.py`) with 1x flake rerun and protected path/package.json checks.
- Cross-vendor worker drivers (`factory/drivers.py`) for `claude` (builder) and `agy` (verifier in real `--mode plan`, rejecting leading slash commands and validating `expanded_commands`).
- Safe-Output publish path (`factory/safe_output.py`), engine state machine (`factory/engine.py`), and initial CLI (`run`, `status`, `publish`).

### Milestone 2 ([PR #227](https://github.com/hugues-vnsgn/hstack/pull/227), merged at `0890c13`)
- Three-table `STRICT` WAL SQLite ledger (`~/.hstack/ledger.db`) with atomic `0o600` `mkstemp` plus `os.link` creation, `foreign_keys = ON`, `synchronous = FULL`, `user_version = 1`, `idx_one_verdict_per_sha`, cross-vendor insert/update triggers, and exact schema verification (`factory/store.py`).
- Non-blocking per-repo `RepoLock` (`~/.hstack/locks/<repo_id>.lock`, `0o600`, `O_NOFOLLOW | O_CLOEXEC`) and automatic idempotent M1 `runs/*/status.json` import.
- Pre-slice Tier-1 secret redaction (`factory/gates.py`) and linear hybrid nested JSON redaction (`factory/drivers.py`).
- Safe-Output intent bracketing (`pending_action` for `push`, `pr_create`, `pr_merge`), `SafeOutputUnknownError` vs deterministic pre-exec refusal handling, read-first forge reconciliation (`git ls-remote`, `gh pr list --state=all`, `gh pr view`), `PrDriftedError` drift-first detection, and `gh pr merge --squash --match-head-commit` (`factory/safe_output.py`, `factory/engine.py`).
- Crash-safe recovery across `SIGTERM`/`SIGHUP` worker process groups and `SIGKILL` Control Plane kills, `TIER3_REVIEWING` post-verdict recovery, `clone.reset_worker_clone` (symlink refusal, stale `index.lock` unlink, half-created dir recreation, `-ffdx`, mirror branch sync), multi-`init` `agy` validation, and isolated empty-directory Tier-3 reviews.
- Full seven-command CLI (`run`, `status`, `publish`, `doctor`, `resume`, `override-verifier`, `merge`).

### Milestone 3 live Proving Ground #1 (`hugues-vnsgn/jev-ios-bridge`)
- Completed a full live GitHub PR lifecycle for work item `wi-001-cli-limit-value` (run `ecd80f1af73249709d1c7d990f7d6c4c`, branch `hstack/wi-001-cli-limit-value-ecd80f1a`, verified commit `ca9b06988c11369d447798fd3f8eb5e5b5011438`):
  - On M1 (`e5413ed`), local `hstack run` reached `VERIFIED` in 12m 58s on round 0 (0 fix rounds, real `claude-opus-5-5` builder `$0.354`, 0 denials, depth-1 macOS `sandbox-exec` `npm test` 302.3s, real `agy` `gemini-4-neon` Tier-3 `PASS`), and live `hstack publish --sha ca9b06988c11369d447798fd3f8eb5e5b5011438` opened [jev-ios-bridge PR #110](https://github.com/hugues-vnsgn/jev-ios-bridge/pull/110), which passed 6/6 GitHub Actions CI checks (`Node 24.0.0`, `24`, `26` on `push` and `pull_request`).
  - On merged M2 (`0890c13`), live `hstack doctor --repo jev-ios-bridge` passed 7/7 checks (`claude 2.1.348`, `agy 1.6.1`, `gemini-4-neon-high` quota, `hugues-vnsgn` token, macOS `sandbox-exec`, WAL SQLite ledger).
  - On merged M2 (`0890c13`), live `hstack status` auto-imported the M1 `status.json` run into `~/.hstack/ledger.db` (`0600`, `wal`, `integrity=ok`).
  - On merged M2 (`0890c13`), live `hstack resume ecd80f1af73249709d1c7d990f7d6c4c` reconciled `PR_OPENED` against live PR #110 with zero drift.
  - On merged M2 (`0890c13`), live `hstack merge ecd80f1af73249709d1c7d990f7d6c4c --sha ca9b06988c11369d447798fd3f8eb5e5b5011438` verified live head SHA and 6/6 CI checks, squash-merged PR #110 into `main` at `efd67ff97573ed9ddfe4eb3e4d24cbaa391b60aa`, transitioned the SQLite ledger to `MERGED`, and verified idempotent `resume` on `MERGED`.
- On merged M2 (`0890c13`), a standalone live `AgyVerifierDriver` smoke test against real `agy 1.6.1 --mode plan` (`gemini-4-neon-high`) inside a fresh empty temporary directory returned `PASS` in 26.9s with 0 denials and 0 files created in `cwd`.

## Verification summary

Observed on macOS (Python 3.15.2, SQLite 3.54.1) and Ubuntu Linux CI (Python 3.14.11):
- Independent read-only whole-branch review of `feat/factory-m2` (`c758ed7..6b85c6f`) returned `VERDICT: PASS` with 0 blocking findings, 21/21 live adversarial probes passing, 0 added comments, 0 symlinks, and 0 edits under `plugin/`, `docs/upstream/`, or `provenance/`.
- Follow-up commit `357586f` on PR #227 fixed Linux CI portability (`mypy --platform linux`, Ubuntu 26.04 `uutils-coreutils` sleeper, and dense-secret CI wall-clock budget), passing `./scripts/check-all.sh` on macOS (`1365 passed` in 362.63s, `ruff` clean, `mypy --strict` clean across 25 files) and GitHub Actions `Source maintenance` on Ubuntu Linux (`1m 34s`).

## Known gaps and deferred work

- **Unobserved live M2 `run`, `publish`, fix-round, override, and crash/drift paths on GitHub.** PR #110's `hstack run` and `hstack publish` executed on M1 (`e5413ed`). On M2 (`0890c13`), live verification covered `doctor`, M1-to-SQLite `status` import, `PR_OPENED` `resume`, squash `merge`, and a standalone empty-`cwd` `agy 1.6.1 --mode plan` smoke check. A full end-to-end M2 `hstack run` plus `hstack publish`, live M2 fix-round loop, live `override-verifier`, and live crash/drift `resume` against GitHub remain unobserved (covered by local integration and `SIGKILL` subprocess tests).
- **Unobserved live zero-check repositories.** `gh pr checks` exit behavior during `hstack merge` has only been observed on a repository with passing GitHub Actions checks (`jev-ios-bridge`); repositories with zero configured checks are unobserved.
- **macOS-only Tier-1 sandboxing.** `sandbox-exec` enforcement is verified on macOS; Linux hosts skip Tier-1 sandboxing in `doctor`.
- **Phase-2 features out of scope.** `auto_merge`, `anti_ouroboros`, `skill-pack/`, Holdouts, and additional proving-ground repositories are deferred past beta.
- **Plugin archive cutover deferred.** Cutting a legacy plugin branch and archiving `plugin/` is held for explicit owner approval so active plugin worktrees and installed hosts stay unaffected.

## Documentation

See [docs/FACTORY-BETA.md](FACTORY-BETA.md) for installation, repository configuration, and command usage.
