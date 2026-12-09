# hStack 0.5.14

## What's new

Version 0.5.14 changes where workers find their models and what setup sees in
Orca. A linked worktree without its own models file now reads the main
checkout's file. In an Orca pane or bot, `/hstack:setup-hstack` finds the agents
and models Orca can start, shows which alternative each role runs on and through
what, and warns when no review seat runs on another vendor than the builders.
Elsewhere setup runs as before. The pin stays at upstream 0.15.48 (`9e278fe4`)
with 554 ledger rows. The 64 skills, the 22 generic playbooks, the four mobile
playbooks and the two agents are unchanged in number.

- **Worktrees read the main checkout's models file (#196).** Projects often
  keep `.hstack/` out of git, so a linked worktree had no `.hstack/models.md`.
  The helpers a worker started then ran on the built-in defaults instead of the
  owner's roles. This was seen on 2026-12-08 in a project lead bot's workers.
  The [workers adapter](../plugin/adapters/host-workers.md) now finds the main
  checkout with a guarded `git rev-parse` check. A linked worktree without its
  own file reads the main checkout's file, then the legacy files, then the
  defaults. Setup writes where the next read looks. A submodule or a bare
  repository has no main checkout and keeps reading its own folder. The Workers
  line and a worker's brief name the path that was read.
- **Orca's agents and models (#197).** In an Orca pane or bot, setup step 1
  runs `orca agent installed --json`, then
  `orca agent models --agent <id> --json` for `claude` and `antigravity` when
  Orca lists them. A model id listed with an effort counts as detected for that
  `<model> <effort>`, with the route `orca --agent <id>`. Setup joins this set to
  the agent tool's models and the ids that `agy models` lists. An agent that
  Orca does not list is not an Orca route. Setup shows `codex`, `omp`, `gemini`
  and `claude-agent-teams` as found and gives them no route, because no role
  value names a model for them. The new reference
  [`references/orca-agents.md`](../plugin/skills/setup-hstack/references/orca-agents.md)
  holds the rules and tests the Orca variables itself. One line at the end of
  step 1 names those variables and points to it.
- **Each role shows what runs here (#197).** Step 3c shows, for each role, the
  alternative that runs in this session and its route, and lists the rest as
  fallbacks. A Claude-first line no longer reads as Claude-only.
- **Same-vendor check (#197).** Setup checks `interrogate reviewers` and
  `arena cross-judge pool` one line at a time. It flags a builder role
  (`feature, refactoring`, `bug-fix`, `perf-issue`, `hillclimb`) for each line
  that has no seat on another vendor. The Orca bot's independent check reads
  `interrogate reviewers` only, so the pool cannot stand in for it. Every branch
  of the check counts the vendors that run here, not the ones detected. An
  `inherit-parent` seat counts for no vendor, and an `inherit-parent` builder
  has the parent chat's vendor. With one vendor running here, setup says the
  check cannot run on another vendor and offers nothing to move. With two, it
  offers to put an alternative from the other vendor first in one seat, at the
  effort that step 3b gives it. The flag never blocks the write.
- **Review seats in step 6 (#197).** For each review role, setup names every
  seat with the vendor and route it runs on here. A seat that runs through
  `agy` spends Gemini Models quota, and `agy usage` shows it. Setup says that it
  is unobserved whether a start through Orca's `antigravity` agent spends the
  same quota. In an Orca bot this list replaces step 6's sentence about Claude
  Code and Neon through `agy`.
- **Orca bot start (#197).** Before a start, the bot checks that
  `orca agent installed --json` lists `claude` or `antigravity`, and that
  `orca agent models --agent <id> --json` lists the model at that effort. For
  `antigravity` that is the base id plus the effort. When either check fails,
  the ` or ` rule takes the role's next alternative, and the report names the
  alternative it skipped and why. The independent check's fallback seat is the
  first seat on `interrogate reviewers` that names a model and that
  `worker-start` can run by that check. The Start row records that Orca's
  catalog lists base ids with efforts. The fused id `gemini-4-neon-<effort>`
  with no `--effort` stays the observed start.

## Upgrade

Update the plugin in Claude Code, then restart the Claude Code process and start
fresh sessions. Check that the resolved payload reports 0.5.14.

```sh
claude plugin marketplace update hstack
claude plugin update hstack@hstack
```

In Codex, upgrade the marketplace and add the plugin again.

```sh
codex plugin marketplace upgrade hstack
codex plugin add hstack@hstack
```

The Antigravity copy follows no marketplace. Reinstall it by hand with
`agy plugin install`, then check that `agy plugin list` shows 0.5.14. Whether
the install overwrites an existing copy is unobserved.

A `.hstack/models.md` from an earlier setup keeps its role values. The file
format and the `# defaults: 4` marker are unchanged, so no setup rerun is
needed. A linked worktree that has its own `.hstack/models.md` keeps reading it.
To have a worktree read the main checkout's file, delete the worktree's copy.
In a linked worktree, a setup rerun now writes the main checkout's file unless
the worktree has its own.

The Bun install key is unchanged from 0.5.13: neither `package.json` nor
`bun.lock` in `hugues-mode/scripts/` changed.

## Validation

Static checks establish source and wiring contracts only. They ran at the
release head on macOS.

| Static release check | Result | Scope |
|---|---|---|
| `python3 -m unittest discover -s tests` | PASS, 668 cases | Current source, installed adapters, helper contracts and historical restoration driver. |
| `./scripts/check-plugin.sh` | PASS, 64 skills | Plugin layout, manifests, installed payload and the upstream-name guard. |
| `python3 scripts/check_core.py` | PASS, 554 archive files, 22 core playbooks | Canonical source and core workflow contracts. |
| `python3 scripts/upstream-diff.py check` | PASS, 554 ledger rows | Pinned upstream source and responsibility accounting. |
| `python3 scripts/check_whitespace.py` | PASS | Repository whitespace. |

Each of #196 and #197 passed the repository's `maintenance` check and the
`claude-review` bot review before merge.

The worktree change has one new source case. It runs the workers adapter's own
two commands in throwaway repositories. They find the main checkout from the
checkout and from its linked worktree, and they find none in a submodule or in
a bare repository's worktree.

The Orca observations:

- Orca 1.4.297 on macOS, 2026-12-08, from an Orca pane running Claude Code.
  `orca agent installed --json` listed `claude` (the default),
  `claude-agent-teams`, `codex`, `omp`, `gemini` and `antigravity`.
  `orca agent models --agent antigravity --json` listed `gemini-4-neon` and
  `gemini-4-hydrogen` at `low` through `xhigh`, `gemini-4-carbon` at `low`
  through `high`, three `gemini-pro-orchestrator` ids with no efforts, and
  `claude-opus-5-5` and `claude-sonnet-5-5` at `low` through `high`.
  `orca agent models --agent claude --json` listed `claude-opus-5-5`,
  `claude-fable-5-2`, `claude-sonnet-5-5` and `claude-haiku-5-5` and four
  aliases, each with the efforts `low`, `medium`, `high`, `xhigh` and `max`.
  `claude-opus-5-5` had `isDefault` set.
  `orca agent models --agent gemini` returned `capability_unsupported`.
- A Claude worker that a lead bot started on 2026-12-08 returned a receipt with
  `agent` `claude`, `model` `claude-sonnet-5-5` and `effort` `medium`.
- The first bot run of setup on 0.5.13, by a lead bot on 2026-12-08, detected
  Neon, Carbon and Hydrogen through `agy models` and showed them. It did not use
  Orca's agent or model lists.

The Bun helpers under `plugin/skills/hugues-mode/scripts/` and their suite are
unchanged since 0.5.13 and were not rerun.

## Known gaps

- No worker has been observed reading the main checkout's models file.
- No `orca agent` command has run from a bot chat. Whether a bot's agent list
  matches a pane's is unobserved.
- Orca's help says that an agent turned off in Settings is left out of
  `orca agent installed --json`, and that a query sends no task prompt. Neither
  statement is observed.
- An antigravity start with `--model gemini-4-neon --effort high` is unobserved.
  So are Orca starts of Carbon and Hydrogen, and Orca starts of Neon at an
  effort other than `high`.
- No setup run has applied the Orca display, the same-vendor check or the
  step 6 text. No observed setup run in an Orca bot on 0.5.13 or later carries
  these rules. [#193](https://github.com/hugues-vnsgn/hstack/issues/193) stays
  open for the bot path.
- Whether an antigravity start through Orca draws on the Gemini Models quota
  that `agy usage` shows is unobserved.
- Setup lists no other agent CLI found on `PATH`.
- The update from 0.5.13 to 0.5.14 is unobserved on every host. Whether
  `agy plugin install` overwrites an existing Antigravity copy is unobserved.
- The gaps listed in the [0.5.13 notes](RELEASE-0.5.13.md#known-gaps) carry over
  unless this page says otherwise.
