# Workers and models

A worker is a subagent or CLI process that does one assignment. Read this page before your first dispatch, or when you are the worker.

## Check for Orca first

Run `printenv ORCA_TERMINAL_HANDLE ORCA_PANE_KEY ORCA_TAB_ID`.

- It prints a value: read [In an Orca pane](hosts/orca.md#in-an-orca-pane).
- It prints nothing, and `[ -n "${ORCA_BOT_TOOLS_TOKEN-}" ]` succeeds: read [In an Orca bot chat](hosts/orca.md#in-an-orca-bot-chat). Never print the token.

## Write the brief

Give every worker, general-purpose ones included:

1. A first line that says `Read <path>/worker.md before anything else.`, where `<path>` is the loaded mode's folder. Only the mobile regression worker goes without it, because [mobile workflows](../skills/hugues-mode/references/mobile-workflows.md) closes its reading list.
2. Absolute paths to the mode's SKILL.md, the skills folder, [host.md](host.md), the models file you read, and mobile workflows when it applies.
3. The exact base and head, the scope it may write, the check that proves success, and where evidence goes.
4. The absolute path of each language skill its files need, and the SQL skill's safety line.

Also:

- On Claude Code, a subagent cannot write a report file. Ask for findings in its final message and write the file yourself. Logs, screenshots and build output are not affected.
- A `hugues-agent` loads the mode before it works. On Codex, it selects the mode in the catalog and reads the whole SKILL.md.
- A general-purpose worker gets source, adapter and fixture paths, but no mode persona.
- A worker does its assignment itself and never passes it on. Resume an old worker only where hugues-mode allows it.
- Make each checkout with `git worktree add`, except in an Orca bot chat.
- If the host cannot give a phase the isolation or parallelism it needs, mark the phase blocked.

## Pick the agent

| Role | Claude Code | Codex |
|---|---|---|
| `hugues-agent` | `subagent_type: "hstack:hugues-agent"` | A fresh worker that follows `<plugin>/agents/hugues-agent.md` |
| `Comment Sicko` | The registered `hugues-comment-sicko` | A fresh worker that follows `<plugin>/agents/hugues-comment-sicko.md`, never a generic one |
| A skill's own worker | The type that the skill names | A fresh worker with the skill's prompt |

For the other hosts, see [cursor.md](hosts/cursor.md) and [antigravity.md](hosts/antigravity.md).

- Never replace a skill's own worker with `hugues-agent`. Fill the placeholders in its prompt file. Keep its read-only setting, model, worker count, order and isolation.
- Agent mode gives a worker the host's tools. It grants no permission to write to or query outside sources. Report a missing tool as a gap.

## Pick the route

| You run in | `claude-*` | `gemini-4-neon`, `-carbon`, `-hydrogen` |
|---|---|---|
| Claude Code | Agent tool | `worker.py` or `agy -p` |
| Codex | Its agent tool. If that rejects the ID, the next alternative | `worker.py` or `agy -p` |
| Cursor | Its agent tool, if it lists the ID | `worker.py` or `agy -p` |
| Antigravity | `worker.py` with `harness: claude` | `invoke_subagent` if it lists the ID, else `worker.py` or `agy -p` |
| Orca bot chat, any host | `worker-start --agent claude` | `worker-start --agent antigravity` |

- In an Orca pane, run `worker.py --pane` in a split, so that the owner can watch.
- When a step requires Claude, as Factory run's review does, take no other model. Outside Claude Code, start it with `worker.py` and `harness: claude`.
- `python3 "<plugin>/adapters/worker.py" --help` explains the job file, states and exit codes. [Call Gemini through agy](hosts/antigravity.md#call-gemini-through-agy) lists the checks to run first.
- **Access.** Use `read` for research and review, `edit` to change files, and `owner-approved` only when the task says that the owner approved it.
- **Commands.** Gemini takes research, review and file edits. Send a role that runs shell commands, tests or git to Claude, unless `allow` lists every command exactly or access is `owner-approved`. A command missing from `allow` ends the run `denied`.
- **Rejected runs.** Before you discard a `denied` run, read `structured` and `text`, which hold its answer. If `git status` shows that a rejected run changed files, start the next alternative in a fresh checkout of the same base.
- Never retry around a permission denial or a classifier block.
- Start an interactive `agy` pane only when the owner asks. Its answer is never a verdict.

## Model defaults and role labels

**Find the models file** before you pick any role's model. Read the first that exists:

1. `.hstack/models.md` in this worktree.
2. `<main>/.hstack/models.md`, because a linked worktree lacks files kept out of git.
3. `.huguesstack/models.md` here, then in `<main>`. Tell the user to move it.
4. The defaults below.

`<main>` is `dirname "$(git rev-parse --path-format=absolute --git-common-dir)"`, but only when `git -C <main> rev-parse --show-toplevel` prints `<main>`. A submodule, a bare repository or a folder outside git has none.

| Role labels | Default |
|---|---|
| `feature, refactoring`, `bug-fix`, `perf-issue`, `hillclimb`, `judgment and prose` | `claude-opus-5-5 xhigh or gemini-4-neon xhigh` |
| `swarm workers`, also for mechanical edits and all verification | `claude-opus-5-5 high or gemini-4-hydrogen high` |
| `arena runners`, `interrogate reviewers` | `claude-fable-5-2 high or claude-opus-5-5 high or gemini-4-carbon high`, `claude-opus-5-5 high or gemini-4-hydrogen high`, `gemini-4-neon high or claude-opus-5-5 high` |

A role's line in the file overrides the default and any model named in arena, swarm or interrogate. If the file has no `# defaults: 4` line, honor it, and tell the user once per session to rerun `/setup-hstack`.

**Pick the model.** Take the first alternative that the host's tool accepts or `agy` runs, else `inherit-parent` at the first alternative's effort.

- In Antigravity, a single-model role tries its `gemini-4-*` alternatives first, then the others, each in line order. Single-model roles are the first two rows above. Panels and `arena cross-judge pool` keep their order. Never reorder the file.
- For `inherit-parent` or `auto`, leave out `model`, so that the worker runs on the parent's model. This holds only for the role that names it.
- Use only models that the tool lists. It accepts no other non-Claude ID.
- When Claude Code's Agent tool takes only aliases, `claude-opus-5-5 xhigh` or `claude-opus-5-5-xhigh` becomes `model: "opus"` and `effort: "xhigh"`. Drop a `-fast` ending, because no agent tool sets speed.
- A model is rejected when an error calls it invalid or omits it from the valid list. Never pass it again, and skip any fallback that names it.
- A skill's own fallback applies only after the tool rejects your pick. If it runs out, leave out `model` and say so.
- If the skill requires a family and no alternative is accepted, mark the seat blocked and ask for a choice. Never call a blocked seat done.

**Fit the effort.** Start from the role's level, and change only the effort.

- Raise it one step, up to `xhigh`, for the hardest work. Lower it one step for judgment, two or more for routine work. Panel seats and verification keep their level.
- If the family has no such level, use its nearest one.
- If the tool rejects your change, use the role's own value and say so. If it rejects that too, use the skill's fallback, or the next alternative when there is none.
- If the tool has no effort setting, the worker runs at the host's effort. Say so.

**Run a panel.** Start one worker per entry, `inherit-parent` included, so the list's length sets the count. Report two runs of one model as separate processes, not as two families.

**On every call,** pass an explicit model and effort, `run_in_background: true` (also to steer or resume), agent mode, and file paths instead of pasted text.

**The Workers line** in your report names, for each role, the requested and actual family, model and effort, the route, the models file, and the reason for each skipped alternative and lowered effort.

## Subagent fields

Drop a Cursor field that has no row, and say so. Never drop `subagent_type`, `model`, `effort`, `run_in_background` or `isolation`, and never pass what the tool's schema rejects. In Codex, only the last two rows are known.

| Cursor field | Claude Code |
|---|---|
| `readonly: true` | `general-purpose`, or `Explore` to find code. Say "do not edit files" in the brief, then run `git status` in its checkout. |
| `readonly: false`, `generalPurpose` | `general-purpose` |
| `environment: "cloud"` | `isolation: "worktree"`, only where the skill permits local execution. Name the branch in the brief. If AGENTS.md sets a worktree location, create the worktree there and omit `isolation`. |
| `environment: "local"` | Omit it. |
| `cloud_base_branch: <b>` | Name the checkout `<b>` in the brief. |
| `run_in_background: true` | Pass it. |
| `resume` | A new agent with the earlier result pasted whole. `SendMessage` only where hugues-mode allows a resume. |
| `file_attachments` | List the paths in the brief. |
