# A worker's messages and results in an Orca bot chat

Read [orca-bot.md](orca-bot.md) first.

- **`[Orca: Item N is In progress but nothing is running for it: ...]`** means compare again per [Wait](orca-bot.md#wait), not a finding.
- **A lost worker** arrives as an `escalation` with a stop reason, or shows `exited` or `lost`. Read `liveness`, because `state` can still say `ready`. `live` is no loss. `unverifiable` may still run: send and start nothing, but report it. On `exited`, if the cause has changed, retry once with a send to the same dispatch. Only here do you reuse a worker. After a second loss, start nothing more, set the item to needs-you and report the loss.

## Send and read

- **Send:** `orca orchestration send --to dispatch:<id> --subject <text> --body-file <path>`. A finished or closed worker gets it as a follow-up Task and answers with `worker_done`. For an exited worker, leave out `--item <n>`, or Orca refuses.
- **State:** `orca orchestration worker-show --dispatch <id>` gives `state`, `stage`, `liveness` and `activity`.
- **Output:** `orca orchestration worker-read --dispatch <id> --limit 200` works after a release while the transcript exists. Without `--limit`, only the last part comes.

## Check the work

- Read the evidence report first. If it does not list `worker.md`, the mode file and the host page, report that gap. That list is only a claim.
- Give the work to a second, fresh worker that did not write it, on another vendor's model. Start it with `--base-branch <the builder's branch>`. Take the first `interrogate reviewers` seat whose first alternative that `worker-start` can run is from the other vendor, at that seat's model and effort. If none, take the first seat that names a model, not `inherit-parent`, and can run. Skip Fable and Carbon, which sit only in panels, unless the user named one for this task.
- Record the builder's and the reviewer's vendor in the evidence folder.

## Report

- The evidence folder is the record. An item holds a status and a pointer to that folder, and it proves nothing. Put a worker's result on its item with `orca bot item comment <n> --text-file <path>`, not in chat.
- Ask a blocking question on the item: `orca bot item set <n> --status needs-you --comment <context> --ask <question> --option <label> --recommended <n>`. In chat, only point at the item. The answer comes back as item mail.
- Report as one HTML file, saved in the `ORCA_CHAT_SCRATCH_DIR` folder and shown with `::orca-visual`, as your SOUL says.
