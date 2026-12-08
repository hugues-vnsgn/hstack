# hStack, next release (unreleased)

These notes collect merged changes for the next version. The release that ships
them renames this file to its version and fills in the release checks.

## What's new

In an Orca pane or bot, `/hstack:setup-hstack` now finds the agents and models
Orca can start, shows which one each role runs on and through what, and warns
when no review seat runs on another vendor than the builders (#193). Elsewhere
setup runs as before.

- **Orca's agents and models.** Step 1 runs `orca agent installed --json`, then
  `orca agent models --agent <id> --json` for `claude` and `antigravity` when
  listed. A model id listed with an effort counts as detected for that
  `<model> <effort>`, with route `orca --agent <id>`. Setup joins this set to the
  agent tool's models and the ids `agy models` lists. An agent Orca
  does not list is not an Orca route. `codex`, `omp`, `gemini` and `claude-agent-teams` are
  shown as found and get no route, because no role value names a model for them.
  The new reference
  [`references/orca-agents.md`](../plugin/skills/setup-hstack/references/orca-agents.md)
  holds the rules. It tests the Orca variables itself, so a direct
  `/hstack:setup-hstack` run needs no other page to know it is in Orca. One line
  at the end of step 1 names those variables and points to it.
- **Each role shows what runs here.** Step 3c shows, per role, the alternative
  that runs in this session with its route, and lists the rest as fallbacks. A
  Claude-first line no longer reads as Claude-only.
- **Same-vendor check.** Setup checks `interrogate reviewers` and `arena
  cross-judge pool` one line at a time. It flags a builder role (`feature,
  refactoring`, `bug-fix`, `perf-issue`, `hillclimb`) for each line that has no
  seat on another vendor. The Orca bot's independent check reads
  `interrogate reviewers` only, so the pool cannot stand in for it. Every branch
  rests on the vendors that run here, not the ones detected. An `inherit-parent`
  seat counts for no vendor, and an `inherit-parent` builder has the parent
  chat's vendor. With one vendor running here, setup says the check cannot run
  on another vendor here and offers nothing to move. With two, it offers to
  write an alternative from the other vendor first in one seat, at the effort
  step 3b gives it. The flag never blocks the write.
- **Review seats in step 6.** For each review role, setup names every seat with
  the vendor and route it runs on here. A seat run through `agy` spends Gemini
  Models quota, and `agy usage` shows it. Whether a start through Orca's
  `antigravity` agent spends the same quota is unobserved, and setup says so. In
  an Orca bot this list replaces step 6's sentence about Claude Code and Neon
  through `agy`.
- **Orca bot start.** Before a start, the bot checks that
  `orca agent installed --json` lists `claude` or `antigravity` and that
  `orca agent models --agent <id> --json` lists the model at that effort, the
  base id plus the effort for `antigravity`. When either check fails, the ` or `
  rule takes the role's next alternative and the report says which one it
  skipped and why. The independent check's fallback seat is the first one on
  `interrogate reviewers` that names a model and that `worker-start` can run by
  that check. The Start row records that Orca's catalog lists base ids with efforts, while
  the fused id `gemini-4-neon-<effort>` with no `--effort` stays the observed
  start.
- **Worktrees read the main checkout's models file.** Projects often keep
  `.hstack/` out of git, so a linked worktree had no `.hstack/models.md` and the
  helpers a worker started ran on the built-in defaults instead of the owner's
  roles. Seen on 2026-12-08 in a project bot's workers. The
  [workers adapter](../plugin/adapters/host-workers.md) now places the file in the
  main checkout, found with a guarded `git rev-parse` check. A linked worktree
  without its own file reads the main checkout's file, then the legacy files,
  then the defaults, and setup writes where the next read looks. A submodule
  or a bare repository has no main checkout and keeps reading its own folder.
  Unobserved: a worker reading the main checkout's file.

## Validation

- The README's five source commands pass at the pull request head.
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

## Known gaps

Unobserved: any `orca agent` command from a bot chat, and whether a bot's agent
list matches a pane's. Also unobserved are Orca's help statement that an agent
turned off in Settings is left out of `orca agent installed --json`, Orca's own
statement that a query sends no task prompt, an antigravity start with
`--model gemini-4-neon --effort high`, Orca starts of Carbon and Hydrogen, Orca
starts of Neon at an effort other than `high`, a setup run that applies the
display, the same-vendor check or the step 6 text, and whether an antigravity
start through Orca draws on the Gemini Models quota that `agy usage` shows.

Not covered by this change: setup lists no other agent CLI found on `PATH`, and
no observed setup run in an Orca bot on 0.5.13 or later carries these rules.
