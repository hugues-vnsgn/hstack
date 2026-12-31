# Workers and models

A worker is a subagent or CLI process that does one assignment and never passes it on.

## Check for Orca first

Run this:

```sh
if [ -n "${ORCA_TERMINAL_HANDLE-}${ORCA_PANE_KEY-}${ORCA_TAB_ID-}" ]; then echo pane
elif [ -n "${ORCA_BOT_TOOLS_TOKEN-}" ]; then echo bot
elif [ -n "${ORCA_STRUCTURED_SESSION-}" ]; then echo chat
else echo none; fi
```

- `pane` or `chat`: read [orca-pane.md](hosts/orca-pane.md) in full.
- `bot`: read [orca-bot.md](hosts/orca-bot.md) in full. Never print the token.
- `none`: you are outside Orca, even if its app is running.

## Write the brief

Give every worker:

1. Except for the mobile regression worker, a first line that says `Read <path>/worker.md before anything else.`, where `<path>` is the absolute path of `<plugin>/skills/hugues-mode`.
2. Absolute paths to the mode's SKILL.md, the skills folder, [host.md](host.md), the models file you read, and [mobile workflows](../skills/hugues-mode/references/mobile-workflows.md) when it applies.
3. The exact base and head, the scope it may write, the check that proves success, and where evidence goes.
4. The absolute path of each language skill its files need, and the SQL skill's safety line.

Also:

- On Claude Code, a subagent's Write tool can refuse a report file. Ask for findings in its final message and write it yourself.
- Only a worker that may write to the evidence store keeps a `checklist.md`. If it kept one, [worker.md](../skills/hugues-mode/worker.md)'s `check_records.py` command must pass on its folder before you accept its work.
- You write every `verdict-<n>.md` from the reviewer's answer.
- On Codex, tell a `hugues-agent` to read [codex.md](hosts/codex.md), then the mode, and to report the mode's path, line count and `##` headings. Until they match the SKILL.md you named, count no step as done. A prompt typed into Codex starts with `$hstack:hugues-mode`. Not yet seen.
- A general-purpose worker gets source, adapter and fixture paths. Unless its reading list is closed, have it read the mode's SKILL.md as reference, never run it.
- Outside an Orca bot chat, make each checkout with `git worktree add`, and after a verdict `git worktree remove` the reviewer's, without `--force`.
- If the host cannot give a phase the isolation or parallelism it needs, mark it blocked.

## Pick the agent

| Role | Claude Code | Codex |
|---|---|---|
| `hugues-agent`, `hugues-comment-sicko` | `subagent_type: "hstack:<role>"` | A fresh worker that follows `<plugin>/agents/<role>.md`, never a generic one |
| A skill's own worker | The type that the skill names | A fresh worker with the skill's prompt |

- Never replace a skill's own worker with `hugues-agent`. Fill the placeholders in its prompt file. Keep its read-only setting, model, worker count, order and isolation.
- Agent mode gives a worker the host's tools, but no permission to write to or query outside sources. Report a missing tool as a gap.

## Pick the route

| You run in | `claude-*` | `gemini-4-neon`, `-carbon`, `-hydrogen` | `<provider>/<id>`, [through omp](hosts/omp.md#call-a-model-through-omp) |
|---|---|---|---|
| Claude Code | Agent tool | `worker.py` or `agy -p` | `worker.py` |
| Codex | Its agent tool, else the next alternative | `worker.py` or `agy -p` | `worker.py` |
| Antigravity | `worker.py` with `harness: claude` | `invoke_subagent`, `worker.py` or `agy -p`, per [antigravity.md](hosts/antigravity.md#start-a-worker) | `worker.py` |
| omp | `worker.py` with `harness: claude` | `worker.py` or `agy -p` | `worker.py` |
| Orca bot chat, any host | `worker-start --agent claude` | `worker-start --agent antigravity` | None |

- **In an Orca pane or chat,** where the table or a rule below says `worker.py` or `agy -p`, do this instead:
  - A code review whose verdict counts gets [the review lane](hosts/orca-pane-one-shot.md). That is an interrogate reviewer, arena's cross-judge, the reviewer of [One review](../skills/hugues-mode/playbooks/opening-a-pr.md#one-review), a verifier, or Factory run's Claude reviewer.
  - Every other job, such as a build, an arena runner, research or an audit, gets [its own Orca terminal](hosts/orca-worker.md).

  The Agent tool and `invoke_subagent` stay.
- Not yet seen: Codex rejecting a Claude ID or running `agy`.
- When a step requires Claude, as Factory run's review does, take no other model. Outside Claude Code and Orca bot chats, start it with `worker.py` and `harness: claude`.
- `python3 "<plugin>/adapters/worker.py" --help` explains jobs, states and exit codes. [Call Gemini through agy](hosts/antigravity.md#call-gemini-through-agy) lists the checks to run first.
- **Access.** Use `read` for research and review, `edit` to change files or write repros, and `owner-approved` only when the task says the owner approved it.
- **Commands.** In a `worker.py` or `agy -p` run, one command outside the access and `allow` ends it `denied`. List every command the job needs in `allow`, and say in the brief to run no other. [Gemini](hosts/antigravity.md#start-a-gemini-worker) needs exact wording. If you cannot list them, use an agent-tool worker.
- **Rejected runs.** Before you discard a `denied` or `failed` run, read its `structured` and `text`. If `git status` shows that it changed files, start the next alternative in a fresh checkout of the same base.
- Never retry around a denial or classifier block.

## Model defaults and role labels

**Find the models file.** Read the first that exists:

1. `.hstack/models.md` in this worktree.
2. `<main>/.hstack/models.md`, for a linked worktree.
3. `.huguesstack/models.md` here, then in `<main>`. Tell the user to move it.
4. The defaults below.

`<main>` is `dirname "$(git rev-parse --path-format=absolute --git-common-dir)"`, only when `git -C <main> rev-parse --show-toplevel` prints `<main>`.

| Role labels | Default |
|---|---|
| `feature, refactoring`, `bug-fix`, `perf-issue`, `hillclimb`, `judgment and prose` | `claude-opus-5-6 xhigh or gemini-4-neon xhigh` |
| `swarm workers`, also for mechanical edits and all verification | `claude-opus-5-6 high or gemini-4-hydrogen high` |
| `arena runners`, `interrogate reviewers` | `claude-fable-5-2 high or claude-opus-5-6 high or gemini-4-carbon high`, `claude-opus-5-6 high or gemini-4-hydrogen high`, `gemini-4-neon high or claude-opus-5-6 high` |

A role's line in the file overrides the default and any model named in arena, swarm or interrogate. If the file has no `# defaults: 5` line, read `claude-opus-5-5` as `claude-opus-5-6` and `claude-sonnet-5-5` as `claude-sonnet-5-6`, honor the rest, and tell the user once per session to rerun `/setup-hstack`, or add that line to keep 5.5.

**Pick the model,** in this order:

1. Keep the line's order. Never reorder the file. Only in Antigravity, a single-model role (first two rows above) tries its `gemini-4-*` alternatives before `claude-*` ones.
2. Take the first alternative that the host's tool lists and accepts, or that the CLI of its [route](#pick-the-route) runs. When Claude Code's Agent tool takes only aliases, `claude-opus-5-6 xhigh` or `claude-opus-5-6-xhigh` becomes `model: "opus"` and `effort: "xhigh"`. Drop a `-fast` ending, except from `<provider>/<model-id>`.
3. If none is accepted, use `inherit-parent` at the first alternative's effort. But if the skill requires a family, mark the seat blocked and ask for a choice. Never call a blocked seat done. In omp, [hold the final review](hosts/omp.md#hold-the-final-review).
4. For `inherit-parent` or `auto`, leave out `model`. This holds only for the role that names it.
5. If the tool then rejects your pick, use the skill's own fallback. If that runs out, leave out `model` and say so.

A model is rejected when an error calls it invalid or omits it from the valid list. Never pass it again, and skip any fallback that names it.

**Fit the effort,** and change nothing else:

1. Start from the role's level. Panel seats and verification keep it. For another role, raise it one step, up to `xhigh`, for the hardest work. Lower it one step for judgment, two or more for routine work.
2. If the family has no such level, use its nearest one.
3. If the tool rejects your change, use the role's own value and say so. If it rejects that too, use the skill's fallback, or the next alternative if none.
4. If the tool has no effort setting, the worker runs at the host's effort. Say so.

**Run a panel.** Start one worker per entry, `inherit-parent` included. Report two runs of one model as separate processes, not families.

**On every call,** pass an explicit model and effort, `run_in_background: true` if in the schema (also to steer or resume, `false` to block), agent mode, and paths, not pasted text.

**The Workers line** names, per role, the requested and actual family, model and effort, the route (foreground or background), models file, and reason for each skipped alternative and lowered effort.

## Subagent fields

Drop a Cursor field with no row, and say so. Never drop `subagent_type`, `model`, `effort` or `isolation`, and never pass what the tool's schema rejects. In Codex, only the last two rows are known, and not `SendMessage`: its message tool is unobserved.

| Cursor field | Claude Code |
|---|---|
| `readonly: true` | `general-purpose`, or `Explore` to find code. Say "do not edit files" in the brief, then run `git status` in its checkout. |
| `readonly: false`, `generalPurpose` | `general-purpose` |
| `environment: "cloud"` | `isolation: "worktree"`. Name the branch in the brief. If AGENTS.md sets a worktree location, create the worktree there and omit `isolation`. |
| `environment: "local"` | Omit it. |
| `cloud_base_branch: <b>` | Name the checkout `<b>` in the brief. |
| `run_in_background: true` | Pass if in the schema. |
| `resume` | A new agent with the earlier result pasted whole. `SendMessage` only where hugues-mode allows a resume. |
| `file_attachments` | List the paths in the brief. |
