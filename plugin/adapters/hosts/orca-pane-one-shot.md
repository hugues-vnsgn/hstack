# One-shot worker in an Orca pane

Read [orca-pane.md](orca-pane.md) first.

This is the headless lane. Use it for every `worker.py` job in [the route table](../workers.md#pick-the-route) except `<provider>/<id>`. It has no trust dialog and needs no send.

1. Write the brief and a `job.json`. `worker.py --help` lists the fields. Before every launch, rewrite the file or change its `id`.
2. Find your own handle. It is `$ORCA_TERMINAL_HANDLE`, or if that is unset, the one that `orca terminal list --json` shows for `ORCA_PANE_KEY`, a `tabId:leafId`. If you find none, or it starts with `structworker_`, run the job in your own shell without `--pane`, and say so.
3. Run `orca terminal split --terminal <your handle> --json --command "python3 '<plugin>/adapters/worker.py' --pane '<job.json>'; exit"`. Record `result.split.handle`.
4. From your own shell, in the background if you can, run `python3 "<plugin>/adapters/worker.py" --wait <job.json>`. Do not wait for the pane to exit.
5. On exit 0, read `<out_dir>/<id>.status.json`. That file is the verdict.
6. On exit 1, the worker is lost. If its pane is still open, read the runner's error there before you report the loss. On Windows, also look for a CLI left running.

If you just checked the quota for a batch, set `skip_quota_check: true`. On Windows, no `allow` rule for Gemini has been seen to work, so send a role that runs commands to Claude.
