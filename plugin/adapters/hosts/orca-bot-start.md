# Start a worker from an Orca bot chat

Read [orca-bot.md](orca-bot.md) first.

1. Make the item: `orca bot item add --title <t> --done-means <t>`.
2. Write the brief to a file, per [workers.md](../workers.md#write-the-brief). Add:
   - the branch name, if the target repo's rules set one;
   - the ban on tools, and for a Gemini worker the sandbox rule, from [What you may run](orca-bot.md#what-you-may-run);
   - for a Gemini worker, the diff as a file. Its sandbox can block git, and commands on files outside its worktree. It uses its file tools for those files;
   - a request to list, in the evidence report, the files it read before the task: `worker.md`, the mode file and its host page.
3. Take the model and effort from the role's line in the target repo's `.hstack/models.md`. A model named in chat holds for that job only. A lasting change goes in that file, never in bot memory.
4. Check that the alternative can run:
   - `orca agent installed --json` lists `claude` or `antigravity`.
   - `orca agent models --agent <id> --json` lists the base model at that effort, or at [its nearest level](../workers.md#model-defaults-and-role-labels).
   - For Gemini, `agy models` lists `<model>-<effort>`. If `agy` is missing or that command fails, trust Orca's list and mark the alternative "unverified: agy models unreadable".
   - For Gemini, `python3 "<plugin>/adapters/worker.py" --check-quota <model>-<effort>` does not say `"available": false`.

   If a check fails, take the next alternative. Report the skipped one and why, with an empty bucket's name and reset.
5. Orca takes a worker's permission mode from this chat or the owner's settings, by default `full-access`, which never asks. Run `orca orchestration worker-start --spec-file <brief> --agent claude --model <id> --effort <level> --item <n> --worktree new-child --repo id:<repo> --base-branch origin/main --name <slug> --json`. For Gemini, use `--agent antigravity --model gemini-4-<name>-<effort>` and no `--effort`.
6. Record the receipt's `mode`, model and effort in the evidence folder. Either mode, `terminal` or `structured`, is fine.

Run at most 4 workers. An arena pair counts as 2. Queue the rest.
