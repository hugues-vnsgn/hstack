#!/bin/sh
# Runs the scenarios against the Python factory of a checkout. The first argument that is a folder
# names the checkout, and the default is this one. The others go to the scenario runner.
#
# `uv run` would stay between a scenario and the program, so a kill would reach `uv` and not the
# program. That is why this syncs an environment once and names the program in it.
set -eu
here=$(cd "$(dirname "$0")/../.." && pwd -P)
checkout=$here
if [ $# -gt 0 ] && [ -d "$1" ]; then
  checkout=$(cd "$1" && pwd -P)
  shift
fi
key=$(printf '%s' "$checkout" | cksum | cut -d' ' -f1)
UV_PROJECT_ENVIRONMENT=$here/target/scenarios/python-$key
export UV_PROJECT_ENVIRONMENT
(cd "$checkout" && uv sync --quiet --locked --no-dev)
HSTACK_BIN=$UV_PROJECT_ENVIRONMENT/bin/hstack
export HSTACK_BIN
cd "$here"
exec cargo test --quiet -j 2 -p factory-scenarios --test scenarios -- "$@"
