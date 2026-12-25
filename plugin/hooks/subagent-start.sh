#!/bin/sh
set -u

if [ -z "${CLAUDE_PLUGIN_ROOT:-}" ]; then
    exit 0
fi
python3 -I -c '
import json, sys
try:
    event = json.load(sys.stdin)
except ValueError:
    sys.exit(0)
if not isinstance(event, dict) or event.get("agent_type") not in ("hstack:hugues-agent", "hugues-agent"):
    sys.exit(0)
mode = sys.argv[1] + "/skills/hugues-mode"
text = "Read " + mode + "/worker.md before anything else, then read " + mode + "/SKILL.md in full."
print(json.dumps({"hookSpecificOutput": {"hookEventName": "SubagentStart", "additionalContext": text}}))' "$CLAUDE_PLUGIN_ROOT" 2>/dev/null || exit 0
