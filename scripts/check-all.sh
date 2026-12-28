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
run python3 scripts/check_whitespace.py
# One venv per checkout: the editable install records this checkout's path, so sibling worktrees must not share it.
venv_key=$(pwd -P | cksum | awk '{print $1}')
export UV_PROJECT_ENVIRONMENT="${UV_PROJECT_ENVIRONMENT:-${XDG_CACHE_HOME:-$HOME/.cache}/hstack-factory-venv-$venv_key}"
run uv run --locked --group dev ruff check factory tests
run uv run --locked --group dev mypy --strict factory tests
# One worker per core, at most 6, because several checkouts run this at once on one machine.
run uv run --locked --group dev pytest tests -n auto --maxprocesses 6 --dist worksteal
# Two jobs by default, because several checkouts build at once on one machine.
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
run python3 scripts/check_os_rule.py
run cargo fmt --all --check
run cargo clippy --locked --workspace --all-targets -- -D warnings
# The scenarios judge the program that this build makes. They need the macOS cage.
if [ "$(uname)" = Darwin ]; then
  target=$(cargo metadata --locked --no-deps --format-version 1 |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
  export HSTACK_BIN="${HSTACK_BIN:-$target/debug/hstack}"
fi
run cargo test --locked --workspace --no-fail-fast
if [ -n "$failed" ]; then
  echo "FAILED:$failed" >&2
  exit 1
fi
echo 'PASS: all source checks'
