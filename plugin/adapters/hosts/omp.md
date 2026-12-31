# omp

omp is Oh My Pi. If your session runs in it, read this page before any other tool call. On another host, read only [Call a model through omp](#call-a-model-through-omp).

If your brief starts by naming `worker.md`, you are a worker, not the lead. Do that one job, and of the sections below read only [Tools](#tools).

- The user starts a skill with `/skill:<name> <task>`.
- Read a bundled skill at its absolute path under `<plugin>`, never as `skill://<name>`, where a project's own skill hides hStack's.
- No hStack start hook runs here, so make the [Orca check](../workers.md#check-for-orca-first) before you start a worker or run an `orca` command.
- By default omp runs every tool without asking. That is no go-ahead for what [the user decides](../host.md#what-this-page-can-change).

## Start a worker

Follow omp's row in [Pick the route](../workers.md#pick-the-route), and its rule for Orca.

- **Orca bot chat:** start every worker with [`worker-start`](orca-bot-start.md).
- **`claude-*`:** outside Orca, or for a [code review in Orca](orca-pane-one-shot.md), run `python3 "<plugin>/adapters/worker.py" <job.json>` through `bash`, with `harness: claude` in the job. Set its other fields as "For that Claude job" in [Antigravity's rules](antigravity.md#start-a-worker) says.
- **`gemini-4-*`:** [call Gemini through agy](antigravity.md#call-gemini-through-agy).
- **Never buy a Claude or Gemini model through omp's own provider or gateway.** It bills per token. So never start such a role with `task`, and never ask for or change the user's `task.perCallModel` setting.
- **Time:** `bash` stops a command after 300 seconds by default. Pass a `timeout` of at least the job's `timeout_s` plus 60, at most 3600.
- **Wait:** a result arrives by itself. When idle, call `wait`. Never poll or `sleep`.

**Use `task` only** when the role names `inherit-parent`, or when the CLI of each of its models is missing, logged out or out of quota. It runs on your session's model at the host's effort, and the Workers line says so.

- Put one entry per worker in `tasks`. Set `agent` only for `hugues-agent` and `hugues-comment-sicko`. Never use omp's `scout`, `sonic` or `reviewer`.
- `task` has no field for a model, an effort or a checkout. Name the checkout in the brief.
- A `task` worker cannot start workers.

### Hold the final review

Only a `claude-*` or `gemini-4-*` model, run through its CLI, may give a verdict that approves code, as the final review does. Until one can, [hold](../host.md#skip-a-step) that step, open no PR and do not call the work done. Your session's model never approves its own code, not through `task`, an `inherit-parent` seat or omp's `reviewer`.

### Load a PR head

Start `omp --plugin-dir <worktree>/plugin`, and check that `<plugin>` is in that worktree.

Not yet seen: messaging or closing a `task` worker.

## Call a model through omp

In an Orca pane or chat, a model written `<provider>/<model-id>` runs in [its own Orca terminal](orca-worker.md). Elsewhere, and for a [code review](orca-pane-one-shot.md), it runs only as a `worker.py` job with `harness: omp`.

- **Never a Claude or Gemini model.** Take its own [route](../workers.md#pick-the-route).
- **Use one only where the models file or the user names it.** It bills per token, so cap it: `--max-cost` or `max_cost_usd`.
- **It never approves code that it built.** Give that review to another model, or [hold](../host.md#skip-a-step) it.
- With `read` or `edit` access, a `worker.py` job has no shell without an `allow` rule. List allowed commands in the brief, one per call, with no chain, pipe, redirect or variable. Others end it denied.

## Tools

[tools.md](../tools.md) explains each answer and names each substitute. Its columns are for other hosts.

| Skill text says | omp |
|---|---|
| `AskQuestion` | Native: `ask`, which shows a form |
| Todo list | Native: `todo` |
| Files, search, Git | Native: `read`, `grep`, `glob`, `edit`, `write`, `bash`, `web_search` |
| Built-in PR tool | Substitute |
| "Control skill", `cursor-team-kit` | Substitute |
| `/loop` | Substitute: omp's own `/loop` is the user's, and repeats after each turn, not on a timer |
| Bugbot | Substitute |
| Cloud agent | Substitute |
| Cursor Automations | Skip |
