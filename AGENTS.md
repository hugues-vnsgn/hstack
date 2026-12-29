# hStack

hStack ships two parts from this repository, in one release, `v*`. `crates/factory` is the
AI Software Factory Control Plane, the Rust program `hstack`, and `crates/scenarios` judges
it from outside. `plugin/` holds the hStack skills. `tests/` covers the skills and the scripts,
and `tests/parity` holds answers that the old Python factory gave. Branch `legacy/0.5` is
frozen history and takes no new commits. This file holds only what the checks cannot enforce.

## Checks

Run `./scripts/check-all.sh` from your worktree before each commit; it must pass. When
it fails, fix the cause it names.

A commit that changes only Markdown files skips this check, unless the owner asks for it.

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

After the owner merges, check that `gh pr view <n> --json state,headRefOid` says `MERGED`
with the branch tip's SHA; a squash merge leaves no other proof. Then run
`git worktree remove <path>`, `git branch -d <branch>`, and last
`git push origin --delete <branch>`. The local commands refuse when work would be lost.
On a mismatch or refusal, stop and tell the owner.

## Publishing

Pushing, opening a PR, merging and releasing each need the owner's go-ahead for the
current task. An operator's autopilot grant is that go-ahead for the run's PRs, within
the playbook's gates. A merge of a PR that touches `crates/`, `tests/`, `.github/` or
`plugin/` needs the owner's go-ahead for that task. For such a merge, an
autopilot grant counts only for the task it names, and a grant for a whole run does not
cover it.

Run the skills of every release live in Claude Code, Google Antigravity, Orca and omp before
you publish it.

Release with `scripts/release.py`: `draft` builds, tests and uploads, and `publish` makes it public.
Each needs the owner's go-ahead. There is no other way.

Before a release, check pstack for updates as [PSTACK.md](PSTACK.md) says. After a release,
delete the older notes from `docs/`. The GitHub release keeps them.
