#!/bin/sh
# Every source check, in the order CI runs them. Static: proves source and wiring, never host behaviour.
set -u
cd "$(dirname "$0")/.."
failed=
run() {
  echo "==> $*"
  "$@" || failed="$failed
  $*"
}
run python3 -m unittest discover -s tests
run ./scripts/check-plugin.sh
run python3 scripts/check_core.py
run python3 scripts/upstream-diff.py check
run python3 scripts/check_whitespace.py
run python3 scripts/check_docs.py
if [ -n "$failed" ]; then
  echo "FAILED:$failed" >&2
  exit 1
fi
echo 'PASS: all source checks'
