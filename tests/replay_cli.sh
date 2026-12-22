#!/bin/sh
# Answers a command line from the file named after it, logs it, and leaks the bot token on stderr.
line="${0##*/} $*"
echo "$line" >> "$RIG_ROOT/calls.txt"
echo "$ORCA_BOT_TOOLS_TOKEN" >&2
[ -f "$RIG_ROOT/replies/$line" ] || exit 1
exec /bin/cat "$RIG_ROOT/replies/$line"
