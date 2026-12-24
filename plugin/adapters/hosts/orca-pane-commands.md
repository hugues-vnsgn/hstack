# Commands in an Orca pane

Read [orca-pane.md](orca-pane.md) first.

- **Send:** `orca terminal send --terminal <handle> --text <text> --enter --wait-submit 20`. The turn has started when `result.send.prompt.stages` contains `turn_started`.
- **Read:** `orca terminal read --terminal <handle> --screen` reads the visible frame. `--cursor <n>`, the last `nextCursor`, reads on in a plain command's output, but returns nothing from Claude Code.
- **Wait:** `orca terminal wait --terminal <handle> --for tui-idle --timeout-ms <ms>`. Stop at the first of these and report which: DONE in the status file that the brief names, this wait, or its timeout.

| Wait result | Meaning |
|---|---|
| `ok: false`, `error.code: "timeout"` | Timed out |
| `error.code: "terminal_exited"`, or `result.wait.status` is `exited` | Lost worker, unless DONE is written. Check this first. |
| `result.wait.blockedReason: "agent-trust-workspace"` | Trust dialog |
| `result.wait.satisfied: true` | Idle, which is not DONE |

`tui-idle` does not fire while a Claude Code permission card is up.

## Close, or report a loss

- A plain pane returns `result.close.ptyKilled: true`, and its processes die. An `agent launch` pane may return `tab_not_found` while its process dies. Confirm with `orca terminal list --json`, then log the close.
- A worker is lost when a send returns `terminal_not_writable`, a wait returns `terminal_exited` or `terminal_handle_stale`, or a read or wait reports status `exited` before DONE. Confirm that the handle is gone from the list, never use it again, and report the loss.
