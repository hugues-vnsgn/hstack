# Verify an existing fix

Use this mode when an open pull request or merged commit plausibly fixes the report. [reproduce.md](reproduce.md) sends you here from its step 2, and its safety rules still hold.

The existing artifact owns the fix. Verify it. Do not edit it, author a competing patch, or open another pull request.

## Qualify the artifact

Require one concrete artifact:

- An open pull request with code changes that address the symptom
- A merged pull request
- A merged commit with matching code and intent

A thread claim, tracker status, branch name, or cause hypothesis without a pull request or commit is not enough.

When several artifacts exist, choose the one linked from the report or its ticket. Otherwise choose the closest match to the affected code and state why.

### Whose code it is

The patched build runs the pull request's code on the user's machine. Check where the branch lives before you fetch or build it:

`gh pr view <number> --json isCrossRepository,headRepositoryOwner,author,headRefOid,baseRefName`

- `isCrossRepository` is `false`: the branch is in the same repository. Go on.
- `isCrossRepository` is `true`: it is a fork. Hold until the user says yes to this pull request at this `headRefOid`. Name the author and the repository in the question. A new commit needs a new yes.

If you cannot tell, treat it as a fork.

## Measure the baseline

For an open pull request, use its base branch as the baseline. For a merged fix, use the revision immediately before the fix when that revision builds and represents the old behavior.

Follow steps 3 to 7 of [reproduce.md](reproduce.md#3-check-the-control-adapter) on that revision. The one question to the user names both revisions. Save the evidence in `<evidence>/baseline/`.

If the symptom does not appear twice on the baseline, there is no baseline. Do not claim that the fix works.

## Measure the patched build

Create a second worktree at the pull request's `headRefOid` or at the fix commit. Use the same environment and data.

1. Run the same UI path.
2. Repeat it twice.
3. Confirm that the broken state is gone.
4. Confirm the expected state appears.
5. Capture the recording, the screenshot, and the same state check, in `<evidence>/patched/`.

Do not stop at compilation or tests. The after result must come from a running patched app.

## Outcomes

| Verdict | When |
|---|---|
| `confirmed` | The baseline reproduces twice and the patched build resolves it twice. |
| `insufficient` | The symptom appears on both baseline and patched builds. |
| `inconclusive` | The baseline does not reproduce, the patched app cannot run, or the evidence does not show the discriminating state. State which half could not be measured. |

Clean up both builds and both worktrees as step 8 of [reproduce.md](reproduce.md#8-write-the-result) says. Write one `result.json`. Its `outcome` and `attempts` describe the baseline, and one more field describes the fix:

```json
"existing_fix": {
	"artifact": "https://github.com/<owner>/<repo>/pull/<number>",
	"patched_revision": "<full SHA>",
	"verdict": "confirmed",
	"attempts": []
}
```

`artifact` is the full commit SHA when there is no pull request. Its `attempts` have the same shape as those of the baseline. The verdict `confirmed` holds only once the baseline's `media_check` is `yes`. Tell the user the verdict and the before and after result. Open no pull request.
