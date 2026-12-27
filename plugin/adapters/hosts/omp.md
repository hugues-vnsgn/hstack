# omp

You are running in omp (Oh My Pi). Read this page before any other tool call. The columns in [tools.md](../tools.md) are for other hosts, and [Tools](#tools) below holds yours.

- The user starts a skill with `/skill:<name>`, as in `/skill:hugues-mode <task>`.
- Read a bundled skill at its absolute path under `<plugin>`, never as `skill://<name>`. A project's own skill of the same name hides hStack's there.
- No hStack start hook runs here. Make the [Orca check](../workers.md#check-for-orca-first) yourself, before you start a worker or run an `orca` command.
- By default omp asks nobody before it runs a tool. That silence is no go-ahead for what [the user decides](../host.md#what-this-page-can-change).

## Start a worker

Take the role's model from the models file, then the row for omp in [Pick the route](../workers.md#pick-the-route).

- **Orca bot chat:** start every worker with [`worker-start`](orca-bot-start.md).
- **`claude-*`:** write a `job.json` with `harness: claude` and `plugin_dir` set to `<plugin>`, and run `python3 "<plugin>/adapters/worker.py" <job.json>` through `bash`. Set its other fields as the list "For that Claude job" in [Antigravity's rules](antigravity.md#start-a-worker) says.
- **`gemini-4-*`:** [call Gemini through agy](antigravity.md#call-gemini-through-agy).
- **Never buy a Claude or Gemini model through omp's own provider or gateway.** It bills per token. So never start such a role with `task`, and never ask for or change the user's `task.perCallModel` setting.
- **Time:** `bash` stops a command after 300 seconds unless you pass `timeout`. Pass at least the job's `timeout_s` plus 60. The most it takes is 3600.
- **Wait:** a result arrives by itself. With nothing independent left, call `wait`. Never poll or `sleep`.

**Use `task` only** when the role names `inherit-parent`, or when the CLI of each of its models is missing, logged out or out of quota. It runs on your session's model at the host's effort, and the Workers line says so.

- Put one entry per worker in `tasks`. Set `agent` to `hugues-agent` or `hugues-comment-sicko` for those roles and leave it out for any other. Never use omp's `scout`, `sonic` or `reviewer`, which may run on another model.
- `task` has no field for a model, an effort or a checkout. Name the checkout in the brief.
- A `task` worker cannot start workers of its own.

### Hold the final review

Only a `claude-*` or `gemini-4-*` model, run through its CLI, may do the final review or give any other verdict that approves code. If neither can run, [hold](../host.md#skip-a-step) that step until one can. Your session's model never approves its own code, not through `task`, an `inherit-parent` seat or omp's own `reviewer`. Until then, open no PR and do not call the work done.

### Load a PR head

Start `omp --plugin-dir <worktree>/plugin`, and check that `<plugin>` is in that worktree.

Not yet seen: messaging or closing a `task` worker.

## Tools

Native, Substitute and Skip mean what [tools.md](../tools.md) says, and its list names each substitute. The tool names were seen in omp. The other answers come from the rules.

| Skill text says | omp |
|---|---|
| `AskQuestion` | Native: `ask`, which shows a form |
| Todo list | Native: `todo` |
| Files, search, Git | Native: `read`, `grep`, `glob`, `edit`, `write`, `bash` and `web_search` |
| Built-in PR tool | Substitute |
| "Control skill", `cursor-team-kit` | Substitute |
| `/loop` | Substitute: only the user types omp's own `/loop`, and it repeats after each turn, not on a timer |
| Bugbot | Substitute |
| Cloud agent | Substitute |
| Cursor Automations | Skip |
