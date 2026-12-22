### Worktree and simulator cleanup

1. Snapshot and audit. Record `df -h /`, then script the read-only checks below and run them on every worktree (principle-build-the-lever), with each one's `du -sh`. Take paths from `git worktree list --porcelain`, never hand-typed, since a hand-typed `myrepo-worktrees/x` misses one that lives at `.cursor/worktrees/myrepo/x` (principle-encode-lessons-in-structure). Its first entry is the primary checkout, which always stays. `<base>` is `origin/main`. Use `origin/<branch>` when the default branch is not `main` or PRs target another branch. Skip the fetch, because a stale base only holds more.

   **Every worktree starts as `hold` and leaves it only when all five checks pass. An error, or an answer you could not get, is not a pass.**

   | Check | Command | Passes only when |
   |---|---|---|
   | Unlocked | `git worktree list --porcelain` | The entry has no `locked` line. |
   | Uncommitted work | `git --no-optional-locks -C "<path>" status --porcelain --untracked-files=all` | It exits 0 and prints nothing. Otherwise record the `??` lines as `scratch:N` and the rest as `wip:N` for step 4. |
   | PR | `gh pr list --head "<branch>" --state all --json number,state,headRefOid,baseRefName`, run in the repository, or the forge's equivalent | It exits 0 and lists no `OPEN` PR. A detached HEAD has no branch to look up, so it holds. |
   | Merged | `git -C "<path>" merge-base --is-ancestor HEAD "<base>"` | It exits 0. After a squash merge it exits 1, and then a `MERGED` PR into that base must have a `headRefOid` equal to `git -C "<path>" rev-parse HEAD`. |
   | Recent chat | `find "<store>/" -type f -mtime -5 -exec rg -uuuz -liF -- "<folder name>" {} +`, for each transcript store | It prints nothing at all, errors included. |

   `<store>` is the folder where a host keeps its transcripts, subagents included. Search one for every host the user ran in this repository, and only where the user authorized it. Never go looking for private history to fill a gap. `<folder name>` is the last part of the worktree's path, so absolute, `~` and relative mentions all match.

   An empty search proves nothing until you have seen it work. Keep the slash after `<store>`, because `find` does not enter a symlinked folder without it. For each transcript file type among the recent files, run the same command with the primary checkout's path and see a file listed, because `rg` skips a compressed transcript in silence when its decompressor is missing. A store that is missing, unauthorized or fails this proof holds every worktree until the user clears them by name. So does a Cursor store with a recent file, because Cursor records no working directory. A folder name with a space or a non-ASCII character can be stored escaped, so that worktree holds too. A store whose `find` runs cleanly and lists no recent file passes.

   Name each held row for its reason. A row that only the chat check holds is `verify-recent-chat`, and a row that passes everything is a `candidate`. A worktree just handed to a worker is clean and reads as merged, so the chat check and step 2 are all that protect it. This session's own transcript matches every worktree it listed, and step 3 discounts it.
2. The bucket is advice, not permission. The pinned and active chats are the real artifact (principle-prove-it-works). Get that set from the user or sidebar and cross-check every candidate. The lever has marked `safe` a worktree the user had pinned, so the pinned set wins.
3. Verify usage before deleting. For every `verify-recent-chat` row, or anything you doubt, fan subagents out to read the transcripts and report whether the chat is pinned or ongoing and which worktrees it touches (principle-guard-the-context-window, transcripts are bulk). A pinned chat spawns arena and repro trees into sibling worktrees via background subagents, and those are in use even when their names never hit the sidebar. Pick each subagent's reasoning level for the job, per the Subagents section.
4. Pause on irreversible loss. `wip:N` is N tracked uncommitted edits. Show the diff and get a decision first, since removing a clean worktree is recoverable from its branch but uncommitted work is gone. `scratch:N` is untracked throwaway, safe to drop, but name the files. Per Autonomy, clean and merged and not-in-use proceeds. `wip` and in-use pause.
5. Prune the confirmed set. Per path, `git worktree remove --force <path>`. If the dir survives on ignored build artifacts, `rm -rf` it, then `git worktree prune`. Branch refs survive, so no commits are lost. Confirm with `df -h /` and re-list.
6. Simulators and other reclaimers. Simulators are usually the next-biggest win. `xcrun simctl --set testing delete all` (XCTestDevices clones), `xcrun simctl delete unavailable`, and `xcrun simctl runtime list` then `runtime delete <id>` for old runtimes. More when needed: Xcode `DerivedData` and `iOS DeviceSupport`, `~/Library/Application Support/Cursor` (`state.vscdb.backup`, and `snapshots/roots/<root>` where a `<root>` named for a folder you opened as a workspace balloons), package caches (pnpm, uv, brew, yarn). Clear only caches the user has not said to keep.

This is the one playbook that deletes user state with no code review to catch a slip, so the gates above are the review.

**Reply:** `df -h /` before and after with space reclaimed, the worktrees pruned, and a one-line reason for each held back (in-use by which chat, or uncommitted work).
