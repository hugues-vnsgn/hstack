# Verify an existing fix

Use this mode when an open pull request or merged commit plausibly fixes the report. [reproduce.md](reproduce.md) sends you here from its step 2, and its safety rules still hold.

The existing artifact owns the fix. Verify it. Do not edit it, author a competing patch, or open another pull request.

## Qualify the artifact

Require one concrete artifact:

- An open pull request of the project's own repository, with code changes that address the symptom
- A merged pull request
- A merged commit with matching code and intent

A thread claim, tracker status, branch name, or cause hypothesis without a pull request or commit is not enough. Neither is a pull request that was closed without a merge, or one in another repository, whatever the report says.

When several artifacts exist, choose the one that the project's ticket or the report names. Otherwise choose the closest match to the affected code and state why.

### Whose code it is

The patched build runs the pull request's code on the user's machine. Run this in the project, with the number only, before you fetch or build anything. With a link in place of the number, `gh` reads the repository that the link names.

`gh pr view <number> --json url,state,isCrossRepository,headRepository,headRepositoryOwner,author,headRefOid,baseRefName,mergeCommit`

1. Compare `url` with `git remote -v`. If it is not in the project's own repository, it is no artifact.
2. Read `state`. `CLOSED` is no artifact. `MERGED` is a merged fix: test `mergeCommit.oid`, which the project has accepted already, and skip the next step.
3. For `OPEN`, read `isCrossRepository`:
   - `false`: the branch is in the same repository. Go on.
   - `true`: it is a fork. Hold until the user says yes to this pull request at this `headRefOid`. Name the author and the head repository in the question. A new commit needs a new yes, and the yes to the test environment is not this yes. That holds for a worker's brief too.

If you cannot tell, treat it as a fork. If the user says no, or you cannot ask, do not build the fix. Still measure the baseline, and the verdict is `inconclusive`.

## Measure the baseline

For an open pull request, use its base branch as the baseline, as step 2 of [reproduce.md](reproduce.md#2-check-who-owns-the-fix) fetched it. For a merged fix, use the revision immediately before the fix when that revision builds and represents the old behavior.

Follow steps 3 to 7 of [reproduce.md](reproduce.md#3-check-the-control-adapter) on that revision. The one question to the user names both revisions. Save the evidence in `<evidence>/baseline/`.

If the symptom does not appear twice on the baseline, there is no baseline. Do not claim that the fix works.

## Measure the patched build

First run the adapter's cleanup for the baseline, and check that its app no longer runs. An app that still holds the port would answer in place of the patched one, and its data could change the result. Keep the baseline's evidence and worktree.

Create a second worktree at the pull request's `headRefOid` or at the fix commit. Use the same environment and data.

For an open pull request, run `git -C "<project>" fetch <remote> pull/<number>/head`, then `git -C "<project>" worktree add --detach "<worktree>" <headRefOid>`. Never use `gh pr checkout`: it changes the user's checkout and takes the newest commit, not the one that you checked.

1. Launch the app from the second worktree, and run the adapter's doctor check. Confirm that the app you drive is the patched revision. If you cannot, the verdict is `inconclusive`.
2. Drive the same UI path twice, with a reset in between. If the baseline also had correct attempts, two are not enough. Drive the patched build at least twice as often as you drove the baseline.
3. Confirm that the broken state is gone in every attempt.
4. Confirm that the expected state appears.
5. Capture the recording, the screenshot, and the same state check, in `<evidence>/patched/`.

Do not stop at compilation or tests. The after result must come from a running patched app.

## Outcomes

| Verdict | When |
|---|---|
| `confirmed` | The baseline reproduces twice, and every attempt on the patched build ends in the correct state. If the baseline also had correct attempts, give both counts. |
| `insufficient` | The baseline reproduces twice, and the patched build still shows the symptom or another wrong state. |
| `inconclusive` | The baseline is blocked or does not reproduce, the patched app cannot run or may not, the budget ends before enough attempts, or the evidence does not show the discriminating state. State which half could not be measured. |

Clean up both builds and both worktrees as step 8 of [reproduce.md](reproduce.md#8-write-the-result) says. Write one `result.json`. Its `outcome` and `attempts` describe the baseline, and one more field describes the fix:

```json
"existing_fix": {
	"artifact": "https://github.com/<owner>/<repo>/pull/<number>",
	"patched_revision": "<full SHA>",
	"verdict": "confirmed",
	"attempts": []
}
```

`artifact` is the full commit SHA when there is no pull request. Its `attempts` have the same shape as those of the baseline. The verdict `confirmed` holds only once the baseline's `media_check` is `yes`. A worker writes it with `media_check: "pending"`, and its lead corrects both after asking the reader. Tell the user the verdict and the before and after result. Open no pull request.
