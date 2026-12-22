#!/bin/sh
exec "$RIG_PYTHON" -I -S "$RIG_FAKE_AGENT" "$RIG_ROOT" "${0##*/}" "$@"
