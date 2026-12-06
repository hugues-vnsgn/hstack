# Gemini 4 Neon through agy

hStack runs Gemini 4 Neon only through Google's Antigravity CLI, `agy`, never through a host's own agent tool or another route. A role alternative `gemini-4-neon <effort>` names it. [Workers and models](host-workers.md) sends you here when its ` or ` rule reaches one.

## Check that agy can run it

Run `command -v agy`, then `agy models`. `agy models` lists model ids and sends no prompt. The alternative can run when the list holds `gemini-4-neon-<effort>`. Otherwise the ` or ` rule takes the next alternative, and `inherit-parent` at the first alternative's effort after the last one. Name the skipped alternative and its reason on the Workers line. A missing `agy` never fails the run.

## Start a worker

Write the brief to a file. From the worker's checkout, run this command through the host's shell, in the background where the host allows it:

`agy -p "$(cat <brief>)" --model gemini-4-neon-<effort> --output-format json`

Pass no `--effort`. The model id carries the effort, and `agy` rejects an `--effort` that differs from the id's suffix.

- A role that runs `hugues-agent` adds `--agent hugues-agent`. `agy` lists that agent when hStack is installed in it. Other roles add no `--agent`.
- A read-only role keeps the translation in [Workers and models](host-workers.md#subagent-fields): the brief says "do not edit files", then run `git status` in the worker's checkout.
- Pass no permission flag. Add `--dangerously-skip-permissions` only when the task states the owner approved it.
- Give the shell call the longest timeout the host allows. `--print-timeout` stays at its default 0, so `agy` waits until the turn ends.

## Read the result

The command prints one JSON object with `status`, `response`, `usage` and `conversation_id`. With `status` `SUCCESS`, `response` holds the worker's final message, and the coordinator writes any evidence file from that text. A `status` of `ERROR` with `num_turns` 0 means `agy` rejected the call before any turn, as it does for an unknown model or agent. Treat that alternative as rejected and let the ` or ` rule take the next one. Any other failure is a failed worker, and the calling skill's own rule decides what follows. `agy usage` prints the Gemini quota left.

## When hStack runs inside agy

`agy`'s own agent tool is then the native one. Pass it the Neon id when its schema lists one. Otherwise run the command above. hStack has not observed `agy`'s agent tool.

## What was observed

These facts come from `agy` 1.5.25 on macOS on 2026-12-06. `agy -p "/model" --output-format json` resolves a model selection, sends no prompt and reports `num_turns` 0 with zero tokens:

- `--model gemini-4-neon-low` and `--model gemini-4-neon --effort low` both resolve to `gemini-4-neon-low`.
- `--model gemini-4-neon-xhigh --effort low` exits 1 because the id and the flag conflict.
- Neon has no `max` effort. `--model gemini-4-neon --effort max` and `--model gemini-4-neon-max` both exit 1.
- `--model gemini-4-neon` alone resolves to `gemini-4-neon-high`.
- `--agent hugues-agent` resolves. An unknown agent is rejected before any turn.

One prompt ran through the command above with `gemini-4-neon-low`, a one-line brief, no `--agent` and `--print-timeout 120s`. It exited 0 in 9 seconds with `status` `SUCCESS`, the requested word in `response`, `num_turns` 1 and 10,113 tokens.

Unobserved: a full worker run through `agy`, file edits and shell commands in print mode without a permission flag, `agy`'s own agent tool, the `num_turns` of a quota error, and every `agy` version after 1.5.25.
