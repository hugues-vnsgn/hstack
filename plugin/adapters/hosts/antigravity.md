# Google Antigravity

This is the `agy` CLI and a desktop app. Read what fits:

- Your session runs in Antigravity: read [Run hStack inside Antigravity](#run-hstack-inside-antigravity) before your first tool call.
- A role names a `gemini-4-*` model, on any host: read [Call Gemini through agy](#call-gemini-through-agy).

## Run hStack inside Antigravity

Follow [host.md](../host.md) with the tool names below. `/hugues-mode` starts a run.

### Tool names

| Claude Code | Antigravity |
|---|---|
| `Read`, `Glob`, `Grep` | `read_file`, or `rg` through `run_command` |
| `Edit`, `Write` | `edit_file`, `write_file` |
| `Bash` | `run_command` |
| `AskUserQuestion` | `ask_question` |
| Agent tool | `invoke_subagent` |
| `WebSearch`, `WebFetch` | `search_web` |
| Todo list | `checklist.md`, because `update_steps` holds only 12 short titles |

A step that needs something only Claude Code has gets the [skip line](../host.md#skip-a-step).

### Start a worker

- **Orca bot chat:** start every worker with [`worker-start`](orca-bot-start.md).
- **Orca pane or chat:** `invoke_subagent` stays. For Claude, omp or `agy`, follow [the rule for Orca](../workers.md#pick-the-route).
- **Gemini:** use `invoke_subagent` when its `Model` list names the model and effort, as in `Gemini Neon (High)`. Its `TypeName` is `hugues-agent` for a code delegate or `hugues-comment-sicko` for Comment Sicko. Both can edit files and run commands. Otherwise, and for any other role, [start it through agy](#start-a-gemini-worker).
- **Claude:** never pass a `claude-*` id to `invoke_subagent` or to `agy --model`, which spends a quota that hStack does not use. Outside Orca, or for a [code review in Orca](orca-pane-one-shot.md), write a `job.json` with `harness: claude` and run `python3 "<plugin>/adapters/worker.py" <job.json>` through `run_command`, per [the route](../workers.md#pick-the-route).
- **`<provider>/<id>`:** per [omp's rule](omp.md#call-a-model-through-omp).
- **Sandbox:** `run_command`'s sandbox hides `claude`, blocks `orca`, and keeps `worker.py` from files outside the workspace. As the coordinator, run all three with `BypassSandbox: true`. If Antigravity refuses, hold the step. If `claude` is still missing, take the next alternative.

For that Claude job (`worker.py --help` lists its fields):

- Set `plugin_dir` to `<plugin>`.
- Inside `cwd`, read-only commands such as `git diff`, `ls` and `cat` need no rule. Outside it, use `Read`.
- To try, test or commit the change, add an `allow` rule per command, ending in ` *`, such as `Bash(python3 *)`, `Bash(git add *)` and `Bash(git commit *)`. Without the `*`, `git commit -m` is refused.
- A variable before an allowed command ends the run denied.
- Never allow a rebase or a push.
- For a code delegate, raise `timeout_s` above 600.
- Judge the run by its status file, not its exit code.

A subagent's answer arrives as a later message. Messaging or closing one is unobserved.

### Load a PR head

Copy the head's `plugin/` folder to `.agents/plugins/<name>/` in a workspace. There, change the plugin name in `.antigravity-plugin/plugin.json` and the agent names in `antigravity-agents/`, because which of two `hstack` copies wins is unobserved. Start a session there and say which copy to follow, because the installed copy's start hook runs too.

## Call Gemini through agy

`gemini-4-neon`, `gemini-4-carbon` and `gemini-4-hydrogen` run through `agy`, or [`worker-start`](orca-bot-start.md) in an Orca bot chat, never through another host's agent tool.

### Check that agy can run it

In an Orca bot chat, run [its checks](orca-bot-start.md) instead.

1. Run `command -v agy`, then `agy models`. The list must hold `<model>-<effort>`, such as `gemini-4-neon-xhigh`. For a missing level, such as Carbon above `high`, use [the nearest](../workers.md#model-defaults-and-role-labels).
2. Before `agy -p`, an Orca terminal or a batch, run `python3 "<plugin>/adapters/worker.py" --check-quota <model>-<effort>`. `"available": false` means an empty quota bucket. A single `worker.py` job checks this itself.

If either fails, take the next alternative and say so on the Workers line, as in `skipped gemini-4-neon xhigh: gemini-5h at 0%, resets <time>`.

### Start a Gemini worker

In an Orca pane or chat, only a [code review](orca-pane-one-shot.md) starts as below, through `worker.py`. Start any other worker [in its own terminal](orca-worker.md).

`worker.py` sets these flags. Outside Orca, you can also write the brief to a file and run this in the worker's checkout, in the background if possible:

`agy -p "$(cat <brief>)" --model gemini-4-neon-<effort> --mode <mode> --output-format json`

- **Pages:** a start hook sends the worker to the pages installed in `agy`, not your `<plugin>`. For a PR head, [load it](#load-a-pr-head).
- **Effort** is part of the model id. Never pass `agy` an `--effort`.
- **Read-only role,** such as arena's cross-judge: `access: read`, which is `--mode plan`. Say "do not edit files" in the brief, then run `git status` in its checkout.
- **Role that edits files or writes repros,** such as an arena runner, interrogate reviewer or code delegate: `access: edit`, which is `--mode accept-edits`.
- **Commands:** allow each one as `command(<prefix>)`, in a job's `allow` or with `--settings '{"permissions":{"allow":["command(git status)"]}}'`. This rule does not allow `git log`. `Bash(...)` rules, `run_command(...)` rules and settings files inside the repository do nothing.
- **Name those commands in the brief too.** Without this line, Gemini chains commands and is denied: `Run only commands that start with <each prefix>, one per call, with no cd, &&, ;, pipe, redirect or variable in front. Use your file tools for files. Any other command ends your run.`
- **`hugues-agent` role:** add `--agent hugues-agent`, which needs hStack installed in `agy`. A `worker.py` job and any other role pass none.
- **Never pass `--add-dir` to `agy`,** because commands then run in that folder.
- **Other permission flags:** pass none, not even `--mode auto`, whose effect depends on the account. Add `--dangerously-skip-permissions` only when the task says the owner approved it.
- **Time:** give the shell call the host's longest timeout. Without `worker.py`, leave `--print-timeout` at 0.
- **Privacy:** other users on the machine can read the brief in `ps`.

### Read the result

`agy -p` prints one JSON object with `status`, `response`, `usage` and `conversation_id`.

| Result | Meaning |
|---|---|
| `SUCCESS` with `denied_actions`, or `auto-denied` on stderr | Denied |
| `SUCCESS` with a `response` and no denial | The worker's final message. Write evidence files yourself, `verdict-<n>.md` included. |
| `SUCCESS` with an empty `response` and no denial | Failed |
| Another `status`, a non-zero exit or no JSON | Failed. `ERROR` with `num_turns` 0 means that `agy` refused the call. |

For a denied or failed run, follow [rejected runs](../workers.md#pick-the-route), name the error on the Workers line and take the next alternative.

## Update hStack in agy after a release

The CLI and the desktop app share one copy, in `~/.gemini/config/plugins/hstack/`. It stays old until you reinstall it.

1. Run `agy plugin list`. It shows a line such as `hstack (enabled, 0.6.0)` and a `Source:` line.
2. If that line says `Source: claude-code`, run `agy plugin uninstall hstack`. That converted copy runs no hook, and its agents cannot edit.
3. Run `agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v<version>/plugin`.
4. Run `agy plugin list` again. It must show `<version>` and `Source: antigravity`.
