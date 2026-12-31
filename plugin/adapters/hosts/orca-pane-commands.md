# Commands in an Orca pane

Read [orca-pane.md](orca-pane.md) first.

- **Send:** `orca terminal send --terminal <handle> --text <text> --enter --wait-submit 20`. The turn started if `result.send.prompt.stages` has `turn_started`. Without it, as from omp or `agy`, read the screen.
- **Read:** `orca terminal read --terminal <handle> --screen` reads the screen. `--cursor <last nextCursor>` reads a plain command's new output, not Claude Code's conversation.
- **Wait:** `orca terminal wait --terminal <handle> --for tui-idle --timeout-ms <ms>`.

| Wait result | Meaning |
|---|---|
| `ok: false`, `error.code: "timeout"` | Still working, or `agy` or Claude Code asks for permission |
| `error.code: "terminal_exited"`, or `result.wait.status` is `exited` | Lost, unless DONE is written. Check this first. |
| `result.wait.blockedReason: "agent-trust-workspace"` | Trust dialog |
| `result.wait.blockedReason: "agent-interactive-prompt"` | omp asks for permission |
| `result.wait.satisfied: true` | Idle, not DONE |

After a timeout, idle or any `blockedReason`, read the screen.

## Close or loss

- A close returns `result.close.ptyKilled: true`, but `false` or `tab_not_found` can mean success. Confirm with `orca terminal list --json`, then log it. After `terminal_stop_...`, the process may still run.
- A worker is lost when a send returns `terminal_not_writable`, or a wait or read shows `terminal_exited` or `exited`, before DONE. Confirm the list lacks the handle, never reuse it, and report the loss.
- `terminal_handle_stale` can follow an Orca restart. If the list has the worker's `leafId` and a read shows it running, use only its new handle. Otherwise treat as `exited`.
