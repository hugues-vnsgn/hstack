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
run ./scripts/check-plugin.sh
run python3 scripts/check_core.py
run python3 scripts/upstream-diff.py check
run python3 scripts/check_whitespace.py
run python3 scripts/check_docs.py
export UV_PROJECT_ENVIRONMENT="${UV_PROJECT_ENVIRONMENT:-${XDG_CACHE_HOME:-$HOME/.cache}/hstack-factory-venv}"
run uv run --group dev ruff check factory tests
run uv run --group dev mypy --strict factory tests
run uv run --group dev pytest tests
if [ -n "$failed" ]; then
  echo "FAILED:$failed" >&2
  exit 1
fi
echo 'PASS: all source checks'
