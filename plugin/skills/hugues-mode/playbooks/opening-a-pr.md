### Opening a PR

Invoked at the end of every other playbook.

Never drive, push to, rebase, retarget or merge a PR that `hstack publish` opened. It lands only through `hstack merge`. See **Factory run**.

Work from a git worktree off trunk, and keep unrelated work out of it. Rebase into small, landable commits. Run `/deslop` over the diff before commit.

#### One review

A change that alters behavior gets one fresh reviewer, after your own check and before the PR. When the run opens no PR, the review comes before your final report. Text that an agent follows counts as behavior. An internal rename, formatting or other docs need no reviewer.

- **One reviewer** is the rule, whatever the size or platform. A change that touches money, login or permissions, saving or deleting data, or sending something to people is risky, and so is one that you are not sure about. Take its reviewer from another vendor than the builder's, by step 1 of [Shipping](shipping.md), and record the risk as that step says. An app that saves, edits or deletes one record in its normal way, shows an amount, or words a sign-in error gets one.
- **Three reviewers** only when the user asks, or when the diff changes one of these:
  - a migration or a bulk change of stored data
  - code that charges, pays out or refunds, or that computes that amount
  - the check that decides who may sign in or see what
  - a release or a published format that cannot be rolled back

  Then run **interrogate** in place of the one reviewer, with the [mobile review lens](../references/mobile-review.md) in mobile work. Write the item from this list in `verdict-<n>.md`. A doubt is no item. A contested design is another question, by step 7 of [Feature](feature.md).
- **Never review the same patch twice.** When your playbook or a later step of this run gives this patch an independent reviewer or verifier, that one is the review, and its brief carries the jobs below. For an item on the list above, **interrogate** still runs, at that same step.
- **Who:** an agent that wrote none of the code, on the model that [Workers and models](../../../adapters/workers.md#model-defaults-and-role-labels) names for verification. The chat that runs the playbook starts it. A worker that opens a PR never does. The reviewer edits nothing in your checkout.
- **Brief:** the task in the user's words, the base and head, the two results of [Before review](../worker.md#before-review), and in mobile work the same lens. Then these jobs:
  - Run the change the way a user would, base against head, and hold it against each sentence of the task.
  - For each behavior that the diff removes or changes, say whether the task asked for it. Check the callers that the diff does not show.
  - Prove each finding with a run, then end with `PASS`, `PASS+NOTES` or `FAIL`.
- **After a fix,** one fresh reviewer checks the findings and the fix, also when three reviewers found them.

Before you open the PR, run `scripts/check_records.py "<evidence store>" --repo "<worktree>"`. Add `--playbook "<file>"` when the checklist copies a playbook with numbered steps. Fix each line it prints.

Title: `type(scope): subject`, naming a real symbol when one carries the change. Body: a one-minute briefing under 40 lines with these `##` headings in order, dropping empty ones: `## Why`, `## What changed`, `## Scope`, `## Tradeoffs` (only rejected alternatives a reviewer would otherwise ask about), `## Blast Radius`, `## Verification`.

Stack follow-ups by base branch. Open PRs ready, through the run's PR tool with `draft: false`. Without one, use `gh pr create` without `--draft`, or `origin pr create --status open` when Origin's CLI resolves the repository. Opening a PR does not start a babysit.
