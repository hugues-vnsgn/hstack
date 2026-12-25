# Commands in an Orca pane

Read [orca-pane.md](orca-pane.md) first.

- **Send:** `orca terminal send --terminal <handle> --text <text> --enter --wait-submit 20`. The turn started if `result.send.prompt.stages` has `turn_started`.
- **Read:** `orca terminal read --terminal <handle> --screen` reads the screen. `--cursor <last nextCursor>` reads a plain command's new output, not Claude Code's conversation.
- **Wait:** `orca terminal wait --terminal <handle> --for tui-idle --timeout-ms <ms>`. Stop at DONE in the brief's status file or when the wait ends, and report which.

| Wait result | Meaning |
|---|---|
| `ok: false`, `error.code: "timeout"` | Timed out |
| `error.code: "terminal_exited"`, or `result.wait.status` is `exited` | Lost, unless DONE is written. Check this first. |
| `result.wait.blockedReason: "agent-trust-workspace"` | Trust dialog |
| `result.wait.satisfied: true` | Idle, not DONE |

After a timeout, idle or another `blockedReason`, read the screen. On Orca 1.4.241, `tui-idle` did not fire under a Claude Code permission card. Not seen since.

## Close or loss

- A close returns `result.close.ptyKilled: true`, but `false` or `tab_not_found` can mean success. Confirm with `orca terminal list --json`, then log it. After `terminal_stop_...`, the process may still run.
- A worker is lost when a send returns `terminal_not_writable`, or a wait or read shows `terminal_exited` or `exited`, before DONE. Confirm the list lacks the handle, never reuse it, and report the loss.
- `terminal_handle_stale` can follow an Orca restart. If the list has the worker's `leafId` and a read shows it running, use only its new handle. Otherwise treat as `exited`.
