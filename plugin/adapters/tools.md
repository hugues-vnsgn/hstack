# Tools

Native: the host has it. Substitute: use what the list names, or for the todo list and Bugbot what [host.md](host.md#tools) says. Skip: write the [skip line](host.md#skip-a-step). The Codex and Antigravity answers come from the rules, not an observed run, except Antigravity's tool names.

| Skill text says | Claude Code | Codex | Antigravity |
|---|---|---|---|
| `AskQuestion` | Native: `AskUserQuestion` | Native | Native: `ask_question` |
| Todo list | Substitute | Substitute | Substitute |
| Files, search, Git | Native, else `rg`, `grep` or `find` | Native | Native: [other names](hosts/antigravity.md#tool-names) |
| Built-in PR tool | Substitute | Substitute | Substitute |
| "Control skill", `cursor-team-kit` | Substitute | Substitute | Substitute |
| `/loop` | Native | Substitute | Substitute |
| Bugbot | Substitute | Substitute | Substitute |
| Cloud agent | Substitute | Substitute | Substitute |
| Cursor Automations | Skip | Skip | Skip |

- **PR tool:** run the step's forge command, such as `gh pr create`. Write no skip line.
- **Control skill:** `control-cli` for a CLI or TUI, `control-ui` for a browser, Electron or web UI. On iOS or Android, invoke the repo's simulator-driving skill, such as `test-ios` or `test-android`, else use XCTest or UiAutomator through the [native helper](../skills/hugues-mode/references/native-execution.md).
- **`/loop`** runs in this local session. The substitute is to wait in it. On Codex and Antigravity, scheduling between turns stays a gap.
- **Cloud agent:** use a local worktree worker, for a verifier too. Skip only a step that needs the cloud agent itself.
- **Cursor Automations** covers routines, `update_state` calls, `api2.cursor.sh/automations` webhooks, routine wakes and `SendToUser` secret requests.
- **Anything else missing,** such as a driver or forge API: [hold](host.md#skip-a-step) the operation.
