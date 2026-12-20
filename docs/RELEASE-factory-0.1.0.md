# hStack AI Software Factory `v0.1.0`

Release `factory-v0.1.0` (`hstack-factory` version `0.1.0`) completes Phase 1 of the hStack AI Software Factory across Milestones 1, 2, and 3: the stdlib-only Python Control Plane (`factory/`), two live end-to-end GitHub pull requests merged on Proving Ground #1 (`hugues-vnsgn/jev-ios-bridge`), and the ADR-0010 cutover archiving the legacy 0.5.x plugin from `main` to branch `legacy/0.5`.

## Legacy 0.5.x plugin cutover (ADR-0010)

- Branch `legacy/0.5` was cut and pushed from tag `v0.5.18` (`907f408c6728b47d3afc26b6bb8c351de663d646`), preserving the full 0.5.18 plugin tree (`plugin/`, `.claude-plugin/`, `.cursor-plugin/`, `provenance/`, `docs/upstream/`, and plugin check scripts).
- Legacy plugin directories and plugin-only scripts were removed from `main`. Historical `docs/RELEASE-0.*.md` files stay on `main` for older GitHub release links.
- `.github/workflows/release.yml` now validates `pyproject.toml` and `docs/RELEASE-factory-<version>.md`, tags `factory-v<version>`, and publishes Factory releases.
- `scripts/check-all.sh` now runs `scripts/check_whitespace.py`, `ruff check factory tests`, `mypy --strict factory tests`, and `pytest tests`.

## What shipped in Phase 1

### Milestone 1 ([PR #226](https://github.com/hugues-vnsgn/hstack/pull/226), merged at `c758ed7`)
- Stdlib-only Python >=3.13 Control Plane (`factory/`) with zero third-party runtime dependencies.
- Repo config and work item spec loaders (`factory/config.py`, `factory/types.py`) enforcing strict cross-vendor pairs and `spec_sha256` pinning.
- Isolated Control Plane git mirror, base dependency cache, independent worker clone, and depth-1 Tier-1 checkout (`factory/clone.py`).
- Diff Gate and macOS `sandbox-exec` Tier-1 runner (`factory/gates.py`) with 1x flake rerun and protected path/`package.json` key enforcement.
- Initial `claude` builder and `agy --mode plan` verifier drivers (`factory/drivers.py`), Safe-Output publish (`factory/safe_output.py`), engine (`factory/engine.py`), and CLI (`factory/cli.py`).

### Milestone 2 ([PR #227](https://github.com/hugues-vnsgn/hstack/pull/227), merged at `0890c13`)
- Three-table `STRICT` WAL SQLite ledger (`~/.hstack/ledger.db`) with atomic `0o600` creation, `foreign_keys = ON`, `synchronous = FULL`, `idx_one_verdict_per_sha`, cross-vendor insert/update triggers, and exact schema verification (`factory/store.py`).
- Non-blocking per-repo `RepoLock` (`~/.hstack/locks/<repo_id>.lock`, `0o600`, `O_NOFOLLOW | O_CLOEXEC`) and idempotent auto-import of M1 `runs/*/status.json` files.
- Pre-slice Tier-1 secret redaction (`factory/gates.py`) and linear hybrid nested JSON redaction (`factory/drivers.py`).
- Safe-Output intent bracketing (`pending_action` for `push`, `pr_create`, `pr_merge`), read-first GitHub reconciliation, `PrDriftedError` drift detection, and `gh pr merge --squash --match-head-commit`.
- Crash-safe recovery across `SIGTERM`/`SIGHUP` worker process groups and `SIGKILL` Control Plane kills, empty-`cwd` Tier-3 isolation, and the full seven-command CLI (`doctor`, `run`, `status`, `publish`, `resume`, `override-verifier`, `merge`).

### Milestone 3 ([PR #229](https://github.com/hugues-vnsgn/hstack/pull/229) at `eb93cd3`, [PR #230](https://github.com/hugues-vnsgn/hstack/pull/230) at `a894f95`, and ADR-0010 cutover)
- Multi-vendor `agy` driver support (`DRIVER_VENDORS`: `claude -> {anthropic}`, `agy -> {anthropic, google}`) preserving strict `builder_vendor != verifier_vendor` across `DriversConfig`, engine, and SQLite.
- `AgyBuilderDriver` running `agy -p ... --mode accept-edits --settings '{"permissions":{"deny":["command(*)"]}}' --disable-slash-commands --output-format stream-json`, with per-vendor `check_agy_quota` (`"Claude and GPT models"` for `claude-*`, `"Gemini Models"` for `gemini-*`), >128 KB / NUL brief guards (`failed`, not `blocked`), `.child` orphan tracking, and secret redaction.
- SQLite `SCHEMA_VERSION = 2` with atomic, concurrent-safe in-place `v1 -> v2` migration preserving all rows and `rowid`s, verifying exact v1 schema and `PRAGMA foreign_key_check`, and failing closed on tampered schemas.
- Driver-aware `hstack doctor` checking only CLIs required by configured repos, checking every distinct configured `agy` builder and verifier quota model, and reporting invalid `agy` model/effort configs as failing `DoctorCheck` entries rather than crashing.

## Live Proving Ground #1 evidence (`hugues-vnsgn/jev-ios-bridge`)

Two live work items completed the full pull request lifecycle on `hugues-vnsgn/jev-ios-bridge`:

1. **`wi-001-cli-limit-value` ([jev-ios-bridge PR #110](https://github.com/hugues-vnsgn/jev-ios-bridge/pull/110), merged at `efd67ff97573ed9ddfe4eb3e4d24cbaa391b60aa`):**
   - Run `ecd80f1af73249709d1c7d990f7d6c4c`, verified commit `ca9b06988c11369d447798fd3f8eb5e5b5011438` (0 fix rounds; `claude-opus-5-5` builder `$0.354`, depth-1 macOS `sandbox-exec` `npm test`, `agy` `gemini-4-neon` Tier-3 `PASS`).
   - Passed 6/6 GitHub Actions CI checks (`Node 24.0.0`, `24`, `26`), auto-imported from M1 JSON into `~/.hstack/ledger.db` on M2 (`0890c13`), reconciled via `hstack resume`, and squash-merged live via `hstack merge`.
2. **`wi-002-cli-wait-ms` ([jev-ios-bridge PR #111](https://github.com/hugues-vnsgn/jev-ios-bridge/pull/111), merged at `05f1dbe932ea4ce576dd543f603b11ef46c50760`):**
   - Pure M2/M3 end-to-end live run on merged `main` (`a894f95`), after live run `ce546cc8` exposed the headless `agy --mode accept-edits` auto-deny abort fixed in [PR #230](https://github.com/hugues-vnsgn/hstack/pull/230).
   - Live `hstack doctor --repo jev-ios-bridge` passed 7/7 checks (`repo:jev-ios-bridge`, `agy 1.6.1`, `agy_quota:claude-opus-5-5-high`, `agy_quota:gemini-4-neon-high`, `forge:hugues-vnsgn`, `sandbox_exec`, `sqlite_ledger`) and migrated `~/.hstack/ledger.db` in-place from `user_version = 1` to `2` (`integrity_check = ok`, `foreign_key_check = []`) while preserving `ecd80f1a`.
   - Live `hstack run` (`ff4c92087c7a44ba8aa272bbf8b49877`) ran `agy` `claude-opus-5-5 high` (`anthropic`, `146.1s`, 0 denials) -> Control Plane commit `e96006be4845083cf8b8fffd75bf10fc9d93a94d` (`src/cli.ts` +8/-1, `tests/cli-wait-ms.test.ts` +102) -> Diff Gate -> macOS `sandbox-exec` depth-1 `npm run typecheck && npm test` -> `agy` `gemini-4-neon high` (`google`, `37.8s`, 0 findings, 0 denials) -> `VERIFIED` (0 fix rounds, 12m 57s total).
   - Live `hstack publish --sha e96006be4845083cf8b8fffd75bf10fc9d93a94d` opened PR #111 with persisted intent logs. All 6/6 GitHub Actions CI checks passed on the first run.
   - Live `hstack merge --sha e96006be4845083cf8b8fffd75bf10fc9d93a94d` verified live head SHA and 6/6 checks, squash-merged PR #111 (`05f1dbe932ea4ce576dd543f603b11ef46c50760`), transitioned the ledger to `MERGED` (18 events), and passed idempotent `hstack resume`.

## Verification summary

Observed on macOS (Python 3.15.2, SQLite 3.54.1) and Ubuntu Linux CI (Python 3.14.11):
- `./scripts/check-all.sh` PASS (`1397 passed`, `ruff check`, `mypy --strict` across 25 files, `check_whitespace.py`).
- Cross-platform `mypy --strict --platform linux` and `--platform darwin` PASS (25 source files).
- GitHub Actions `maintenance` workflow PASS on PR #229 and PR #230 on Ubuntu Linux.
- Every TOML and spec example in `README.md` and `docs/FACTORY.md` validated directly against `load_repo_config` and `load_work_item_spec`.

## Known gaps and Phase-2 roadmap

- **Unobserved live edge paths against GitHub:** Live M2/M3 fix-round loops, `override-verifier`, crash/drift `resume`, and `hstack merge` on repositories with zero configured status checks are verified by deterministic integration and `SIGKILL` subprocess tests rather than live GitHub runs.
- **macOS-only Tier-1 sandboxing:** Tier-1 execution uses macOS `/usr/bin/sandbox-exec`; Linux hosts are tested for Control Plane logic, SQLite, git, and `gh` integration only.
- **Phase 2 (out of scope for `0.1.0`):** `auto_merge`, `anti_ouroboros`, `skill-pack/`, Holdouts, and additional proving-ground repositories beyond `jev-ios-bridge`.

## Documentation

See [README.md](../README.md) and [docs/FACTORY.md](FACTORY.md).
