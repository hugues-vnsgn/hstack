# hStack 0.5.17

## What's new

Version 0.5.17 lets `setup-hstack` find the agent CLIs and models on the
machine, fixes the headless runner's review notes and a stall on older Python,
adds the Antigravity update to the release checklist and adds the TLC-checked
Engineer Team statechart. The pin stays at upstream 0.15.51 (`aa9d1dfe`), and
the ledger keeps 643 rows. The 65 skills, 64 of them user-only, the 22 generic
playbooks, the four mobile playbooks and the two agents are unchanged in
number. The hooks and the native build and test helpers are unchanged.

- **Setup finds the agent CLIs and models (#211).**
  `plugin/skills/setup-hstack/scripts/detect.py` sends no prompt. It takes the
  agent tool's models from flags, reads `agy models`, and in an Orca pane or bot
  reads `orca agent installed --json` and `orca agent models --agent <id> --json`.
  It names any of five other agent CLIs it finds on `PATH`, `codex`, `gemini`,
  `omp`, `cursor-agent` and `opencode`, and never runs them. Step 3c shows one
  line per role or panel seat with the alternative that runs here, its route
  and each fallback. It flags a builder role when no seat of
  `interrogate reviewers` or `arena cross-judge pool` runs on another vendor.
  When a second vendor runs here and a seat of the flagged line holds an
  alternative from it that runs here, setup offers that seat with that
  alternative first. In an Orca bot, a Gemini alternative runs through
  `orca --agent antigravity` only when Orca lists it at that effort and
  `agy models`, when it can be read, lists it too. Step 6 lists the review
  seats and every second-vendor seat, with the Gemini Models quota from
  `agy usage`. The models file format and the `# defaults: 4` marker are
  unchanged. #193 stays open until a full setup run in an Orca bot is observed.
- **The headless runner's review notes (#208).** A `claude` job passes the
  empty MCP server list inline, so the runner writes no temporary file and no
  signal can leave one behind. A `claude` job gets its brief on stdin, so `ps`
  no longer shows it. An `antigravity` job keeps the brief as the `-p`
  argument, and [host-agy.md](../plugin/adapters/host-agy.md#start-a-worker)
  says why. When the CLI exits while a process it started still holds stdout,
  the runner reads the pipe for 2 s more and keeps the CLI's exit code and
  result. Before, it reported `timeout`. The
  [Orca page](../plugin/adapters/hosts/orca.md) now says how to read a result.
  A Claude permission denial reads `denied`, while `structured` keeps the
  answer. Each exit with no status file maps to its cause, and the Start row
  gives the `allow` syntax for each harness.
- **A long Claude brief cannot stall (#210).** On Python 3.13 and older, a
  brief larger than the pipe stalled when the CLI started reading after the
  runner's first 1 s poll, and the run ended `timeout`. A daemon thread now
  writes the brief and closes the pipe. When `agy usage` lists no group for a
  known model, the `unreadable` reason names the missing group, and an
  unreadable check still never blocks. host-agy.md and the user guide record
  the `agy` 1.5.29 shape, which listed only `Gemini Models` with
  `gemini-weekly` at 0.
- **The Antigravity update in the release checklist (#209).** The
  [maintainer guide](MAINTAINER-GUIDE.md) lists each host's update after a
  release. For Antigravity, run `agy plugin list`, then
  `agy plugin uninstall hstack` when the list shows `hstack`. Then install from
  the `v<version>` tree and run `agy plugin list` again. A new host-agy.md
  section,
  [Update hStack in agy after a release](../plugin/adapters/host-agy.md#update-hstack-in-agy-after-a-release),
  gives the same steps. The
  [Google Antigravity page](../plugin/adapters/hosts/antigravity.md)'s Detect
  row names the files the hook prints in each case. The README's update line
  says to uninstall first. This closes #194.
- **The Engineer Team statechart (#207).**
  [engineer-team-statechart.md](engineer-team-statechart.md) shows how an
  Engineer Team moves a task from the owner's request to a merge. A TLA+ model
  in `docs/diagrams/engineer-team-statechart/` drew the chart. TLC 1.7.4
  checked six rules on 123 distinct states and 170 steps and found no
  violation. The [bot kit](orca-bots.md) links the page.
- **Two doc fixes after 0.5.16 (#206).** `plugin/README.md`, the page the
  Antigravity Marketplace shows, now names the pages the Antigravity hook
  prints. The README dates the lead bot's merge and release rule to 0.5.16.
- **Doc gaps from the backlog reviews.** This release also fixes six
  sentences. The user guide gives the Antigravity update and names every exit
  code of a headless pane that left no status file. `plugin/README.md` points
  to the update section. host-agy.md says only what `agy usage` listed. The
  setup guide's offer needs an alternative that runs here. The Orca bot page's
  Start row counts three checks.

## Upgrade

Update the plugin in Claude Code, then restart the Claude Code process and start
fresh sessions. A process started before the update can keep loading its old
cache. Check that the resolved payload reports 0.5.17.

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
   agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.5.17/plugin
   ```

4. Run `agy plugin list` again. The `hstack` entry must show 0.5.17 and
   `Source: antigravity`.

Keep step 2, because whether an install from the GitHub tree replaces an
installed copy is unobserved.

A `.hstack/models.md` from an earlier setup keeps its role values. The file
format and the `# defaults: 4` marker are unchanged, so no setup rerun is
needed. Rerun setup to see the new per-role table and the same-vendor check.

The Bun install key is unchanged from 0.5.16, because neither `package.json`
nor `bun.lock` in `hugues-mode/scripts/` changed.

## Validation

Static checks establish source and wiring contracts only. They ran one at a time
at the release head on macOS, with Python 3.15.2.

| Static release check | Result | Scope |
|---|---|---|
| `python3 -m unittest discover -s tests` | PASS, 745 cases, none skipped | Current source, installed adapters, helper contracts and historical restoration driver. |
| `./scripts/check-plugin.sh` | PASS, 65 skills | Plugin layout, the five manifests, the Antigravity files, installed payload and the upstream-name guard. |
| `python3 scripts/check_core.py` | PASS, 643 archive files, 22 core playbooks | Canonical source and core workflow contracts. |
| `python3 scripts/upstream-diff.py check` | PASS, 643 ledger rows | Pinned upstream source and responsibility accounting. |
| `python3 scripts/check_whitespace.py` | PASS | Repository whitespace. |

The version check from the [Release workflow](../.github/workflows/release.yml)
also ran locally for 0.5.17. It found 0.5.17 in all five manifests, found this
file and found no `v0.5.17` tag on `origin`. With `VERSION=0.5.16` it failed on
the manifests.

Since 0.5.16, 24 top-level cases join, so 745 collect. PR #208 adds one case to
`test_worker_runner` and PR #210 adds two, so 33 sit there. PR #211 adds the 22
cases of `test_setup_detect` and removes one `test_setup_proof` case that
re-implemented the same-vendor rule. PRs #206, #207 and #209 add none. The
[test accounting](TEST-COVERAGE.md) lists them.

These runs were observed on macOS on 2026-12-12.

- Observed: in an Orca 1.4.306 pane with Claude Code 2.1.337, a
  `claude-sonnet-5-5` read job through the runner, with a brief that starts
  with `---`, ended `done` with exit 0. The brief never showed in `ps`, and no
  MCP file was left.
- Observed: the new stdin case ended `timeout` on the old code with Python
  3.9.6 and 3.12.16, and `done` with 3.15.2. With the fix,
  `tests.test_worker_runner` passed 33 of 33 on all three. In an Orca 1.4.306
  pane, a 102,775-byte brief ran through the runner and ended `done`. That
  pane's Python was 3.15, so it does not show the stall.
- Observed: with `agy` 1.5.29, `agy usage` listed only the `Gemini Models`
  group, with `gemini-weekly` at 0 and a reset at 2026-12-16T12:49:01Z. The
  runner blocked a `gemini-*` job and named the bucket and its reset. At the
  release head, `worker.py --check-quota gemini-4-neon-high` returned
  `"check": "exhausted"` for the same bucket in 2.5 s, and `agy models` listed
  only the four Gemini 4 Hydrogen ids.
- Observed: in an Orca 1.4.306 pane with `agy` 1.5.29, `detect.py` found that
  `agy models` listed only Gemini 4 Hydrogen, while Orca's `antigravity` list
  still held Neon, Carbon and Hydrogen. Every default review seat ran on
  Anthropic, and the check flagged both review lines and offered a
  Hydrogen-first seat. In a real Orca bot chat on the same Mac, the detection
  step ran with the bot token set. Neon and Carbon got no route, only Hydrogen
  routed through `orca --agent antigravity`, and the token appeared nowhere in
  the output.
- Observed: the lead Orca bot merged #205 to #211 from its own chat. Each
  merge used `gh pr merge --match-head-commit <sha>` at the head that its
  reviewer and its read-only gate had passed. The owner typed the go-ahead in
  the bot's chat for #205 ("help me ship this version") and for #207 to #211
  ("tell your workers to finish all of the backlog that we have left. Then
  release!"). For #206, the go-ahead was the owner's answer on the bot's item
  ("Yes, merge PR #206"). The bot ran in Antigravity with `claude-opus-5-5`
  high for #205 and #206, and in Claude Code 2.1.337 for #207 to #211.
- Observed: the same bot cut the `v0.5.16` release with `gh`, not through the
  Release workflow. The go-ahead was the owner's answer on the bot's item
  ("Create tag and release from here with gh (no Actions)"). The bot ran the
  workflow's version check locally and pushed an annotated tag `v0.5.16` on
  the #205 merge `fb2c706`. Then it ran
  `gh release create v0.5.16 --verify-tag --title 'hStack 0.5.16' --notes-file docs/RELEASE-0.5.16.md`.
  `gh release view v0.5.16` shows the release published at
  2026-12-12T02:35:43Z. After the release, the bot updated Claude Code from
  0.5.15 to 0.5.16 and Codex to 0.5.16 on the same Mac. In Antigravity, it
  uninstalled 0.5.15 and installed 0.5.16 from the `v0.5.16` tree.
  `agy plugin list` now shows `hstack` 0.5.16 with `Source: antigravity`.
- Observed: run from `plugin/` with `PLUGIN_ROOT` set,
  `sh ./hooks/host-detect.sh antigravity` printed the pages that the
  Antigravity Detect row and `plugin/README.md` now name, alone, in an Orca pane
  and with the bot token. These were shell runs of the script, not an
  Antigravity session.

The Bun helpers, the native helpers and the `statechart` tests are unchanged
since 0.5.16 and were not rerun.

## Known gaps

- Reviews ran on one vendor. The builders and reviewers of #207 to #211 all ran
  on Claude, because the Gemini Models pool was at 0 until
  2026-12-16T12:49:01Z. Only #206 had a Gemini 4 Neon (High) review.
- `agy` 1.5.29 lists only Gemini 4 Hydrogen, while Orca still lists Neon and
  Carbon. In an Orca bot, a Neon or Carbon seat gets no route, and the default
  review seats run on Anthropic.
- A full setup run in an Orca bot chat is unobserved. Only its detection step
  ran there. Whether a bot's `agy` is the one Orca's `antigravity` agent runs is
  unobserved.
- The stdin fix was not run on Python 3.10, 3.11 or 3.13, or on Windows. No
  live Antigravity run has gone through the runner since #208, so whether `agy`
  reads a plain-text brief from stdin stays unobserved.
- A `gemini-5h` or `3p-*` bucket at 0 is unobserved. A Windows allow rule
  without `--add-dir` is unobserved. The runner's timeout, signal and failure
  paths are covered only by the 33 stub-based cases in
  `tests/test_worker_runner.py`.
- A release by an Orca bot through the Release workflow is unobserved. The
  [Orca bot page](../plugin/adapters/hosts/orca-bot.md), the README, the user
  guide and the test accounting still say that a merge or a release by a bot
  is unobserved, although the merges and the `gh` release above were observed.
  Those pages are left for a follow-up, because a test reads the Orca bot page
  sentence.
- The README, the [developer guide](DEVELOPER-GUIDE.md) and the user guide's
  Appendix A still call every update from 0.5.3 to 0.5.16 unobserved.
  host-agy.md records the `agy` updates to 0.5.15 and 0.5.16, and this page
  records the 0.5.16 updates. That wording was on `main` before this release
  and is left for the same follow-up.
- The Engineer Team statechart is a design model. No live Orca team run has
  been checked against it. The model allows one fix round and one item, with
  no retry and no slot queue.
- An install from the GitHub tree over an installed Antigravity copy, without
  the uninstall, is unobserved.
- No live Lean run has been observed. Lean `v4.34.1` was not installed for the
  0.5.16 run, so the 18 live Lean tests were skipped.
- The `statechart` relative-symlink launcher test fails in a scratch copy. It
  fails the same way on the 0.15.48 bytes.
- No host has run `no-prose`, and no Eval run has used the new controls.
- The `SubagentStart` hook was observed from a `--plugin-dir` load only. It is
  unobserved from the installed plugin cache, with a `matcher`, and in Cursor.
  Codex loads no plugin hook. An Antigravity `hugues-agent` still depends on
  the written kickoff rule.
- No live Antigravity session has read the hook message, alone, in an Orca
  pane or in an Orca bot chat. On a Windows machine without `sh` on `PATH`, the
  hook runs nothing and the session reads no page.
- The install from the `v0.5.17` tree is unobserved until the tag exists.
- The update from 0.5.16 to 0.5.17 is unobserved on every host.
- The gaps listed in the [0.5.16 notes](RELEASE-0.5.16.md#known-gaps) carry over
  unless this page says otherwise. The install from the `v0.5.16` tree and the
  update from 0.5.15 to 0.5.16 are no longer gaps. Both were observed on the
  maintainer's Mac on 2026-12-12, as the Observed lines above and
  [host-agy.md](../plugin/adapters/host-agy.md#update-hstack-in-agy-after-a-release)
  record. The update in Cursor stays unobserved.
