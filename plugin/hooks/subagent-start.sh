#!/bin/sh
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
