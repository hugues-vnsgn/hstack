#!/bin/sh
# Print the worktree for one task, creating it when needed: <repo>.worktrees/<branch>,
# beside the repository because check_plugin.py walks everything under the root.
set -eu
if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  echo 'usage: worktree.sh <feat|fix>/<slug> [base-ref]' >&2
  exit 2
fi
branch=$1
newline='
'
case $branch in
  *"$newline"*) valid= ;;
  *) valid=$(printf '%s\n' "$branch" | grep -Ex '(feat|fix)/[a-z0-9]+(-[a-z0-9]+)*' || true) ;;
esac
if [ -z "$valid" ]; then
  echo "worktree.sh: name the branch fix/<slug> for a defect fix or feat/<slug> for anything else, in kebab case" >&2
  exit 2
fi
common=$(git rev-parse --path-format=absolute --git-common-dir)
path="$(dirname "$common").worktrees/$branch"
git worktree prune
held=$(git worktree list --porcelain | awk -v ref="branch refs/heads/$branch" '
  /^worktree / { tree = substr($0, 10) }
  $0 == ref { print tree }')
if [ -n "$held" ]; then
  echo "$held"
  exit 0
fi
if git show-ref --verify --quiet "refs/heads/$branch"; then
  git worktree add "$path" "$branch" >&2
elif [ "$#" -eq 2 ]; then
  git worktree add --no-track -b "$branch" "$path" "$2" >&2
else
  git fetch origin >&2
  if git show-ref --verify --quiet "refs/remotes/origin/$branch"; then
    git worktree add --track -b "$branch" "$path" "origin/$branch" >&2
  else
    git worktree add --no-track -b "$branch" "$path" origin/main >&2
  fi
fi
echo "$path"
