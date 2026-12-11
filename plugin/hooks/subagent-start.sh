#!/bin/sh
# hStack's operator rules load only from a slash command, so a hugues-agent subagent
# reaches them only through its kickoff. This hook hands the subagent both file paths
# as it starts, and the kickoff rule in hugues-mode stays for a host without the hook.
# Observed on Claude Code 2.1.337: SubagentStart fires for hstack:hugues-agent and the
# subagent receives additionalContext. Without python3 the hook says nothing.
set -u

if [ -z "${CLAUDE_PLUGIN_ROOT:-}" ] || ! python3 -c '' >/dev/null 2>&1; then
    exit 0
fi
python3 -c '
import json, sys
event = json.load(sys.stdin)
if event.get("agent_type") not in ("hstack:hugues-agent", "hugues-agent"):
    sys.exit(0)
mode = sys.argv[1] + "/skills/hugues-mode"
text = "Read " + mode + "/worker.md before anything else, then read " + mode + "/SKILL.md in full."
print(json.dumps({"hookSpecificOutput": {"hookEventName": "SubagentStart", "additionalContext": text}}))' "$CLAUDE_PLUGIN_ROOT"
