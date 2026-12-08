# Orca agents and routes

`setup-hstack` step 1 detects models from the host's agent tool and from `agy`.
In Orca this file adds Orca's own list of agents to that step. It also adds
rules to steps 3 and 6.

## When it applies

It applies in an Orca pane or an Orca bot, as the detection tests in the hosts
index decide. The workers adapter sends you to that index. Elsewhere, run step 1
as written and ignore this file.

## Detect the agents Orca can start

Run step 1 first. Then run these commands. Orca's help says a query sends no task
prompt and that the first query may open a temporary discovery session.

1. `orca agent installed --json` lists the agent CLIs Orca can start, with the ids that `--agent` takes. An agent turned off in Orca's Settings, under Agents, is left out. `default` marks the user's default agent. It does not choose a model for any role.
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
host's agent tool or `agy` in a pane.

Show every agent the first command lists, so the user sees what the team can
start. `codex`, `omp`, `gemini` and `claude-agent-teams` have no route here. No
role value names a model for them, and `orca agent models --agent gemini`
returns `capability_unsupported`, so do not query them or write a route for them.
When `orca` is missing or a command fails, detect nothing from Orca, say so, and
go on with step 1's sets.

## Routes by family

| Family | Vendor | Route in a pane | Route in a bot |
|---|---|---|---|
| `claude-*` | Anthropic | The host's agent tool, when step 1 detected the id there | `worker-start --agent claude`, per the Orca bot page |
| `gemini-4-*` | Google | `agy`, per [Gemini 4 Neon through agy](../../../adapters/host-agy.md) | `worker-start --agent antigravity`, per the Orca bot page |

A route runs here when something detected it and this session can start it. A
pane starts `claude-*` on its agent tool and `gemini-4-*` through `agy`. The Orca
pane page maps no antigravity start, so in a pane a `gemini-4-*` alternative that
only Orca lists is unverified. A bot starts every worker through `worker-start`.
There only an Orca route runs, and an alternative that only `agy` lists does not.

## Show what runs here (step 3c)

For each role, show the first alternative that runs here with its route. List the
other alternatives after it as fallbacks, each with its route, in the role's
order. A panel role gets one line per seat. A fallback with no route here says so.
A role with no alternative that runs here runs on `inherit-parent`, as the role
rules say.

```
feature, refactoring: claude-opus-5-5 xhigh on the agent tool. Fallback: gemini-4-neon xhigh through agy.
interrogate reviewers, seat 3: gemini-4-neon high through agy. Fallback: claude-opus-5-5 high on the agent tool.
```

In a bot, name the route as `orca --agent claude` or `orca --agent antigravity`.
This display keeps a Claude-first line from reading as Claude-only.

## Check that a review runs on another vendor than the builder

Take the vendors from the table above. Take the vendor each builder role runs on
here: `feature, refactoring`, `bug-fix`, `perf-issue` and `hillclimb`. Then take the vendor of every seat of `interrogate
reviewers` and of every value in `arena cross-judge pool`. An `inherit-parent`
seat has the vendor of the parent chat's model.

A builder role has no check on another vendor when no seat runs on a vendor
other than its own. Flag each such role in step 3c, and say which vendor the
seats share with it. The flag never blocks the write.

When step 1 or the Orca commands detected an alternative from another vendor that
runs here, offer to put it first in one seat. Show that seat's new value. Keep
its effort. With one vendor detected, say that the check cannot run on another
vendor, and offer nothing to move.

## Name the second-vendor seats (step 6)

The second vendor is the one no builder role runs on here. After step 6's
existing text, name each seat that runs on it, by role and seat. A `gemini-4-*`
seat spends Gemini Models quota, and `agy usage` shows that quota. For a
second-vendor seat on `claude-*`, say that hStack reads no quota line for it. To
keep a seat on one vendor, put that vendor's alternative first or delete the
other one.

## What was observed

Orca 1.4.297, 2026-12-08, from an Orca pane running Claude Code. Nothing was run
from a bot chat.

- `orca agent installed --json` listed `claude` (the default), `claude-agent-teams`, `codex`, `omp`, `gemini` and `antigravity`.
- `orca agent models --agent antigravity --json` listed `gemini-4-neon` and `gemini-4-hydrogen` at `low`, `medium`, `high` and `xhigh`, and `gemini-4-carbon` at `low`, `medium` and `high`. It listed three `gemini-pro-orchestrator` ids with no efforts, and `claude-opus-5-5` and `claude-sonnet-5-5` at `low` through `high`.
- `orca agent models --agent claude --json` listed `claude-opus-5-5`, `claude-fable-5-2`, `claude-sonnet-5-5` and `claude-haiku-5-5`, and the aliases `opus`, `fable`, `sonnet` and `haiku`.
- `orca agent models --agent gemini` returned the error `capability_unsupported`, with the text that the agent does not support `--model` at launch.
- A Claude worker that a lead bot started the same day returned a receipt with `agent` `claude`, `model` `claude-sonnet-5-5` and `effort` `medium`.
- The first bot run of setup on hStack 0.5.13, by a lead bot the same day, detected Neon, Carbon and Hydrogen through `agy models` and showed them. It did not use Orca's agent or model lists.

Unobserved:

- Any command on this page from a bot chat, and whether a bot's list matches a pane's.
- The claim in Orca's help that a query sends no task prompt. It is Orca's statement.
- An antigravity start with `--model gemini-4-neon --effort high`. The observed start uses `--model gemini-4-neon-high` and no `--effort`, as the Orca bot page says.
- The step 3c display, the same-vendor check and the step 6 text in a setup run. They are source rules only.
- Whether an antigravity start through Orca draws on the Gemini Models quota that `agy usage` shows.
