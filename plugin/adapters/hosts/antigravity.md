# Google Antigravity

Google Antigravity is the `agy` CLI and a desktop app. This page has two readers:

- Your session runs in Antigravity, and its session-start message says so: read [Run hStack inside Antigravity](#run-hstack-inside-antigravity) before your first tool call.
- You are on any host and a role names a `gemini-4-*` model: read [Call Gemini through agy](#call-gemini-through-agy).

## Run hStack inside Antigravity

Follow [host.md](../host.md) with the tool names below. `/hugues-mode` starts a run.

### Tool names

| Claude Code | Antigravity |
|---|---|
| `Read`, `Glob`, `Grep` | `read_file`, or `rg` through `run_command` |
| `Edit`, `Write` | `edit_file`, `write_file` |
| `Bash` | `run_command` |
| `Bash` in the background | `manage_task` |
| `AskUserQuestion` | `ask_question` |
| Agent tool | `invoke_subagent` |
| `WebSearch`, `WebFetch` | `search_web` |
| Todo list | A Markdown checklist, because `update_steps` is not known to be a todo list |

A step that needs something only Claude Code has, such as its Skill tool or `--plugin-dir`, gets the skip line.

### Start a worker

- **Gemini:** use `invoke_subagent` when its schema lists the model id, with `hugues-agent` for a code delegate. Otherwise use `worker.py` or `agy -p` through `run_command`. `hugues-agent` and `hugues-comment-sicko` can read, edit and write files, run commands and search the web.
- **Claude:** never pass a `claude-*` id to `invoke_subagent` or to `agy --model`, because that spends a quota that hStack does not use. Write a `job.json` with `harness: claude`, and run `python3 "<plugin>/adapters/worker.py" <job.json>` through `run_command`. In an Orca bot chat, use `worker-start --agent claude` instead. If `claude` is not on `PATH`, take the next alternative.

For that Claude job:

- Set `plugin_dir` to `<plugin>`, so that the worker loads hStack. For an installed copy, that is `~/.gemini/config/plugins/hstack`.
- Use `access: read` to read or review. To run tests or git, use `edit` with one exact `allow` rule per command, such as `Bash(git status)`. Use `owner-approved` only when the owner says so.
- For a code delegate, raise `max_turns` above 12 and `timeout_s` above 600.
- Judge the run by its status file, not by the exit code or the printed line.

How to message, wait on or close a subagent here is unobserved, and so is how its result returns. Do not rely on these.

### Load a PR head

Copy the head's `plugin/` folder to `.agents/plugins/<name>/` in a workspace and start a session there. Rename the copy, because it is unobserved which one wins when both are named `hstack`.

## Call Gemini through agy

`gemini-4-neon`, `gemini-4-carbon` and `gemini-4-hydrogen` run only through `agy`, never through another host's agent tool. An Orca bot chat starts them with `worker-start`, which also runs `agy`.

### Check that agy can run it

1. Run `command -v agy`, then `agy models`. The list must hold `<model>-<effort>`, such as `gemini-4-neon-xhigh`. Neon and Hydrogen have `low` to `xhigh`. Carbon stops at `high`.
2. Run `python3 "<plugin>/adapters/worker.py" --check-quota <model>-<effort>`. If it prints `"available": false`, a quota bucket is empty.

Neither check sends a prompt. If one fails, take the role's next alternative. A missing `agy` never fails the run. On the Workers line, name what you skipped and why, such as `skipped gemini-4-neon xhigh: gemini-5h at 0%, resets <time>`, or `no reset shown`.

### Start a worker

`worker.py` sets the flags below and checks the quota itself. In an Orca pane, use only that. Elsewhere you can also call `agy` directly. Write the brief to a file and run this from the worker's checkout, in the background if you can:

`agy -p "$(cat <brief>)" --model gemini-4-neon-<effort> --mode <mode> --output-format json`

- **Effort:** it is part of the model id. Never pass `--effort`, because `agy` rejects one that differs.
- **Read-only role,** such as arena's cross-judge: pass `--mode plan`. Say "do not edit files" in the brief, then run `git status` in the worker's checkout.
- **Role that edits files or runs commands,** such as an arena runner, an interrogate reviewer or a code delegate: pass `--mode accept-edits`. It still denies every command that you did not allow.
- **Commands:** allow each one with `--settings '{"permissions":{"allow":["command(git status)"]}}'`, inline or as a file path. A rule is narrow: this one does not allow `git log`. `Bash(...)` rules, `run_command(...)` rules and settings files inside the repository do nothing.
- **`hugues-agent` role:** add `--agent hugues-agent`, which needs hStack installed in `agy`. `worker.py` has no field for it. Other roles pass no `--agent`.
- **Never pass `--mode auto`,** because its effect depends on the account.
- **Never pass `--add-dir` to `agy`,** because commands then run in that folder, not in the checkout.
- **Other permission flags:** pass none. Add `--dangerously-skip-permissions` only when the task says that the owner approved it.
- **Time:** give the shell call the longest timeout the host allows. Leave `--print-timeout` at 0, so that `agy` waits for the turn to end.
- **Privacy:** other users on the machine can read the brief in `ps`, with `worker.py` too.

### Read the result

`agy -p` prints one JSON object with `status`, `response`, `usage` and `conversation_id`.

| Result | Meaning |
|---|---|
| `SUCCESS` with a `response` | The worker's final message. Write any evidence file from it yourself. |
| `SUCCESS` with `denied_actions`, or `auto-denied` on stderr | Denied |
| `SUCCESS` with an empty `response` and no denial | Failed |
| Another `status`, a non-zero exit or no JSON | Failed. `ERROR` with `num_turns` 0 means that `agy` refused the call, for example for an unknown model or agent. |

Denied and failed runs are rejected alternatives. Read any answer first, name the error on the Workers line and take the next alternative. If the run changed files, follow the rule for rejected runs in [workers.md](../workers.md#pick-the-route).

## Update hStack in agy after a release

The CLI and the desktop app share one copy, in `~/.gemini/config/plugins/hstack/`. It stays on the old version until you reinstall it, so its workers follow old rules.

1. Run `agy plugin list`. It shows a line such as `hstack (enabled, 0.6.0)` and a `Source:` line. `Source: claude-code` marks a converted copy. It runs no hook and its agents cannot edit, so replace it.
2. If `hstack` is listed, run `agy plugin uninstall hstack`. Do not skip this step, because it is unobserved whether a GitHub install replaces a copy.
3. Run `agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v<version>/plugin`.
4. Run `agy plugin list` again. It must show `<version>` and `Source: antigravity`.
