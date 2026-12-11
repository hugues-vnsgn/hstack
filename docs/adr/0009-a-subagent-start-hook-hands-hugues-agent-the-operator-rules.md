---
status: accepted
---

# A SubagentStart hook hands hugues-agent the operator rules

In Claude Code, hStack's second hook runs when a `hugues-agent` subagent starts and tells it to read `worker.md` before anything else, then the hugues-mode skill in full. The written kickoff rule in hugues-mode stays.

The operator's rules live in `skills/hugues-mode/worker.md`, and hugues-mode is user-only ([ADR 0003](0003-hugues-mode-is-user-only.md)), so a subagent reaches them only when the agent that starts it puts `Read <path>/worker.md before anything else.` first in its kickoff. That is prose the parent has to remember on every start. Claude Code's `SubagentStart` event carries the subagent's `agent_type` and accepts `additionalContext`, so the host can deliver the same two paths where the parent cannot forget them.

This is a host adapter in the sense of [ADR 0006](0006-follow-upstream-and-record-what-hstack-adds.md): it maps an existing rule onto a Claude Code mechanism, and it adds no gate or authority. The message names two files to read and nothing else. It fires for `hstack:hugues-agent`, and for `hugues-agent` in case a host drops the plugin prefix, and for no other agent. Without `CLAUDE_PLUGIN_ROOT` or `python3` it prints nothing.

## Evidence

On 2026-12-11, on macOS with Claude Code 2.1.337, `claude -p --plugin-dir <head>/plugin` started an `hstack:hugues-agent` subagent from an Orca 1.4.300 pane. The stream showed `hook_response` `SubagentStart:hstack:hugues-agent` carrying the message, and the subagent quoted it verbatim. The same run with a copy of the plugin whose `hooks.json` had no `SubagentStart` entry got `NONE` from the subagent.

## Consequences

- `plugin/hooks/hooks.json` holds two Claude Code events, `SessionStart` and `SubagentStart`. Google Antigravity reads the root `hooks.json`, which is unchanged, so an Antigravity `hugues-agent` still relies on the kickoff rule.
- Unobserved: the installed copy loaded from the plugin cache, a `matcher` on the hook, Cursor, and Codex, which loads no plugin hook.
