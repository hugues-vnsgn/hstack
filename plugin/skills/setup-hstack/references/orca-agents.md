# Orca agents and routes

`setup-hstack` step 1 detects models from the host's agent tool and from `agy`.
In Orca this file adds Orca's own list of agents to that step. It also adds
rules to steps 3 and 6.

## When it applies

It applies in an Orca pane, an Orca bot or an Orca chat. Test the environment and
never print a value. The first match wins.

- An Orca pane: `[ -n "${ORCA_TERMINAL_HANDLE-}" ]`, `[ -n "${ORCA_PANE_KEY-}" ]` or `[ -n "${ORCA_TAB_ID-}" ]` is true.
- An Orca bot: `[ -n "${ORCA_BOT_TOOLS_TOKEN-}" ]` is true and the three pane tests are false.
- An Orca chat: `[ -n "${ORCA_STRUCTURED_SESSION-}" ]` is true and the four tests above are false. It has the routes of a pane.

Never print the token. It is Orca's key to the bot tool relay. With none of
these set, run step 1 as written and ignore this file.

## Detect the agents Orca can start

Run step 1 first. Then run these commands. Orca's help says a query sends no task
prompt and that the first query may open a temporary discovery session.

1. `orca agent installed --json` lists the agent CLIs Orca can start, with the ids that `--agent` takes. Orca's help says an agent turned off in Settings, under Agents, is left out. That is unobserved here. `default` marks the user's default agent. It does not choose a model for any role.
2. For `claude` and `antigravity`, when listed, run `orca agent models --agent <id> --json`. Each entry of `result.models` has `id`, `label`, `isDefault` and `efforts[].value`.

A model id with an effort listed there counts as detected for `<model> <effort>`,
with route `orca --agent <id>`. Apply step 3b's effort rule to the efforts that
list offers. A model with no efforts counts for nothing, because every role value
ends in an effort. Count a model only under the agent its family routes to, so
`claude-*` ids from `claude` and `gemini-4-*` ids from `antigravity`. Ignore the
aliases `opus`, `fable`, `sonnet` and `haiku`, and any `claude-*` id that only
`antigravity` lists.

Union the result with step 1's sets: the agent tool's models and the ids `agy
models` lists. One alternative can have more than one route, and you keep each.
An agent that Orca does not list is not an Orca route. It does not remove the
host's agent tool or `agy` in a pane or chat.

Show every agent the first command lists, so the user sees what the team can
start. `codex`, `omp`, `gemini` and `claude-agent-teams` have no route here as
Orca agents. A model with a `/` runs in an omp terminal, in a pane or chat only. No role value
names a model for the other three, and `orca agent models --agent gemini`
returns `capability_unsupported`, so do not query them or write a route for them.
When `orca` is missing or a command fails, detect nothing from Orca, say so, and
go on with step 1's sets.

## Routes by family

| Family | Vendor | Route in a pane or chat | Route in a bot |
|---|---|---|---|
| `claude-*` | Anthropic | The host's agent tool, when step 1 detected the id there. In Google Antigravity and in omp, the `claude CLI` route of [Antigravity model roles](antigravity-models.md#what-to-detect) | `worker-start --agent claude`, per [Start a worker](../../../adapters/hosts/orca-bot-start.md) |
| `gemini-4-*` | Google | In Google Antigravity, `invoke_subagent` when step 1 detected the id there. Otherwise `agy`, per [Call Gemini through agy](../../../adapters/hosts/antigravity.md#call-gemini-through-agy) | `worker-start --agent antigravity`, per the same page |
| A model with a `/` | Its own | omp, per [omp model roles](omp-models.md#models-that-run-through-omp) | None: the next alternative |

A route runs here when something detected it and this session can start it. In a
pane or chat, the `claude`, `agy` or omp of a route opens in
[its own Orca terminal](../../../adapters/hosts/orca-worker.md), and a code review
runs in [the review lane](../../../adapters/hosts/orca-pane-one-shot.md). Neither
uses `orca --agent`. Both run `agy` itself, so there a `gemini-4-*` alternative
that only Orca lists is unverified. A bot starts every worker through `worker-start`.
There only an Orca route runs, and an alternative that only `agy` lists does not.
In a bot, a `gemini-4-*` alternative has the route `orca --agent antigravity`
only when Orca lists it at that effort and, when `agy models` runs without error
in the same shell, `agy models` also lists `<model>-<effort>`. When `agy` is
missing or `agy models` fails, keep Orca's list and mark the alternative
"unverified: agy models unreadable".
A vendor runs here when at least one detected model of its family has a route that
runs here. A vendor that was detected and has no route that runs here does not run
here.

## Show what runs here (step 3c)

For each role, show the first alternative that runs here with its route. List the
other alternatives after it as fallbacks, each with its route, in the role's
order. A panel role gets one line per seat. A fallback with no route here says so.
A role with no alternative that runs here runs on `inherit-parent`, as the role
rules say.

```
feature, refactoring: claude-opus-5-6 xhigh on the agent tool. Fallback: gemini-4-neon xhigh through agy.
interrogate reviewers, seat 3: gemini-4-neon high through agy. Fallback: claude-opus-5-6 high on the agent tool.
```

In a bot, name the route as `orca --agent claude` or `orca --agent antigravity`.
This display keeps a Claude-first line from reading as Claude-only.

## Check that a review runs on another vendor than the builder

Check `interrogate reviewers` and `arena cross-judge pool` one line at a time. The
Orca bot's independent check reads the `interrogate reviewers` line only, so a
seat in the pool does not stand in for it.

Take the vendor of each builder role: `feature, refactoring`, `bug-fix`,
`perf-issue` and `hillclimb`. It is the vendor of the first alternative that runs
here. An `inherit-parent` builder has the vendor of the parent chat's model. Take
the vendor of each seat of `interrogate reviewers` and each value of `arena
cross-judge pool` the same way. An `inherit-parent` seat counts for no vendor,
because its model depends on the session, and the bot chat's results page skips it for the
check. A seat with no alternative that runs here is an `inherit-parent` seat.

Flag a builder role for `interrogate reviewers` when no seat of that line is on
another vendor than the builder's. Flag it for `arena cross-judge pool` when no
value of that pool is. Show each flag in step 3c, say which line it is for, and
name the seats on the builder's vendor. The flag never blocks the write.

Base each branch on the vendors that run here, not on the vendors that were
detected.

- With one vendor running here, say the check cannot run on another vendor here, and offer nothing to move. The same holds with none.
- With two vendors running here, offer to write an alternative from the other vendor first in one seat of each flagged line. Show that seat's new value. Write the alternative at the effort step 3b gives it, not at the seat's effort. Carbon caps at `high`, so a `gemini-4-carbon` alternative at an `xhigh` target is written at `high`.

## Name the review seats (step 6)

After step 6's existing text, list each review role, `interrogate reviewers` and
`arena cross-judge pool`. For each seat or value, name the vendor and the route it
runs on here, as step 3c shows them. List an `inherit-parent` seat as
`inherit-parent`, with no vendor. In an Orca bot, each route is `orca --agent
claude` or `orca --agent antigravity`, because a bot starts every seat through
`worker-start`.

A seat run through `agy` spends Gemini Models quota, and `agy usage` shows that
quota. Whether a start through Orca's `antigravity` agent spends the same quota is
unobserved, and the list says so. hStack reads no quota line for a seat on
`claude-*`. To keep a seat on one vendor, put that vendor's alternative first or
delete the other one.

## What was observed

Orca 1.4.297, 2026-12-08, from an Orca pane running Claude Code.

- `orca agent installed --json` listed `claude` (the default), `claude-agent-teams`, `codex`, `omp`, `gemini` and `antigravity`.
- `orca agent models --agent antigravity --json` listed `gemini-4-neon` and `gemini-4-hydrogen` at `low`, `medium`, `high` and `xhigh`, and `gemini-4-carbon` at `low`, `medium` and `high`. It listed three `gemini-pro-orchestrator` ids with no efforts, and `claude-opus-5-5` and `claude-sonnet-5-5` at `low` through `high`.
- `orca agent models --agent claude --json` listed `claude-opus-5-5`, `claude-fable-5-2`, `claude-sonnet-5-5` and `claude-haiku-5-5`, and the aliases `opus`, `fable`, `sonnet` and `haiku`. Each of the eight entries listed the efforts `low`, `medium`, `high`, `xhigh` and `max`, and `claude-opus-5-5` had `isDefault` set.
- `orca agent models --agent gemini` returned the error `capability_unsupported`, with the text that the agent does not support `--model` at launch.
- A Claude worker that a lead bot started the same day returned a receipt with `agent` `claude`, `model` `claude-sonnet-5-5` and `effort` `medium`.
- The first bot run of setup on hStack 0.5.13, by a lead bot the same day, detected Neon, Carbon and Hydrogen through `agy models` and showed them. It did not use Orca's agent or model lists.
- On 2026-12-09, a setup run of hStack 0.5.14 in a lead bot's chat used both `orca agent` commands and got the same lists as the pane. It showed the route of each role, ran the same-vendor check, which flagged nothing, and named the review seats. `scripts/detect.py` did not exist yet.

Orca 1.4.306 and `agy` 1.5.29, 2026-12-12, from an Orca pane running Claude Code.
`scripts/detect.py` ran against a scratch repository with no models file, so it
showed the step 5 shape.

- `agy models` listed only `gemini-4-hydrogen`, at `low` through `xhigh`. `orca agent models --agent antigravity --json` still listed Neon, Carbon and Hydrogen.
- Every review seat ran on Anthropic in the pane. The script flagged all four builder roles on both review lines and offered a Hydrogen-first seat for each line.
- `orca agent models --agent claude --json` also listed `claude-fable-5-2[1m]`, which the script leaves out.

Unobserved:

- Orca's help says an agent turned off in Settings, under Agents, is left out of `orca agent installed --json`. That behavior is unobserved.
- The claim in Orca's help that a query sends no task prompt. It is Orca's statement.
- An antigravity start with `--model gemini-4-neon --effort high`. The observed start uses `--model gemini-4-neon-high` and no `--effort`, as the bot chat's start page says.
- Orca starts of `gemini-4-carbon` and `gemini-4-hydrogen`, and Orca starts of `gemini-4-neon` at an effort other than `high`.
- A whole setup run that uses `scripts/detect.py`, in a pane or a bot. Only the script's output above was seen.
- Whether an antigravity start through Orca draws on the Gemini Models quota that `agy usage` shows.
