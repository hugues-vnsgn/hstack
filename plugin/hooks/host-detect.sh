#!/usr/bin/env bash
# hStack host detection. Runs at session start in Claude Code and in Google
# Antigravity, and names the page that session must read before it starts work.
#
# Prose could not make that reliable: across rounds 2 to 4 of PR 142, a session
# found its Orca rules in 2 of 6 Orca runs, and the runs that missed them never
# mentioned Orca at all. A hook does the test where the session cannot miss it.
#
# The hook adds no gate and no authority. A Claude Code session outside Orca gets no
# message. In an Orca bot chat the hook also names the hugues-mode skill, because a
# leading slash command does not expand in a handoff or an automation body and the
# Skill tool refuses the mode.
#
# The written check in workers.md stays. It is the only path for Codex and omp,
# which load no plugin hook.
#
# The page names below are files in adapters/hosts/, and each place is the title of its page.
# Change both together. A pane page also binds a session that only watches or answers, so its
# deadline names an orca command and a message beside the first dispatch, as adapters/host.md
# does. Each page's own table names the page to read before each kind of step.
#
# Observed: in an Orca 1.4.241 pane, ORCA_TERMINAL_HANDLE, ORCA_PANE_KEY and
# ORCA_TAB_ID are all set. ORCA_BOT_TOOLS_TOKEN is set in an Orca 1.4.271 bot chat
# and unset in a pane, and the three pane variables are unset in a bot chat. A bot
# chat is the token set with all three pane variables unset. A session with the token
# and any pane variable is a pane: whether a pane a bot started carries the token is
# unobserved, and that worker must read the pane page, not the bot one. The token
# is Orca's key to the bot tool relay, so the hook tests that it is set and never
# prints, echoes or logs its value.
#
# Google Antigravity reads the plugin's root hooks.json, never hooks/hooks.json, and
# that file runs `sh ./hooks/host-detect.sh antigravity`. Antigravity runs a hook
# from the plugin root, sets PLUGIN_ROOT rather than CLAUDE_PLUGIN_ROOT, runs it
# through cmd /c on Windows, and parses its output
# strictly: only `injectSteps` adds context there, and Claude's `hookSpecificOutput`
# would add nothing. The script stays POSIX sh, because `sh` is what that command
# names.
#
# worker.py sets HSTACK_WORKER in every CLI it starts. That worker starts no agents,
# so it gets no Orca page. A worker started another way looks like a lead here.
set -u

host="${1:-claude}"

if [ "$host" = antigravity ]; then
    plugin_root="${PLUGIN_ROOT:-}"
else
    plugin_root="${CLAUDE_PLUGIN_ROOT:-}"
fi
# Without the plugin root there is no absolute path to name, so the hook says nothing
# rather than naming one guessed from the working directory.
if [ -z "$plugin_root" ]; then
    exit 0
fi

place=""
if [ -n "${HSTACK_WORKER:-}" ]; then
    :
elif [ -n "${ORCA_TERMINAL_HANDLE:-}" ] || [ -n "${ORCA_PANE_KEY:-}" ] || [ -n "${ORCA_TAB_ID:-}" ]; then
    place="an Orca pane"
    page="orca-pane.md"
elif [ -n "${ORCA_BOT_TOOLS_TOKEN:-}" ]; then
    place="an Orca bot chat"
    page="orca-bot.md"
fi
if [ -n "$place" ]; then
    orca="${plugin_root}/adapters/hosts/${page} in full. Its table names the page to read before each kind of step"
fi

if [ "$host" = antigravity ]; then
    message="This session runs in Google Antigravity${place:+, in ${place}}. Before your first tool call, read ${plugin_root}/adapters/hosts/antigravity.md in full${place:+, and ${orca}}."
elif [ "$place" = "an Orca bot chat" ]; then
    # A bot chat may never edit a repository file, so its rules bind before any dispatch.
    message="This session runs in ${place}. Before any other tool call, read ${orca}."
elif [ -n "$place" ]; then
    message="This session runs in ${place}. Before your first dispatch, orca command or message with another session, read ${orca}."
else
    exit 0
fi
if [ "$place" = "an Orca bot chat" ]; then
    message="${message} For any code task, read ${plugin_root}/skills/hugues-mode/SKILL.md in full before anything else."
fi

# The plugin root is a filesystem path, so it may hold a quote or a backslash. The
# message goes through a JSON encoder, because a hand-built string breaks the moment
# the path does.
#
# Run python3 rather than look it up: Windows puts a Microsoft Store stub named
# python3 on PATH, which `command -v` finds and which exits 49 when run.
if python3 -c '' >/dev/null 2>&1; then
    python3 -c '
import json, sys
host, text = sys.argv[1], sys.argv[2]
if host == "antigravity":
    output = {"injectSteps": [{"systemMessage": {"systemMessage": text}}]}
else:
    output = {"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": text}}
print(json.dumps(output))' "$host" "$message"
else
    # No JSON encoder on the host. Escape the two characters a path may hold
    # that JSON reserves, and the control characters a path cannot.
    escaped=$(printf '%s' "$message" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' | tr -d '\000-\037')
    if [ "$host" = antigravity ]; then
        printf '{"injectSteps":[{"systemMessage":{"systemMessage":"%s"}}]}\n' "$escaped"
    else
        printf '{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"%s"}}\n' "$escaped"
    fi
fi
