# hStack

hStack is an agent workflow plugin for Claude Code, Codex and Cursor. `plugin/` is the
shipped product, and its Markdown skills are product source. This file holds only what
the checks cannot enforce.

## Checks

Run `./scripts/check-all.sh` from your worktree before each commit; it must pass. When
it fails, fix the cause it names. Never edit a frozen fixture, regenerate a receipt or
reseal the payload to hide a change you did not mean to make: sealing records an edit,
it does not approve one.

The checks are static and prove source and wiring only. A claim about host or mobile
behavior in docs, release notes or a PR body needs *observed* evidence from that host,
domain and target. Write anything unobserved as a gap.

## Worktrees

Every task that edits files runs in its own worktree on its own branch, and the primary
checkout stays on `main`. Enter one with `cd "$(scripts/worktree.sh feat/<slug>)"`, or
`fix/<slug>` for a defect fix; it lands beside the repository, never inside it. If your host already put you in a linked worktree, keep
it and name its branch the same way. A parallel writer gets
`scripts/worktree.sh <your-branch>-<n> <your-branch>`. Read-only tasks stay where they are.

After the owner merges, run `git worktree remove <path>`, then `git branch -d <branch>`.
Both refuse when work would be lost; on a refusal, stop and report it to the owner.

`docs/planning/` and the local `private/planning-snapshots` branch hold the owner's
private planning. They exist only in the primary checkout and stay on this machine.

## Publishing

Pushing, opening a PR, merging and releasing each need the owner's go-ahead for the
current task. An operator's autopilot grant is that go-ahead for the run's PRs, within
the playbook's gates.
