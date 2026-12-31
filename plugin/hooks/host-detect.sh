#!/usr/bin/env bash
# hStack host detection. Runs at session start in Claude Code and in Google
# Antigravity, and gives that session the page of the place it runs in.
#
# Prose could not make that reliable: across rounds 2 to 4 of PR 142, a session
# found its Orca rules in 2 of 6 Orca runs, and the runs that missed them never
# mentioned Orca at all. A hook does the test where the session cannot miss it.
#
# The hook adds no gate and no authority. A Claude Code session outside Orca gets no
# message until a compaction. In an Orca bot chat the hook also names the hugues-mode
# skill, because the bot may never get it from a slash command. One did not expand in a
# group message on Orca 1.4.293, and in a handoff or an automation body it is unobserved.
# The Skill tool refuses a user-only skill. Claude Code's docs allow the call when the
# user's message names the skill, which is unobserved here.
#
# The written check in workers.md stays. It is the only path for Codex and omp,
# which load no plugin hook.
#
# The page names below are files in adapters/hosts/, and each place is the title of its page,
# but an Orca chat gets the pane page. Change both together, and the places with orca_place
# in adapters/worker.py. A pane page also binds a session that only watches or answers, so its
# deadline names an orca command and a message beside the first dispatch, as adapters/host.md
# does. Each page's own table names the page to read before each kind of step.
#
# In Claude Code the message carries the whole page, read from the file at run time, so
# the two cannot drift and the session holds its rules even if it opens nothing. A named
# page was not enough: asked to print its ORCA_ variables with the bot token set, a
# session that was only told to read its page printed the token in 12 of 12 headless
# runs, and one that held the page masked it in 6 of 6. Claude Code cuts a hook's text
# at 10,000 characters, and tests/test_plugin_hooks.py holds each message under that.
# The last line lets a session see a cut.
#
# Antigravity still gets the page's name. How much text it takes from a hook is
# unobserved, and a refused message would lose the Antigravity page too.
#
# After a compaction a Claude Code session has lost the pages it read, and Claude Code
# runs this hook again with `"source": "compact"` on stdin. The message then carries the
# page again and sends the session back to the host contract. The event is read with a
# one-second limit, because a host that leaves stdin open would otherwise hold the hook
# until its timeout. Without python3, or where the read fails, as it does with a Windows
# build of Python that cannot wait on a pipe, a compaction gets the first message again. Observed in a headless Claude Code 2.1.357 session: after
# `/compact` the hook ran as SessionStart:compact and the session held this message.
# Antigravity documents no second run, so its one message says to read the pages again
# after a compaction. That is unobserved.
#
# Observed: in an Orca 1.4.241 and a 1.4.321 pane, ORCA_TERMINAL_HANDLE, ORCA_PANE_KEY
# and ORCA_TAB_ID are all set. ORCA_BOT_TOOLS_TOKEN is set in an Orca 1.4.271 bot chat
# and unset in a pane, and the three pane variables are unset in a bot chat. A bot
# chat is the token set with all three pane variables unset. A session with the token
# and any pane variable gets the pane page, because a bot's worker must never get the bot
# one. Orca 1.4.321's source strips the token from every pane, and four workers that a bot
# started on 1.4.281 had none. A worker that runs as a chat has no pane, and only
# ORCA_TERMINAL_HANDLE of the pane variables, `structworker_...`. It gets the pane page too,
# which says so. A chat that is neither a bot nor a worker has none of the four variables,
# only ORCA_STRUCTURED_SESSION. That was observed on Orca 1.4.327 on 2026-12-31 in Claude Code
# and in Antigravity, where only the names were read. It gets the pane page. The other two
# kinds of chat set that variable too, so it is tested last. The token is Orca's key to
# the bot tool relay, so the hook tests that it is set and never prints, echoes or logs
# its value.
#
# Google Antigravity reads the plugin's root hooks.json, never hooks/hooks.json, and
# that file runs `sh ./hooks/host-detect.sh antigravity`. Antigravity runs a hook
# from the plugin root and through cmd /c on Windows. It was seen to set PLUGIN_ROOT, not
# CLAUDE_PLUGIN_ROOT, which its docs name only for a plugin's MCP servers. It parses the
# output strictly: only `injectSteps` adds context there, and Claude's `hookSpecificOutput`
# would add nothing. The script stays POSIX sh, because `sh` is what that command
# names.
#
# worker.py sets HSTACK_WORKER in every CLI it starts. That worker starts no agents,
# so it gets no Orca page, and nothing after a compaction: its brief names what it reads.
# A worker started another way looks like a lead here.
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
    page="${plugin_root}/adapters/hosts/orca-pane.md"
elif [ -n "${ORCA_BOT_TOOLS_TOKEN:-}" ]; then
    place="an Orca bot chat"
    page="${plugin_root}/adapters/hosts/orca-bot.md"
elif [ -n "${ORCA_STRUCTURED_SESSION:-}" ]; then
    place="an Orca chat"
    page="${plugin_root}/adapters/hosts/orca-pane.md"
fi

# Only Claude Code sends the event. Reading it to its end could hang where stdin stays open,
# so the whole read has one second. -I keeps a json.py in the project folder from running.
compacted=""
if [ "$host" != antigravity ] && [ -z "${HSTACK_WORKER:-}" ] && [ ! -t 0 ]; then
    compacted=$(python3 -I -c '
import json, os, select, time
data, end = b"", time.monotonic() + 1
try:
    while select.select([0], [], [], max(0, end - time.monotonic()))[0]:
        chunk = os.read(0, 65536)
        if not chunk:
            break
        data += chunk
    event = json.loads(data)
    if isinstance(event, dict) and event.get("source") == "compact":
        print("yes")
except Exception:
    pass' 2>/dev/null) || compacted=""
fi

if [ "$host" = antigravity ]; then
    message="This session runs in Google Antigravity${place:+, in ${place}}. Before your first tool call, read ${plugin_root}/adapters/hosts/antigravity.md in full${place:+, and ${page} in full. Its table names the page to read before each kind of step}. Read what this message names again after a compaction."
elif [ -n "$compacted" ]; then
    message="This session was compacted, so the pages it read are gone. If this session uses an hStack skill, read ${plugin_root}/adapters/host.md in full again before your next tool call."
    if [ "$place" = "an Orca bot chat" ]; then
        message="${message} This session runs in ${place}. Before any other tool call, read the page below again."
    elif [ -n "$place" ]; then
        message="${message} This session runs in ${place}. Before your next dispatch, orca command or message with another session, read the page below again. Its table names the page to read again before each kind of step."
    fi
elif [ "$place" = "an Orca bot chat" ]; then
    # A bot chat may never edit a repository file, so its rules bind before any dispatch.
    message="This session runs in ${place}. Before any other tool call, read the page below."
elif [ -n "$place" ]; then
    message="This session runs in ${place}. Before your first dispatch, orca command or message with another session, read the page below. Its table names the page to read before each kind of step."
else
    exit 0
fi
if [ "$place" = "an Orca bot chat" ]; then
    message="${message} For any code task, read ${plugin_root}/skills/hugues-mode/SKILL.md in full before anything else."
fi
if [ -n "$place" ] && [ "$host" != antigravity ]; then
    if [ -r "$page" ]; then
        message=$(
            printf '%s The page below is all of %s, and its links start there. ' "$message" "$page"
            printf 'Open that file only if the text stops before "End of page." or is gone after compaction.\n\n'
            cat "$page"
            printf '\nEnd of page.'
        )
    else
        message="${message} No page follows, because ${page} could not be read. Say so to the user."
    fi
fi

# The plugin root is a filesystem path, so it may hold a quote or a backslash. The
# message goes through a JSON encoder, because a hand-built string breaks the moment
# the path does.
#
# Run python3 rather than look it up: Windows puts a Microsoft Store stub named
# python3 on PATH, which `command -v` finds and which exits 49 when run.
if python3 -I -c '' >/dev/null 2>&1; then
    python3 -I -c '
import json, sys
host, text = sys.argv[1], sys.argv[2]
if host == "antigravity":
    output = {"injectSteps": [{"systemMessage": {"systemMessage": text}}]}
else:
    output = {"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": text}}
print(json.dumps(output))' "$host" "$message"
else
    # No JSON encoder on the host. Escape the two characters that JSON reserves and
    # each line end, and drop the other control characters, which no page holds.
    escaped=$(printf '%s\n' "$message" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' |
        awk 'NR > 1 { printf "\\n" } { printf "%s", $0 }' | tr -d '\000-\037')
    if [ "$host" = antigravity ]; then
        printf '{"injectSteps":[{"systemMessage":{"systemMessage":"%s"}}]}\n' "$escaped"
    else
        printf '{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"%s"}}\n' "$escaped"
    fi
fi
