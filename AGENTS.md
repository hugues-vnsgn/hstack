# hStack

hStack is the AI Software Factory Control Plane. `factory/` is the shipped stdlib-only
Python package, and `tests/` covers it. The legacy 0.5.x agent workflow plugin lives on
branch `legacy/0.5` (cut from `v0.5.18`, `907f408`). This file holds only what the checks
cannot enforce.

## Checks

Run `./scripts/check-all.sh` from your worktree before each commit; it must pass. When
it fails, fix the cause it names.

The checks are static and prove source and wiring only. A claim about host, CLI or
mobile behavior in docs, release notes or a PR body needs *observed* evidence from that
host, domain and target. Write anything unobserved as a gap.

## Worktrees

Every task that edits files runs in its own worktree on its own branch, and the primary
checkout stays on `main`. Enter one with `cd "$(scripts/worktree.sh feat/<slug>)"`, or
`fix/<slug>` for a defect fix; it lands beside the repository, never inside it. If your
host already put you in a linked worktree, keep it and name its branch the same way. A
parallel writer gets `scripts/worktree.sh <your-branch>-<n> <your-branch>`. Read-only
tasks stay where they are.

After the owner merges, run `git worktree remove <path>`, then `git branch -d <branch>`.
Both refuse when work would be lost; on a refusal, stop and report it to the owner.

`docs/planning/` and the local `private/planning-snapshots` branch hold the owner's
private planning. They exist only in the primary checkout and stay on this machine.

## Publishing

Pushing, opening a PR, merging and releasing each need the owner's go-ahead for the
current task. An operator's autopilot grant is that go-ahead for the run's PRs, within
the playbook's gates.
