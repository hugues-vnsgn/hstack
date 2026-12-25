# Interactive worker in an Orca pane

Read [orca-pane.md](orca-pane.md) first.

Use this lane when the worker needs more than one turn.

- **Your hStack is the installed copy, and `orca worktree list` shows the checkout:** `orca agent launch --agent claude --worktree path:<abs> --surface terminal --model <id> --effort <level> --prompt <text>`. `<abs>` must match the list exactly, so pass what `pwd -P` prints. A checkout that Orca does not list returns `selector_not_found`. You can pass no other agent flag. Orca adds a permission flag, by default `--dangerously-skip-permissions`, a `--plugin-dir` and the owner's arguments.
- **Otherwise, or to load a PR head in Claude Code:** in a folder that you made, `orca terminal create --command "cd '<abs>' && claude --plugin-dir '<plugin>' --model <id> --effort <level>"`. Leave out `--plugin-dir` for the installed copy. Another agent loads a PR head as it does outside Orca.

Then:

1. In a folder that it does not trust yet, Claude Code shows a dialog with "No, exit" selected. Wait until a read shows "Yes, I trust this folder" or a wait reports `agent-trust-workspace`. Then send `--text $'\e[A'`, and after it `--enter` alone.
2. Start the prompt as [Write the brief](../workers.md#write-the-brief) says, in Codex after `$hstack:hugues-mode`.
3. Take the model, the effort and the `hugues-mode/SKILL.md` it read from its transcript, such as `message.model`.
4. In your evidence store, record its handle, worktree path, DONE time, verdict SHA and closure, and its `leafId` and `worktreeId` from `orca terminal list --json`. For `terminal create`, `worktreeId` names the workspace you ran it from, not the `cd` folder.
