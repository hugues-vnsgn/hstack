#!/usr/bin/env bash
# hStack host detection. Runs at session start in Claude Code and in Google
# Antigravity.
#
# A session in an ADE, or in an agent beyond Claude Code and Codex, needs the hosts
# index before its first dispatch. Prose could not make that reliable: across rounds
# 2 to 4 of PR 142, a session read the index in 2 of 6 Orca runs, and the runs that
# skipped it never mentioned Orca at all. A hook does the test where the session
# cannot miss it.
#
# The hook adds no gate and no authority. It names one file to read, and the
# session reads nothing under hosts/ when no test matches. In an Orca bot chat it
# names a second file, the hugues-mode skill, because a leading slash command does
# not expand in a handoff or an automation body and the Skill tool refuses the mode.
#
# The written check in host-workers.md stays. It is the only path for Codex and
# omp, which load no plugin hook, and it covers a T3 Code thread that exposes no
# Orca variable.
#
# Observed: in an Orca 1.4.241 pane, ORCA_TERMINAL_HANDLE, ORCA_PANE_KEY and
# ORCA_TAB_ID are all set. Unobserved: a T3 Code thread exposes no Orca variable,
# and the hook cannot see the tools a session was given, so such a thread keeps the
# written check.
#
# Observed: ORCA_BOT_TOOLS_TOKEN is set in an Orca 1.4.271 bot chat and unset in a
# pane, and the three pane variables are unset in a bot chat. A bot chat is the
# token set with all three pane variables unset. A session with the token and any
# pane variable is a pane: whether a pane a bot started carries the token is
# unobserved, and that worker must read the Orca page, not the bot page. The token
# is Orca's key to the bot tool relay, so the hook tests that it is set and never
# prints, echoes or logs its value.
#
# Google Antigravity reads the plugin's root hooks.json, never hooks/hooks.json, and
# that file runs `sh ./hooks/host-detect.sh antigravity`. Antigravity runs a hook
# from the plugin root, sets PLUGIN_ROOT rather than CLAUDE_PLUGIN_ROOT, runs it
# through cmd /c on Windows, and parses its output
# strictly: only `injectSteps` adds context there, and Claude's `hookSpecificOutput`
# would add nothing. The script stays POSIX sh, because `sh` is what that command
# names. An Antigravity bot chat gets the bot page and the mode file, as a Claude
# Code one does.
set -u

host="${1:-claude}"

pane=0
if [ -n "${ORCA_TERMINAL_HANDLE:-}" ] || [ -n "${ORCA_PANE_KEY:-}" ] || [ -n "${ORCA_TAB_ID:-}" ]; then
    pane=1
fi
token=0
if [ -n "${ORCA_BOT_TOOLS_TOKEN:-}" ]; then
    token=1
fi

if [ "$host" = antigravity ]; then
    plugin_root="${PLUGIN_ROOT:-}"
    if [ -z "$plugin_root" ]; then
        exit 0
    fi
    pages="${plugin_root}/adapters/hosts/antigravity.md"
    opening="This session runs in Google Antigravity."
    if [ "$pane" = 1 ]; then
        pages="${pages} and ${plugin_root}/adapters/hosts/orca.md"
        opening="This session runs in Google Antigravity, in an Orca pane."
    elif [ "$token" = 1 ]; then
        pages="${pages} and ${plugin_root}/adapters/hosts/orca-bot.md"
        opening="This session runs in Google Antigravity, in an Orca bot chat."
    fi
    message="${opening} Before your first tool call, read ${pages} in full."
    if [ "$pane" = 0 ] && [ "$token" = 1 ]; then
        message="${message} For any code task, read ${plugin_root}/skills/hugues-mode/SKILL.md in full before anything else."
    fi
else
    if [ "$pane" = 0 ] && [ "$token" = 0 ]; then
        exit 0
    fi
    bot_chat=0
    if [ "$token" = 1 ] && [ "$pane" = 0 ]; then
        bot_chat=1
    fi

    # Without the plugin root there is no absolute index path to name, so the hook
    # says nothing rather than naming one guessed from the working directory.
    if [ -z "${CLAUDE_PLUGIN_ROOT:-}" ]; then
        exit 0
    fi

    # The plugin root is a filesystem path, so it may hold a quote or a backslash.
    # It goes through a JSON encoder, because a hand-built string breaks the moment
    # the path does.
    index="${CLAUDE_PLUGIN_ROOT}/adapters/hosts/README.md"
    message="This session runs in an ADE. Before your first dispatch, read ${index} in full, then read the page of the first ADE or agent in its lists whose detection test is true. A session that matches no line reads no page."
    if [ "$bot_chat" = 1 ]; then
        mode="${CLAUDE_PLUGIN_ROOT}/skills/hugues-mode/SKILL.md"
        message="${message} This is an Orca bot chat. For any code task, read ${mode} in full before anything else."
    fi
fi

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
