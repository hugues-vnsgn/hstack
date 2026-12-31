---
name: setup-hstack
description: Configure hStack's model and reasoning budget per role. Use when setting up hStack or changing which models it uses.
---

## Host invocation contract

Before tools, read [host contract](../../adapters/host.md) in full, then apply.
The host contract governs how this skill reaches any sibling dependency.

# Setup hStack

Write `.hstack/models.md` at the project root: the model-role file every hStack skill reads before it picks a worker's model.

## Role values

A role value is one or more alternatives joined by ` or `, such as `claude-opus-5-6 high or gemini-4-hydrogen high`. Each alternative is a model and an effort.

- The model is `inherit-parent` or a real slug: a full Claude model ID such as `claude-opus-5-6` or `claude-sonnet-5-6`, or a Gemini model, `gemini-4-neon`, `gemini-4-carbon` or `gemini-4-hydrogen`, which run only through `agy` per [Call Gemini through agy](../../adapters/hosts/antigravity.md#call-gemini-through-agy). Full IDs pin the version an alias can drift from. When Claude Code's Agent tool accepts only aliases for `model`, pass the ID's alias: `claude-haiku-5-5` is `haiku`, `claude-sonnet-5-6` is `sonnet`, `claude-opus-5-6` is `opus`, and `claude-fable-5-2` is `fable`. `inherit-parent` leaves `model` unset, so the worker runs on the parent chat model. It is valid on every host.
- A model id with a `/` runs through omp on every host, as [omp model roles](references/omp-models.md#models-that-run-through-omp) says. It is omp's exact `<provider>/<model-id>`, never a Claude or Gemini model. It bills the user's provider per token, so write one only when the user asks for it or their file names it. No default, tier or fallback holds one.
- The effort is the last token, on the ladder `xhigh` > `high` > `medium` > `low`. It sets the agent tool's effort. No role runs above `xhigh`, so setup never writes `max`.
- A host runs the first alternative its agent tool accepts or `agy` runs. Antigravity and omp also run `claude-*` alternatives through the `claude` CLI. So one file serves every host: a single-model role lists the current host's model first and the other hosts' alternatives after it. With no such alternative, the role runs on `inherit-parent` at the first alternative's effort.
- A panel role (arena runners, interrogate reviewers) holds a comma-separated list, and one subagent runs per entry, `inherit-parent` entries included, so the list length sets the count. Give each seat a model for every host and alternate which comes first, to use distinct available models where possible: `claude-fable-5-2 high or gemini-4-carbon high, gemini-4-neon high or claude-opus-5-6 high` runs Fable against Neon in Claude Code with `agy`, and Fable against Opus without it. Distinct models give model diversity; a repeated model gives process independence.
- `arena cross-judge pool` is also a list, but Arena runs one judge. It tries values from another vendor than the parent's first, then values whose model differs from the parent's, in list order, so order it by preference. An `inherit-parent` value never judges. `swarm workers` is the default model for every worker unless a race or comparison assigns another model per arm.

## Model tiers

Step 5 gives each role a tier. When a vendor's model list changes, keep the tier and map it to that vendor's current model. Effort is the tier's default, the value a role mapped to that tier starts from.

| Tier | Claude | Gemini through `agy` | Effort | Roles |
|---|---|---|---|---|
| Primary | `claude-opus-5-6` | `gemini-4-neon` | `xhigh` | Code delegates, judgment and prose |
| Light | `claude-opus-5-6` | `gemini-4-hydrogen` | `high` | Swarm workers, trivial mechanical edits, verification, the cross-judge, one seat in each panel |
| Fable seat | `claude-fable-5-2` | `gemini-4-carbon` | `high` | One seat in each panel, never a single-model role |

A role's effort moves off its tier default only through the budget in step 3 and the router's match-the-model rule. The Claude models accept `low` through `max`, and `agy` offers Neon and Hydrogen at `low` through `xhigh` and Carbon at `low` through `high`. No role runs above `xhigh`.

The Gemini-first entry in each panel and in the cross-judge pool names the Primary tier's Gemini model at the Light effort, so `agy` still adds a second vendor on Neon. A Fable seat names the Primary tier's Claude model as its next alternative, so a host whose agent tool does not accept Fable runs the seat on Opus. Fable runs outside a panel only when the user names it or two Opus runs of the same brief fail its check.

## Steps

### 1. Detect available models

Read the `model` and effort values your host's native agent tool accepts from its own schema in this session. In Claude Code that is the Agent tool's `model` enum and its `effort` enum. A full Claude ID counts as detected when the enum lists it, or lists its alias and that alias resolves to the ID. On the Anthropic API each alias in the tier table resolves to its ID. A set `ANTHROPIC_DEFAULT_<FAMILY>_MODEL` must name the same ID, and on Bedrock, Vertex or Foundry the aliases name older models, so the role needs a choice. When the schema offers no model choice, the detected set is empty and every role stays on `inherit-parent`, except in omp, where [omp model roles](references/omp-models.md) keeps each role's models. Never write a real slug you have not confirmed is available, except the other hosts' alternatives, which step 4 lists as unverified. A model with a `/` is confirmed only when `omp models` lists it at that effort.

Then detect Gemini 4 Neon, Gemini 4 Carbon and Gemini 4 Hydrogen. Run `command -v agy`, then `agy models`, which lists model ids and sends no prompt. Each `gemini-4-neon-<effort>` id it lists counts as detected for the `gemini-4-neon <effort>` alternative, each `gemini-4-carbon-<effort>` id for the `gemini-4-carbon <effort>` alternative and each `gemini-4-hydrogen-<effort>` id for the `gemini-4-hydrogen <effort>` alternative, as [Call Gemini through agy](../../adapters/hosts/antigravity.md#call-gemini-through-agy) states. Without `agy`, or when `agy models` fails, no Neon, Carbon or Hydrogen alternative is detected.

Run these checks with `python3 <skill dir>/scripts/detect.py --agent-tool <models> --efforts <efforts> --parent <model ID>`, where `<skill dir>` is the folder that holds this file. Pass the `model` and effort values from the agent tool's schema, comma-separated, such as `--agent-tool opus,sonnet,haiku,fable --efforts low,medium,high,xhigh,max` in Claude Code, and your own model ID as `--parent`. The script sends no prompt. It applies this step's rules, runs `agy models`, and in Orca runs the reference below. It also looks for `omp`, and reads its model list only when a role names a model with a `/` or you pass `--omp-search`. It checks `PATH` for a fixed list of four other agent CLIs, the script's `OTHER_CLIS`, and lists each one it finds. No role value names a model for those CLIs, so the script reads no model list from them. Show the user its **CLIs found** section.

When an `ORCA_TERMINAL_HANDLE`, `ORCA_PANE_KEY`, `ORCA_TAB_ID`, `ORCA_BOT_TOOLS_TOKEN` or `ORCA_STRUCTURED_SESSION` variable is set, read [Orca agents and routes](references/orca-agents.md) in full. It adds Orca's agents to this step and rules to steps 3 and 6.

### 2. Load current state

The starting role values are the file shape shown in step 5 below. If `.hstack/models.md` already exists, read it and treat its `# budget` line and its role values as the current choices. If `.hstack/models.md` is absent and `.huguesstack/models.md` exists, read the legacy file and tell the user to move it. Treat its values as the current choices. Otherwise start from those values. A line whose role is not in step 5 is from a retired role. Drop it without asking. The retired roles include `hardest tasks`, `how explorer`, `how explainer`, `why investigators`, `why synthesizer`, `architect runners`, `reflect tooling` and `reflect judgment, divergent, synthesizer`.

A file without a `# defaults: 5` line comes from an older setup. In that file only, make these changes before step 3, without asking:

- `claude-opus-5-5` becomes `claude-opus-5-6` and `claude-sonnet-5-5` becomes `claude-sonnet-5-6`, each at its effort. They are the old defaults. In a file with `# defaults: 5`, treat them like any other model.
- `# budget: unlimited` becomes `large`, because no role runs above `xhigh`.

Mention these changes and the dropped roles once in step 6.

### 3. Budget, map, and confirm

**(a) Ask for a budget.** Prefer AskQuestion over free text. Offer these three options with these exact labels, and name the current budget when the file records one. With no file, say that `large` matches the skill defaults.

- `large — xhigh reasoning`
- `medium — high reasoning`
- `small — medium reasoning`

**(b) Apply it.** Build the working table from the step 5 values, and on a re-run keep the models or list of any role whose models differ from its step 5 value. Each role has a target effort, which is its step 5 effort moved by the budget. `large` keeps it, `medium` lowers it one step, and `small` lowers it two steps, on the ladder `xhigh` > `high` > `medium` > `low`. A target at the bottom of the ladder stays there. Set the effort of every alternative in the role, panel and `inherit-parent` entries included, to the role's target. If the agent tool does not accept that effort for that model, use its highest accepted effort below the target, else mark the role as needing a choice. So `medium` turns `claude-opus-5-6 xhigh or gemini-4-neon xhigh` into `claude-opus-5-6 high or gemini-4-neon high` and `claude-opus-5-6 high or gemini-4-hydrogen high` into `claude-opus-5-6 medium or gemini-4-hydrogen medium`. Carbon has no `xhigh`, so a `gemini-4-carbon` alternative at an `xhigh` target is written at `high`.

**(c) Show the roles and confirm.** Show every role with its value, marking any current-host slug not in the detected set as needing a choice. A role that also lists a detected current-host alternative needs no choice: drop the undetected one, say so, and the role runs the next. Also list each line step 2 dropped. Pipe the working table, in the step 5 shape, to the script with step 1's `--agent-tool`, `--efforts` and `--parent` values and `--roles -`, and show its **Roles** and **Same-vendor check** sections. Without them, the script cannot tell which models the agent tool runs. **Roles** gives one line per role or panel seat: the alternative that runs here and its route, then each fallback with its route or the reason it has none. **Same-vendor check** names each builder role that has no seat on another vendor in `interrogate reviewers` or in `arena cross-judge pool`. When two vendors run here and a seat of that line holds an alternative from the other vendor that runs here, the section offers that seat with that alternative first. A flag never blocks the write. Ask whether to accept as-is or change specific roles, offering the detected models at `xhigh` or below plus `inherit-parent` as the options. When `omp` was found, say once that a role can also run a model through omp, billed per token, and add none unasked. Prefer AskQuestion over free text.

### 4. Validate

Every real slug written for the current host must be in the detected set and at `xhigh` or below. The other hosts' alternatives (Cursor models when setup runs in Claude Code, Claude model IDs when it runs in Cursor, and so on) cannot be confirmed here: keep them and list them as unverified. Keep each `gemini-4-neon`, `gemini-4-carbon` or `gemini-4-hydrogen` alternative that step 1 did not detect too, and list it as unverified. `inherit-parent` always passes. If a chosen real slug is not available, stop and ask again.

In Cursor, read [Cursor model roles](references/cursor-models.md) first and follow it: detect the Cursor model ids from the agent tool's own schema in the session, and put the detected id first in each role's alternatives.

In Antigravity, read [Antigravity model roles](references/antigravity-models.md) before step 1 and follow it: pass `--host antigravity` to every script run, so single-model roles run Gemini first and each `claude-*` alternative routes to the `claude` CLI.

In omp, read [omp model roles](references/omp-models.md) before step 1 and follow it: pass `--host omp` to every script run, so each `claude-*` alternative routes to the `claude` CLI and each `gemini-4-*` alternative to `agy`.

### 5. Write the file

Write `.hstack/models.md` in the current worktree when it already exists there, or when there is no `<main>`. Otherwise write `<main>/.hstack/models.md`, so that the next read finds it. [Workers and models](../../adapters/workers.md#model-defaults-and-role-labels) defines `<main>`. Write only after the user confirms, and only where you have write access.

Give the file the `# defaults: 5` line, a `# budget` line naming the chosen label and the effort that label names, and one line per role, using the role labels in [workers and models](../../adapters/workers.md#model-defaults-and-role-labels). Overwrite the whole file so re-runs stay idempotent. Setup writes only `.hstack/`; it never writes or deletes `.huguesstack/`. Shape:

```
# hStack model roles. One line per role. Delete a line to fall back to the skill default.
# Value: alternatives joined by ` or `, each `<model> <effort>`. Claude models are full IDs; Claude Code passes the alias when its agent tool accepts only aliases. A host runs the first one its agent tool accepts or `agy` runs. Antigravity and omp run `claude-*` through the `claude` CLI. The `gemini-4-*` models never run on the agent tool of Claude Code, Codex, Cursor or omp. Panel seats alternate which vendor's model comes first. `inherit-parent` leaves the agent tool's `model` unset. Each comma-separated panel entry runs one subagent.
# defaults: 5
# budget: large (xhigh)
feature, refactoring: claude-opus-5-6 xhigh or gemini-4-neon xhigh
bug-fix: claude-opus-5-6 xhigh or gemini-4-neon xhigh
perf-issue: claude-opus-5-6 xhigh or gemini-4-neon xhigh
hillclimb: claude-opus-5-6 xhigh or gemini-4-neon xhigh
judgment and prose: claude-opus-5-6 xhigh or gemini-4-neon xhigh
arena runners: claude-fable-5-2 high or claude-opus-5-6 high or gemini-4-carbon high, claude-opus-5-6 high or gemini-4-hydrogen high, gemini-4-neon high or claude-opus-5-6 high
arena cross-judge pool: claude-opus-5-6 high or gemini-4-hydrogen high, gemini-4-neon high or claude-opus-5-6 high
swarm workers: claude-opus-5-6 high or gemini-4-hydrogen high
interrogate reviewers: claude-fable-5-2 high or claude-opus-5-6 high or gemini-4-carbon high, claude-opus-5-6 high or gemini-4-hydrogen high, gemini-4-neon high or claude-opus-5-6 high
```

### 6. Confirm

Tell the user the file was written and that each skill reads it at its next role selection. Re-running this skill updates it. If step 2 changed a model or the budget or dropped a retired role, say so once. Name the alternatives step 4 left unverified. Re-running setup on the other host, or after installing `agy`, confirms them. Run the script again with step 1's `--agent-tool`, `--efforts` and `--parent` values and `--roles .hstack/models.md`, and show its **Review and second-vendor seats** section. It names each review seat and each seat that runs on another vendor than `--parent`, with its route. A seat on `agy` or Orca's `antigravity` agent also shows the Gemini Models quota that `agy usage` reports, with each reset time. To keep a seat on one vendor, put that vendor's alternative first or delete the other one.

### 7. Offer a verification skill (optional)

Check whether the project has a way to drive the real app for proof: a project `verify-*` skill or an existing harness. If it has neither, offer once: "want a project-local verification skill, so agents can drive the app the way a user does and prove changes work? I can generate one." On no, move on without pushing. Model setup is complete either way.

For a mobile project, [mobile proof](../hugues-mode/playbooks/mobile-proof.md) needs a project `verify-<app>` skill, so make the offer even when a harness or device tools already exist. Reuse the existing harness in the generated recipe; XcodeBuildMCP or jev-ios-bridge availability alone does not supply that recipe. If generation is declined, finish model setup and explicitly hold dependent mobile proof until the recipe is available. For an existing recipe, preserve native invocation controls: unavailable, disabled, denied or unknown invocation holds dependent proof; do not replace it to evade that hold.

On yes, read `create-verification-skill`'s SKILL.md in full as the bundled reference and follow it, resolved from its own file or the plugin root, never the consumer workspace. Report a generated but unproved recipe as a draft with its blocker. Before later mobile proof, invoke the project recipe through the host's native mechanism; writing the file does not establish discovery or permission.

For a manual handoff, show `/hstack:create-verification-skill` in Claude Code, `$hstack:create-verification-skill` in Codex or `/skill:create-verification-skill` in omp, using the active host's discovered entry. End by reporting model setup and verification readiness separately, including any held proof.

### 8. Offer a formal verification skill (optional)

Check whether the project already has a formal verification skill (a project skill that runs a model checker, a proof, or another verifier against the code). If not, offer once: "want a formal verification skill, so agents can prove a key property of your code holds in every case in scope, not only the cases tests reach? I can generate one with /create-formal-verification-skill." On yes, read `create-formal-verification-skill`'s SKILL.md in full as the bundled reference and follow it, resolved from its own file or the plugin root, never the consumer workspace. For a manual handoff, show `/hstack:create-formal-verification-skill` in Claude Code, `$hstack:create-formal-verification-skill` in Codex or `/skill:create-formal-verification-skill` in omp. On no, move on without pushing.
