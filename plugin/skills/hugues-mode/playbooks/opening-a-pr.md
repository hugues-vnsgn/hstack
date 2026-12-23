### Opening a PR

Invoked at the end of every other playbook.

Never drive, push to, rebase, retarget or merge a PR that `hstack publish` opened. It lands only through `hstack merge`. See **Factory run**.

Work from a git worktree off trunk, and keep unrelated work out of it. Rebase into small, landable commits. Run `/deslop` over the diff before commit.

#### One review

A change that alters behavior gets one fresh reviewer, after your own check and before the PR. When the run opens no PR, the review comes before your final report. Text that an agent follows counts as behavior. An internal rename, formatting or other docs need no reviewer.

- **One is enough** for most changes. When step 1 of [Shipping](shipping.md) calls the change risky, take that one reviewer from another vendor, as the step says.
- **Three reviewers** only when a mistake could lose or leak people's data, move money, let the wrong person in, or not be undone after release. Then run **interrogate** in place of the one reviewer, with the [mobile review lens](../references/mobile-review.md) in mobile work. A large change, a mobile change or a doubt is no reason for three.
- **Never review the same patch twice.** When your playbook or a later step of this run gives this patch an independent reviewer or verifier, that one is the review.
- **Who:** an agent that wrote none of the code, started by the chat that runs the playbook, on the model that [Workers and models](../../../adapters/workers.md#model-defaults-and-role-labels) names for verification. It edits nothing in your checkout.
- **Brief:** the task in the user's words, the base and head, the two results of [Before review](../worker.md#before-review), and in mobile work the same lens. Then these jobs:
  - Run the change and hold it against each sentence of the task.
  - For each behavior that the diff removes or changes, say whether the task asked for it. Check the callers that the diff does not show.
  - Prove each finding with a run, then end with `PASS`, `PASS+NOTES` or `FAIL`.
- **After a fix,** one fresh reviewer checks the findings and the fix, also when three reviewers found them.

Before you open the PR, run `scripts/check_records.py "<evidence store>" --repo "<worktree>"`. Add `--playbook "<file>"` when the checklist copies a playbook with numbered steps. Fix each line it prints.

Title: `type(scope): subject`, naming a real symbol when one carries the change. Body: a one-minute briefing under 40 lines with these `##` headings in order, dropping empty ones: `## Why`, `## What changed`, `## Scope`, `## Tradeoffs` (only rejected alternatives a reviewer would otherwise ask about), `## Blast Radius`, `## Verification`.

Stack follow-ups by base branch. Open PRs ready, through the run's PR tool with `draft: false`. Without one, use `gh pr create` without `--draft`, or `origin pr create --status open` when Origin's CLI resolves the repository. Opening a PR does not start a babysit.
