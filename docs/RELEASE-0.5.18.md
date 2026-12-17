# hStack 0.5.18

## What's new

Version 0.5.18 keeps Antigravity off its own Claude quota, shows Gemini reviews
live in an Orca split pane, hardens the headless runner and adds two language
skills. The repository drops its test suite and internal docs, and one command,
`./scripts/check-all.sh`, now runs every check. The pin stays at upstream
0.15.51 (`aa9d1dfe`), and the ledger keeps 643 rows. The bundle has 67 skills,
66 of them user-only, 22 generic playbooks, four mobile playbooks and two
agents. The hooks and the native build and test helpers are unchanged.

- **Antigravity runs Gemini first and starts Claude roles through the Claude
  Code CLI (#216).** When Antigravity coordinates, a single-model role tries
  its `gemini-4-*` alternatives first, then the rest in line order. Panel seats
  and the cross-judge pool keep their order, so reviews stay cross-vendor. A
  `claude-*` alternative runs as a `worker.py` job with `harness: claude`,
  never through Antigravity's own agent tool and never through
  `agy -p --model claude-*`. A `harness: antigravity` job with a `claude-*`
  model now ends `blocked` before `agy` starts.
  `detect.py --host antigravity` shows the roles the way Antigravity reads
  them, and the new
  [Antigravity models reference](../plugin/skills/setup-hstack/references/antigravity-models.md)
  tells setup when to pass the flag. Without `--host`, `detect.py` prints what
  it printed before. The models file format is unchanged. This closes #214.
- **Gemini reviews run in a split pane you can watch (#219, #221, #222).** A
  coordinator in an Orca pane starts a Gemini worker with
  `orca terminal split ... worker.py --pane job.json`, not with `agy -p` from
  its own shell. The pane shows the model, each tool step and the answer's
  summary. It closes on `done`. On any other result, or after Ctrl-C, it holds
  until you press Enter. A SIGTERM or SIGHUP stop closes it. The coordinator waits with `worker.py --wait job.json`, which prints
  the summary line, or `lost runner` with exit 1 when the runner died. An
  Antigravity job's `<id>.raw.json` now holds stream-json lines. The
  [Orca page](../plugin/adapters/hosts/orca.md) gives the split command, the
  job-file rules and each exit code. A bot checks the Gemini quota before each
  Gemini `worker-start`. The interactive `agy` lane stays for when you want to
  drive `agy` yourself. It is not a review route, because no schema checks its
  answer. These close #217 and #218.
- **The runner always leaves a result (#213, #224).** An error after the job
  file names its `id` and `out_dir` ends `failed` in `<id>.status.json`. Before,
  it exited 2 with no status file. Ctrl-C, SIGTERM and SIGHUP stop the CLI and
  write `failed` with a `signal` field and a `stopped by ...` reason. Orca's
  `terminal close` sends SIGTERM, so a closed pane leaves a result too. After
  Ctrl-C under `--pane`, the pane holds until Enter. When `--wait` finds a dead
  runner, it stops the leftover CLI's process group, but only if `ps` shows
  the same CLI started within 2 s of the runner's record. An `edit` job that
  answers `done` but lists a missing file ends `failed`. Workers start with
  `HINDSIGHT_DISABLE_HOOKS=1`. An Antigravity brief over 128,000 bytes, or over
  24,000 bytes on Windows, ends `failed` before `agy` starts. This closes #223.
- **Rust and SQL baselines (#215).** `rust-best-practices` and
  `sql-best-practices` are new user-only skills. The host contract reads the
  Rust skill before Rust source or `Cargo.toml`. It reads the SQL skill before
  SQL, migration or schema files, app queries, or a plan that adds or changes
  tables. Each skill is a short list of steps with gates the agent runs:
  `cargo fmt`, two clippy passes and tests for Rust, and a migration round trip,
  query plans before and after, and squawk or sqlfluff for SQL. References load
  per engine, framework or ORM.
- **Rules in checks, not prose (#220).** `./scripts/check-all.sh` runs the
  plugin, core, upstream, whitespace and docs checks, and CI runs it. The new
  `scripts/check_docs.py` fails when a quoted pin or count differs from its
  source. `scripts/worktree.sh` creates a worktree beside the repository and
  enforces the branch names. The repository no longer carries `tests/`,
  `plans/`, the project skills or the internal docs, and `AGENTS.md` keeps only
  what the checks cannot enforce. In the payload, only two adapter sentences
  changed.

## Upgrade

Update the plugin in Claude Code, then restart the Claude Code process and start
fresh sessions. A process started before the update can keep loading its old
cache. Check that the resolved payload reports 0.5.18.

```sh
claude plugin marketplace update hstack
claude plugin update hstack@hstack
```

In Codex, upgrade the marketplace and add the plugin again.

```sh
codex plugin marketplace upgrade hstack
codex plugin add hstack@hstack
```

In Cursor, route A has no step of its own, because Cursor is expected to load
hStack from Claude Code's install. Route A is unobserved. For route B, copy the
plugin tree again, as in the
[0.5.8 upgrade](RELEASE-0.5.8.md#installing-in-cursor), then reload the window.

In Antigravity, the installed copy follows no marketplace, so update it with
these steps:

1. Run `agy plugin list`.
2. If the list shows `hstack`, whatever its source, run
   `agy plugin uninstall hstack`.
3. Install the release from GitHub:

   ```sh
   agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.5.18/plugin
   ```

4. Run `agy plugin list` again. The `hstack` entry must show 0.5.18 and
   `Source: antigravity`.

Keep step 2, because whether an install from the GitHub tree replaces an
installed copy is unobserved.

A `.hstack/models.md` from an earlier setup keeps its role values. The file
format and the `# defaults: 4` marker are unchanged, and Antigravity reorders
a role line when it reads it, so no setup rerun is needed. In Antigravity,
rerun setup to see the roles Gemini first.

To watch Gemini reviews in Orca, set Antigravity's permission mode in Orca's
**Settings** > **Agents**. With **Approve for me** (`auto`), Orca 1.4.310
started `agy --mode auto` without `--dangerously-skip-permissions`. The headless
lane does not use this setting. It matters only for the interactive lane.

The Bun install key is unchanged from 0.5.17, because neither `package.json`
nor `bun.lock` in `hugues-mode/scripts/` changed.

## Validation

Static checks establish source and wiring contracts only. `./scripts/check-all.sh`
ran them one at a time at the release head on macOS, with Python 3.15.2.

| Static release check | Result | Scope |
|---|---|---|
| `./scripts/check-plugin.sh` | PASS, 67 skills | Plugin layout, the five manifests, the Antigravity files, paths and authored Markdown links. |
| `python3 scripts/check_core.py` | PASS, 643 archive files, 22 core playbooks, 4 mobile playbooks, 2 agents | Canonical source, core workflow contracts and installed integrity. |
| `python3 scripts/upstream-diff.py check` | PASS, 643 ledger rows | Pinned upstream source and responsibility accounting. |
| `python3 scripts/check_whitespace.py` | PASS | Repository whitespace. |
| `python3 scripts/check_docs.py` | PASS | Quoted pins and counts, and instruction paths. |

The version check from the [Release workflow](../.github/workflows/release.yml)
also ran locally for 0.5.18. It found 0.5.18 in all five manifests, found this
file and found no `v0.5.18` tag on `origin`. With `VERSION=0.5.17` it failed on
the manifests.

No unit test suite ships since #220. The last commit with tests, `608255c`,
passed all 779 before #220 removed them. `worker.py`, `native_exec.py` and
`detect.py` have no tests now. Each change since then was checked by the live
and stub runs below, and an independent verifier passed each PR with notes.

These runs were observed on macOS.

- Observed on 2026-12-15, with Claude Code 2.1.346, `agy` 1.5.31 and Orca
  1.4.309: an `agy` job through the runner ended `done` and added no line to
  the Hindsight hook log. A Claude Code read job in an Orca pane ended `done`,
  and the pane exited 0.
- Observed on 2026-12-15, on Orca 1.4.309 with `agy` 1.5.31: a `done` read
  job's split pane streamed its tool steps and closed, and `--wait` printed
  `f-done done 39.59 s`. A `denied` job held its pane with the hint, `--wait`
  returned at once, and Enter closed the pane. Two Gemini 4 Neon reviews of
  this release's PRs ran through the split pane.
- Observed on 2026-12-16, in an Orca 1.4.310 pane with `agy` 1.5.31: six cases
  failed on `44383a4` and passed with #224. Ctrl-C wrote
  `stopped by Ctrl-C (SIGINT)`, the pane held until Enter, and `--wait` exited
  0. `orca terminal close` wrote `stopped by SIGTERM`. After `kill -9` of the
  runner, `--wait` stopped the leftover `agy` and its process group. A blocked
  job listed no `argv_flags`, the pane showed a schema answer's summary, and
  `detect.py` printed no "runs here" for a missing `claude`. The verifier also
  planted `.child` records that pointed at decoy `agy` processes. A decoy was
  stopped only when its pid, name, start time and process group all matched.
- Observed with a stub `agy` on `PATH`: main's runner ran
  `agy -p ... --model claude-opus-5-5-high` for a `harness: antigravity` job,
  and #216's runner ended it `blocked` without calling `agy`. With this
  repository's models file, `detect.py` without `--host` printed the same 35
  lines as main.
- Observed on 2026-12-15 and 2026-12-16 with `ps`: on Orca 1.4.309,
  `orca agent launch --agent antigravity` started
  `agy --dangerously-skip-permissions` under **Full access**. After the owner
  chose **Approve for me** on Orca 1.4.310, the launch started
  `agy --mode auto` without that flag. An `agy` that was already running kept
  its flags.
- Observed: with and without each new skill, `claude-sonnet-5-5` high ran three
  tasks, one run per cell, with a blind Gemini 4 Neon judge and order-swapped
  passes. With `rust-best-practices`, every task scored 9 or 10 out of 10,
  against 5 to 7 without it. With `sql-best-practices`, after one fix round,
  every task scored 10 out of 10, against 6 to 8 without it.
- Observed on 2026-12-17, before this release: Claude Code, Codex and `agy`
  each listed `hstack` 0.5.17. The `agy` copy's files date from 2026-12-12, so
  the update from 0.5.16 to 0.5.17 ran on all three hosts.

## Known gaps

- No live Antigravity session has coordinated a run. Gemini-first role
  selection and the Claude Code CLI route ran only through stub CLIs and
  `detect.py`. #214 lists what a live run must show.
- The runner's signal and leftover-child paths ran only on macOS. Windows,
  Linux, a `claude` job stopped by a signal and SIGHUP alone are unobserved.
  Windows writes no `.child` record, so `--wait` stops no leftover there. The
  Windows brief size limit comes from OS documentation and was not hit with
  `agy`.
- A second Ctrl-C in a held pane closes it. The status file is kept.
- When `--wait` leaves a process alone, two of its messages name the wrong
  reason. It says "no longer runs" for a live process that is not the recorded
  CLI, and "No such process" for one that does not lead its process group.
- `--wait` stops the leftover CLI's process group. A process that the CLI moved
  into another group keeps running, as before.
- The quota check before a bot's Gemini `worker-start` and a held pane after
  `timeout` are unobserved live.
- No Codex or Antigravity session has read `rust-best-practices` or
  `sql-best-practices`, and no `/hugues-mode` run on a real Rust repository has
  reached the Rust skill. The nextest, deny, audit and Miri gates were not
  installed for the Rust evaluation.
- `worktree.sh` is unobserved on Linux. The #220 ablation ran with the tests
  present, so it does not show that the static checks alone carry the rules.
- The install from the `v0.5.18` tree is unobserved until the tag exists.
- The update from 0.5.17 to 0.5.18 is unobserved on every host.
- The gaps listed in the [0.5.17 notes](RELEASE-0.5.17.md#known-gaps) carry over
  unless this page says otherwise. The update from 0.5.16 to 0.5.17 is no
  longer a gap on Claude Code, Codex or Antigravity. The install from the
  `v0.5.17` tree is no longer a gap. The 33 stub-based runner cases that page
  cites were removed with `tests/`.
