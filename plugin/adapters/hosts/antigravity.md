# Google Antigravity

You are running in Google Antigravity, in the `agy` CLI or the Antigravity desktop app. Read this page before the first tool call, then follow [host.md](../host.md) and translate each Claude Code tool it names through the Allowed tools row.

This page maps `agy` 1.5.27, observed on Windows on 2026-12-10 from a renamed copy of the plugin loaded from a workspace's `.agents/plugins/` folder. The desktop app is unobserved, and so is every other `agy` version.

| Row | Mechanics |
|---|---|
| Detect | The session-start context says "This session runs in Google Antigravity". hStack's root `hooks.json` runs `sh ./hooks/host-detect.sh antigravity` from the plugin root, and the hook names this page through `PLUGIN_ROOT`, with the [Orca page](orca.md) beside it when an Orca variable is set. Observed: the hook ran through `cmd /c` on Windows and its message reached the model, when it still named the hosts index. Unobserved: a Windows machine without `sh` on `PATH`, where the hook runs nothing and the session reads no page. |
| Sessions and worktrees | Make each worker's checkout with `git worktree add`, as on every host. The CLI and the desktop app share `~/.gemini/config/plugins/`, so one install serves both, per Antigravity's documentation. A native install reads `.antigravity-plugin/plugin.json`, the root `hooks.json` and `agents.json`. A copy that `agy plugin import claude` converted from the Claude Code install runs no hStack hook and gives both agents a read-only tool set, so `agy plugin list` showing `Source: claude-code` for `hstack` means reinstall. |
| Start | A worker is a subagent through `invoke_subagent`, `hugues-agent` for a code delegate, or the `agy -p` command in [host-agy.md](../host-agy.md#start-a-worker) run through `run_command`, which takes a model id. Unobserved: the `invoke_subagent` arguments, and whether that tool takes a model or an effort. |
| Send | unobserved |
| Read | A `-p` worker prints one JSON object, read per [host-agy.md](../host-agy.md#read-the-result). unobserved: how a subagent's result returns. |
| Wait | unobserved |
| Close | unobserved |
| Load a PR head | A copy of the head's `plugin/` folder in the workspace's `.agents/plugins/<name>/` loads for a session started in that workspace, with its hook and agents. Observed with a copy whose plugin and agent names were renamed. Unobserved: which copy wins when it keeps the name `hstack` beside an installed `hstack`. |
| Allowed tools | `Read`, `Glob` and `Grep` map to `read_file`, or `rg` through `run_command`. `Edit` maps to `edit_file`, `Write` to `write_file`, `Bash` to `run_command` and a background command to `manage_task`. `AskUserQuestion` maps to `ask_question`, the agent tool to `invoke_subagent`, and `WebSearch` and `WebFetch` to `search_web`. A default session listed these names, and `update_steps`, which is unobserved as a todo list, so keep the Markdown checklist [host.md](../host.md) names. `hugues-agent` and `hugues-comment-sicko` load from `antigravity-agents/` with `read_file`, `edit_file`, `write_file`, `run_command`, `manage_task` and `search_web`. Observed for `hugues-agent`. Type `/hugues-mode` to start a run. Unobserved: that form and `/hstack:hugues-mode`. |
| Skip line | Skipped in Antigravity: <step>. <reason>. A step that needs a Claude Code-only mechanism, such as Claude Code's Skill tool or `--plugin-dir`, takes the line. |
