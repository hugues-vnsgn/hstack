# Code review in an Orca pane or chat

Read [orca-pane.md](orca-pane.md) first.

Use this lane only for a [code review whose verdict counts](../workers.md#pick-the-route). Any other omp, `agy` or Claude Code worker gets [its own terminal](orca-worker.md). This lane has no trust dialog and needs no send.

1. Write the brief and a `job.json` with `"review": true`. Without that field, `worker.py` starts no reviewer here and the job ends `blocked`. Never set it for other work. `worker.py --help` lists the other fields. Write `allow` rules as for [Gemini](antigravity.md#start-a-gemini-worker) or [Claude](antigravity.md#start-a-worker). `--help` has omp's. Before every launch, rewrite the file or change its `id`.
2. Find your own handle. It is `$ORCA_TERMINAL_HANDLE`, or if that is unset, the one that `orca terminal list --json` shows for `ORCA_PANE_KEY`, a `tabId:leafId`. A chat has none. One that starts with `structworker_` does not count.
3. Start the review:
   - With a handle, run `orca terminal split --terminal <your handle> --json --command "python3 '<plugin>/adapters/worker.py' --pane '<job.json>'; exit"`. Record `result.split.handle`.
   - Without one, run `orca terminal create --title "review <job>" --json --command "<the same command>"`. Record `result.terminal.handle`. On `selector_not_found`, add `--worktree` as in [step 5](orca-worker.md).
4. From your own shell, in the background if you can, run `python3 "<plugin>/adapters/worker.py" --wait <job.json>`. Do not wait for the terminal to exit.
5. On exit 0, read `<out_dir>/<id>.status.json`. That file is the verdict. If its state is `done`, close a terminal that `create` opened, because its tab stays.
6. On exit 1, the reviewer is lost. If its terminal is still open, read the runner's error there before you report the loss. On Windows, also look for a CLI left running.

If you just checked the quota for a batch, set `skip_quota_check: true`. On Windows, no `allow` rule for Gemini has been seen to work, so send a review that runs commands to Claude.
