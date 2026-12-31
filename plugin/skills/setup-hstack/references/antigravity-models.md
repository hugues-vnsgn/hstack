# Antigravity model roles

`setup-hstack` writes one `.hstack/models.md` for every host. This file covers
setup in Google Antigravity, in the `agy` CLI or the desktop app. It changes what
steps 1, 3c and 6 detect and show. It never changes the file that step 5 writes.

If `.hstack/models.md` is absent and `.huguesstack/models.md` exists, read the legacy file and tell the user to move it.

## When it applies

It applies when the session-start context says "This session runs in Google
Antigravity". Then pass `--host antigravity`
to every `scripts/detect.py` run in steps 1, 3c and 6, with step 1's other flags.

## Why setup keeps the file's order

Claude Code reads the same file and also runs `gemini-4-*` through `agy`. A
Gemini-first line would start its builders on Neon. So setup writes the step 5
shape unchanged, and Antigravity reads each single-model line Gemini first, per
[Workers and models](../../../adapters/workers.md#model-defaults-and-role-labels).

## What to detect

Run step 1 as written. The script then applies these rules.

- The agent tool, `invoke_subagent`, starts only `gemini-4-*` ids. Pass the model values its schema lists to `--agent-tool` as they are, such as `Gemini Neon (High)`. The script finds each one's id in `agy models`. When the schema offers no model choice, pass `--agent-tool ""`. A `claude-*` id it lists never counts for it.
- `agy` starts only `gemini-4-*` ids, read from `agy models` as step 1 says. A `claude-*` id that `agy models` lists never counts.
- The `claude CLI` route starts every `claude-*` alternative, as a `worker.py` job with `harness: claude`. In an Orca pane or chat, only a code review runs so, and any other worker opens in [its own terminal](../../../adapters/hosts/orca-worker.md). The route exists when `command -v claude` finds `claude`. The script never runs `claude`.

**CLIs found** names the host, then a `claude CLI` line with the path it found, or
`claude is not on PATH`.

## What to show

Show **Roles** as the script prints it. Each single-model role shows its
`gemini-4-*` alternatives first, in line order, then its other alternatives in
line order. A [model that runs through omp](omp-models.md#models-that-run-through-omp)
keeps its place in the line. Panel seats and `arena cross-judge pool` keep their order. A
`claude-*` alternative runs through the `claude CLI` when `claude` was found. Without
it, each `claude-*` alternative has no route, and the reason says so.

**Same-vendor check** counts Anthropic as running here when `claude` was found,
beside Google. The check then runs across both vendors. Without `claude`, only
Google runs here, so the check flags each builder role as on any one-vendor host.

In an Orca bot, the bot's own routes stand, and the `claude CLI` route does not
start workers there.

## What stays unverified

- A `claude-*` alternative on the `claude CLI` route. `claude` lists no models without a prompt. In an Orca pane or chat, an id that `orca agent models --agent claude --json` lists at that effort counts as verified, per [Orca agents and routes](orca-agents.md).
- The other hosts' alternatives, as step 4 says.

Name each one in step 6.

## What was observed

In headless `agy` 1.6.2, `invoke_subagent` listed Gemini models by display name and effort, and no Claude model. Unobserved:

- A setup run in Antigravity that applies these rules, in the CLI or the desktop app.
