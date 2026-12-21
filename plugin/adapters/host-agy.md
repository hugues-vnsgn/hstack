# Gemini 4 Neon through agy

hStack runs Gemini 4 Neon, Gemini 4 Carbon and Gemini 4 Hydrogen only through Google's Antigravity CLI, `agy`, never through a host's own agent tool or another route. A role alternative `gemini-4-neon <effort>`, `gemini-4-carbon <effort>` or `gemini-4-hydrogen <effort>` names one. [Workers and models](host-workers.md) sends you here when its ` or ` rule reaches one. Carbon and Hydrogen run exactly as Neon does below, each with its own id. Carbon has no `xhigh`, and Hydrogen has it, like Neon.

## Check that agy can run it

Run `command -v agy`, then `agy models`. `agy models` lists model ids and sends no prompt. The alternative can run when the list holds its id, `gemini-4-neon-<effort>`, `gemini-4-carbon-<effort>` or `gemini-4-hydrogen-<effort>`, and `agy usage` shows quota left. Neon and Hydrogen are listed at `low` through `xhigh`. Carbon is listed at `low`, `medium` and `high` only, so a `gemini-4-carbon xhigh` alternative cannot run. `agy usage` sends no prompt either, and an alternative with 0% left on either Gemini line cannot run. Otherwise the ` or ` rule takes the next alternative, and `inherit-parent` at the first alternative's effort after the last one. Name the skipped alternative and its reason on the Workers line. A missing `agy` never fails the run.

`agy usage --output-format json` prints one object. Each entry of `command.data.groups` has a `name` and `buckets`. The group `Gemini Models` holds the buckets `gemini-weekly` and `gemini-5h` and serves every `gemini-*` id. The group `Claude and GPT models` holds `3p-weekly` and `3p-5h` and serves the `claude-*` ids that `agy` runs. Each bucket has a `remaining_fraction` from 0 to 1, and a `reset_time` in the Gemini group only. An alternative cannot run when any bucket of its group is at 0. The Workers line names the bucket and its reset, such as `skipped gemini-4-neon xhigh: gemini-5h at 0%, resets 2026-12-11T04:53:50Z`, with `no reset shown` when the bucket has none. `python3 <plugin>/adapters/worker.py --check-quota <model id>`, with `<plugin>` the folder above `adapters/`, prints that verdict as JSON with `available`, `group`, `buckets` and `reason`. When `agy usage` fails or its shape differs, `check` is `unreadable` and nothing is skipped. This schema was read from `agy` 1.5.28 on macOS on 2026-12-11, where one call took 2.4 to 2.7 s. On 2026-12-12, `agy usage` from `agy` 1.5.29 listed only `Gemini Models`, holding `gemini-weekly` alone, with `remaining_fraction` 0 and a `reset_time`. Neither `gemini-5h` nor `Claude and GPT models` appeared. The runner blocked a `gemini-*` job on it and named `gemini-weekly` and its reset. A `claude-*` id reads `unreadable` with the reason `agy usage lists no Claude and GPT models group`, so nothing is skipped. Whether a missing group means its pool is at 0 is unobserved.

## Start a worker

Write the brief to a file. In an Orca pane, start the worker through the headless lane in the Start row of the Orca pane page, with `harness` `antigravity`, so it runs in a pane the owner can see. Outside Orca, run this command from the worker's checkout through the host's shell, in the background where the host allows it:

`agy -p "$(cat <brief>)" --model gemini-4-neon-<effort> --mode <mode> --output-format json`

Pass no `--effort`. The model id carries the effort, and `agy` rejects an `--effort` that differs from the id's suffix. For Carbon, pass `--model gemini-4-carbon-<effort>` and pass no `--effort`. For Hydrogen, pass `--model gemini-4-hydrogen-<effort>` and pass no `--effort`. Every rule below holds for both.

- A read-only role, such as the arena cross-judge, passes `--mode plan`. It also keeps the translation in [Workers and models](host-workers.md#subagent-fields): the brief says "do not edit files", then run `git status` in the worker's checkout.
- A role that edits files or runs commands, such as an arena runner, an interrogate reviewer or a code delegate, passes `--mode accept-edits`.
- Never pass `--mode auto`. What it does depends on the account. On the account checked on 2026-12-06, `agy` 1.5.25 refused it and fell back to its default mode. On the account checked on 2026-12-11, `agy` 1.5.28 accepted it and ran `git status`, `git log` and `git commit --allow-empty` without asking, so a read-only role can never rely on it.
- A role that must run a shell command lists each one as an exact `command(<prefix>)` rule and passes `--settings '{"permissions":{"allow":["command(git status)"]}}'`, inline or as a file path. The rule matches narrowly: `command(git status)` does not allow `git log`. `Bash(...)` and `run_command(...)` rules, and settings files inside the repository, had no effect.
- Never pass `--add-dir`. With `--add-dir <dir>`, `run_command` runs in `<dir>`, not in the worker's checkout, so `git status` there fails or reads the wrong repository.
- A role that runs `hugues-agent` adds `--agent hugues-agent`. `agy` lists that agent when hStack is installed in it. Other roles add no `--agent`.
- Pass no other permission flag. Add `--dangerously-skip-permissions` only when the task states the owner approved it.
- Give the shell call the longest timeout the host allows. `--print-timeout` stays at its default 0, so `agy` waits until the turn ends.

[`worker.py`](worker.py) also passes the brief as the `-p` argument, so other users on the machine can read it in `ps`. `agy` reads no plain-text brief from stdin. On macOS on 2026-12-15, `agy` 1.5.31 with `gemini-4-hydrogen-low` gave these results:

- `-p -` with the brief on stdin ran the prompt `-`.
- `-p` with no value exited 2 with `flag needs an argument: -p`.
- `-p ""` exited 1 with `empty prompt` and ran no turn.
- A brief that starts with `---`, passed as the `-p` value, was read as the prompt and ended `SUCCESS` with the requested answer.

The help text names stdin only for `--input-format stream-json`, which needs `--output-format stream-json`. So the runner keeps the brief in argv and ends a job `failed` before `agy` starts when the brief is over 128,000 bytes, or over 24,000 bytes on Windows. Linux caps one argument at 128 KiB, and Windows caps a whole command line at 32,767 characters. Neither cap was observed with `agy`. A brief that starts with `-` runs, because `agy` read one as text.

## Read the result

The command prints one JSON object with `status`, `response`, `usage` and `conversation_id`. With `status` `SUCCESS`, `response` holds the worker's final message, and the coordinator writes any evidence file from that text. Any other result is a rejected alternative: a non-zero exit, no JSON, or a `status` other than `SUCCESS`, such as a quota error. `status` `SUCCESS` alone is not success either. When `agy` denies a tool the run needed, it still exits 0 with `status` `SUCCESS`, but `response` is empty, `denied_actions` names the tool, such as `[{"action":"command"}]`, and stderr says `auto-denied`. `denied_actions` or that stderr line makes the run denied. An empty `response` without either makes it failed. Both are rejected alternatives. `agy` reports `ERROR` with `num_turns` 0 when it rejects a call before any turn, as it does for an unknown model or agent. Name the error on the Workers line and let the ` or ` rule take the next alternative. When `git status` shows that the rejected run changed files, start the next alternative in a fresh checkout of the same base.

## When hStack runs inside agy

`agy`'s own agent tool, `invoke_subagent`, is then the native one. Pass it the alternative's Neon, Carbon or Hydrogen id when its schema lists one. Otherwise run the command above. hStack has not observed `invoke_subagent`'s arguments.

A single-model role tries its `gemini-4-*` alternatives first, and panels keep their order, per [Workers and models](host-workers.md#native-workers-and-role-models). Never pass a `claude-*` id to `invoke_subagent` or to `agy -p --model`. `agy` runs it on the Claude and GPT models quota, which hStack does not use. A `claude-*` alternative starts only through the Claude Code CLI, as a [`worker.py`](worker.py) job with `harness: claude`, as the Start row of the Antigravity host page says. The runner ends a `harness: antigravity` job whose model starts with `claude-` as `blocked` before `agy` starts. Its reason names the Claude Code CLI route, the way an empty quota bucket's reason names the bucket. Whether `invoke_subagent` lists Claude models is unobserved.

## Update hStack in agy after a release

`agy plugin install` copies hStack into `~/.gemini/config/plugins/hstack/`, and that copy follows no marketplace. After an hStack release, that copy stays on the old version until you reinstall it. A worker that runs with `--agent hugues-agent` on a stale copy follows the old rules.

To check the installed version, run `agy plugin list`. The `hstack` entry shows the version after `enabled`, such as `hstack (enabled, 0.5.16)`, and a `Source:` line below it. `Source: claude-code` marks a converted copy, which runs no hStack hook.

Update to release `<version>` with these steps:

1. Run `agy plugin list`.
2. If the list shows `hstack`, whatever its source, run `agy plugin uninstall hstack`.
3. Run `agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v<version>/plugin`.
4. Run `agy plugin list` again. The `hstack` entry must show `<version>` and `Source: antigravity`.

Keep step 2, because whether an install from the GitHub tree replaces an installed copy is unobserved. On macOS on 2026-12-09, `agy` installed the 0.5.14 folder from the Claude Code cache over an installed 0.5.13 copy with source `claude-code`. It printed `replaced existing installation`, and the list then showed 0.5.14. Steps 2 and 3 updated the copy to 0.5.15 on 2026-12-10, and to 0.5.16 and then 0.5.17 on 2026-12-12. On 2026-12-12, `agy` 1.5.29 listed it as `hstack (enabled, 0.5.16)` with `Source: antigravity`, 65 skills, two agents and one hook.

## What was observed

These facts come from `agy` 1.5.25 on macOS on 2026-12-06. `agy -p "/model" --output-format json` resolves a model selection, sends no prompt and reports `num_turns` 0 with zero tokens:

- `--model gemini-4-neon-low` and `--model gemini-4-neon --effort low` both resolve to `gemini-4-neon-low`.
- `--model gemini-4-neon-xhigh --effort low` exits 1 because the id and the flag conflict.
- Neon has no `max` effort. `--model gemini-4-neon --effort max` and `--model gemini-4-neon-max` both exit 1.
- `--model gemini-4-neon` alone resolves to `gemini-4-neon-high`.
- `--agent hugues-agent` resolves. An unknown agent is rejected before any turn.
- `--mode plan` and `--mode accept-edits` resolve with no warning. `--mode auto` printed that it is not available for this account and continued in the default mode. An unknown `--mode` value only warns, also in the default mode.

One prompt ran through the command above with `gemini-4-neon-low`, a one-line brief, no `--mode`, no `--agent` and `--print-timeout 120s`. It exited 0 in 9 seconds with `status` `SUCCESS`, the requested word in `response`, `num_turns` 1 and 10,113 tokens.

Carbon was checked the same way on `agy` 1.5.25 on macOS on 2026-12-07. `agy models` lists `gemini-4-carbon-low`, `gemini-4-carbon-medium` and `gemini-4-carbon-high`, and no `gemini-4-carbon-xhigh`. `agy -p "/model" --model gemini-4-carbon-high --output-format json` exited 0 with `status` `SUCCESS`, `response` `gemini-4-carbon-high` and the label `Gemini 4 Carbon (High)`, `effort` `high`, `num_turns` 0 and zero tokens. One prompt ran through the command above with `gemini-4-carbon-low`, a one-line brief, no `--mode`, no `--agent` and `--print-timeout 120s`. It exited 0 in 8 seconds with `status` `SUCCESS`, the requested word in `response`, `num_turns` 1 and 10,099 tokens. `agy usage` that day listed a weekly and a five-hour limit for Gemini Models and for Claude and GPT models.

Hydrogen was checked the same way on `agy` 1.5.25 on macOS on 2026-12-08. `agy models` lists `gemini-4-hydrogen-low`, `gemini-4-hydrogen-medium`, `gemini-4-hydrogen-high` and `gemini-4-hydrogen-xhigh`. `agy -p "/model" --model gemini-4-hydrogen-high --output-format json` and the same with `gemini-4-hydrogen-xhigh` each exited 0 with `status` `SUCCESS`, `response` naming the id and the label (`Gemini 4 Hydrogen (High)` and `Gemini 4 Hydrogen (XHigh)`), `num_turns` 0 and zero tokens. One prompt ran through the command above with `gemini-4-hydrogen-low`, a one-line brief, no `--mode`, no `--agent` and `--print-timeout 120s`. It exited 0 in 5 seconds with `status` `SUCCESS`, the requested word in `response`, `num_turns` 1 and 10,795 tokens. `agy usage` before and after that prompt showed the Gemini Models five-hour line fall from 100% to 99% and its weekly line from 83% to 82%, so Hydrogen draws on the Gemini Models quota lines.

`agy` 1.5.28 was checked on macOS on 2026-12-11 with `gemini-4-hydrogen-low` from a scratch repository, with the brief "run `git status`, return the branch name". With `--mode plan` or `--mode accept-edits` and no rule, the run exited 0 with `status` `SUCCESS`, an empty `response`, `denied_actions` `[{"action":"command"}]` and the `auto-denied` stderr line. Adding `--settings` with `command(git status)` made the same run return the branch name, in both modes. With `--add-dir <dir>` added, `pwd` printed `<dir>`. On Windows on 2026-12-10, `agy` 1.5.28 denied the same command with inline `--settings` rules for `command(git status)` and `command(git)`, in runs that also passed `--add-dir`. On macOS on 2026-12-15, `agy` 1.5.31 through the runner, in `--mode plan` with an inline `command(git status)` rule and no `--add-dir`, returned the branch name of a fresh repository.

Unobserved: how `plan` and `accept-edits` treat file edits in print mode, the result of a quota error, a Windows allow rule without `--add-dir`, a settings file inside a workspace that `agy` trusts, `agy`'s own agent tool, what `agy` does with `gemini-4-carbon-xhigh`, whether Carbon draws on the Gemini Models quota lines, and every `agy` version after 1.5.25 beyond the 1.5.28, 1.5.29 and 1.5.31 checks above.
