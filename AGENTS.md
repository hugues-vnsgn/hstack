# hStack

hStack ships two parts from this repository. `factory/` is the AI Software Factory Control
Plane, a stdlib-only Python package that releases as `factory-v*`. `plugin/` holds the
hStack skills, which release as `v*`. `tests/` covers the factory, the plugin's seal and
the skills' references to `hstack` commands. Branch `legacy/0.5` is frozen history and
takes no new commits. This file holds only what the checks cannot enforce.

## Checks

Run `./scripts/check-all.sh` from your worktree before each commit; it must pass. When
it fails, fix the cause it names.

The checks are static and prove source and wiring only. A claim about host, CLI or
mobile behavior in docs, release notes or a PR body needs *observed* evidence from that
host, domain and target. Write anything unobserved as a gap.

End every edit under `plugin/` with `python3 -I -B scripts/seal_plugin.py`, then run the
checks. The seal test fails a plugin edit that skips the reseal. A reseal rewrites three
seal files, so plugin PRs merge one at a time.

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
the playbook's gates. A merge of a PR that touches `factory/`, `tests/`, `.github/` or
`plugin/` needs the owner's go-ahead for that task. For such a merge, an autopilot grant
counts only for the task it names, and a grant for a whole run does not cover it.
