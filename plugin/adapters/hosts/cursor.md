# Cursor

You are running in the Cursor IDE. Read this page before your first tool call, then follow the `Cursor` column in [host.md](../host.md#tools). The other columns are for other hosts.

## Install from one source

If you use hStack in Claude Code, install nothing in Cursor, because Cursor loads that copy. Otherwise keep one copy at `~/.cursor/plugins/local/hstack`. Cursor reads both places, so two copies register every skill twice.

## Start a worker

- Pass `subagent_type: "hugues-agent"`. Cursor registers the plugin's agents.
- The worker runs in the foreground, and `run_in_background` has no field. Dispatch it, wait in the same turn, and say that it ran in the foreground.
- `readonly: true` and `readonly: false` work as written. A read-only worker can read files but not edit them.
- Take model ids only from the agent tool's own schema in this session. Never write one that it did not list.
- The agent tool has no effort setting, so the worker runs at the host's effort.
- How to message or close a worker here, or load a PR head, is unobserved.

## Free and paid features

A free Cursor feature is native and needs no skip line. `/loop` is free. These need a paid plan, so skip them with the line:

- Cursor Automations.
- Starting Cursor's own Bugbot. Another installed review bot still counts as "Bugbot".
- Cursor cloud agents, the Cursor SDK and T3 Code's Cursor provider. Use a local worktree worker where the skill permits local execution, and skip only a step that needs the cloud agent itself.

## Read past chats

Transcripts are in `~/.cursor/projects/<slug>/agent-transcripts/`. A record has no `cwd` and no timestamp, and it may lack tool results.

## Edit a skill

Never edit a skill in `~/.cursor/plugins/local/` or in a `plugins/cache/` folder of `~/.claude` or `~/.codex`. Before the user approves, show the destination: `.cursor/skills/<skill>/` or `~/.cursor/skills/<skill>/`. After approval, copy the skill folder there and edit the copy.

## Commit

Cursor adds `Co-authored-by: Cursor <cursoragent@cursor.com>` to every `git commit`, `--amend` included. Never bypass hooks to remove it. If the project forbids it, say so and leave the commit to the user.
