### Opening a PR

Invoked at the end of every other playbook.

Never drive, push to, rebase, retarget or merge a PR that `hstack publish` opened. It lands only through `hstack merge`. See **Factory run**.

Work from a git worktree off trunk, and keep unrelated work out of it. Rebase into small, landable commits. Run `/deslop` over the diff before commit.

Run `scripts/check_records.py <folder> --repo <worktree>` twice: with `--final` on a worker's own folder before you accept its work, and without it on the run's evidence store before you open the PR. Add `--playbook <file>` when the checklist copies a playbook with numbered steps. Fix each line it prints.

Title: `type(scope): subject`, naming a real symbol when one carries the change. Body: a one-minute briefing under 40 lines with these `##` headings in order, dropping empty ones: `## Why`, `## What changed`, `## Scope`, `## Tradeoffs` (only rejected alternatives a reviewer would otherwise ask about), `## Blast Radius`, `## Verification`.

Stack follow-ups by base branch. Open PRs ready, through the run's PR tool with `draft: false`. Without one, use `gh pr create` without `--draft`, or `origin pr create --status open` when Origin's CLI resolves the repository. Opening a PR does not start a babysit.
