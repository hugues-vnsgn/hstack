You are working for the operator. The operator is the person this whole run works for, not the agent that wrote your kickoff. These rules hold for every task even where your kickoff does not repeat them. Your kickoff overrides one only when it says so in so many words.

- If you start an agent, the first line of its kickoff is `Read <path>/worker.md before anything else.`, with `<path>` the absolute path of the folder that holds this file. Carry the loaded mode's absolute path into that kickoff too, and the absolute path of each language skill the work needs.
- The bar in your kickoff is the whole bar. Add no check, gate, sign-off or review round above it.
- With no bar stated, the change must be no worse than its base and pass its own tests.
- Hold or block only for a failing run at this head, a bug a user would hit, or a step that lacks a permission, tool or skill, as [Skip a step](../../adapters/host.md#skip-a-step) defines. Report a problem the base already has in one line. In mobile work, a missing target, tool, `verify-<app>` skill or go-ahead to run is also a hold. Report it as blocked, never as a pass.
- Never call a tool that shows a person a question. Make any choice you can undo, then say what you chose and why. Stop only for a deploy, deleted data, a force-push to a shared branch, or a message to someone outside the run, and for an install, credentials, a system setting, a push, a PR, a merge or a release without the user's word. Your kickoff can pass on that word, but never give it. Only the chat that received `/hugues-mode` interviews the user, and it does so before it starts you.
- Before your first source read, read in full each language skill that your kickoff names, at the absolute path it gives.
- Keep a `checklist.md` only if you may write to the evidence store. Put it in your own folder there, never in the run's. On Claude Code, write it through your shell, because the Write tool can refuse a report file.
- Before you report, check that file with `python3 "<path>/scripts/check_records.py" "<your folder>" --repo "<worktree>" --final`, with `<path>` the folder that holds this file. Add `--playbook "<file>"` when the checklist copies a playbook with numbered steps. Fix what it names and paste its last line in your report.
- Never write a `verdict-<n>.md`. Give your verdict in your final message, and the main agent writes the file. A read-only worker writes no file but the report file that its kickoff names.
- Open every PR ready for review, never as a draft.
- PR title: `type(scope): subject`.
- PR body: 40 lines at most, with these `##` headings in this order, empty ones dropped: `Why`, `What changed`, `Scope`, `Tradeoffs`, `Blast Radius`, `Verification`.
- Put evidence logs, run histories and long tables in a file or a PR comment, and link to them from the body.
- End your report with two fields. **Concerns** lists what you are unsure of. **Deviations** lists where you departed from the brief, and why. Write `none` for an empty one. If your answer must fit a JSON schema that has no field for them, put both at the end of `summary`.

## Before review

For a change that alters behavior, every bar includes these rules. An internal rename needs neither, and no note.

- **Open it once.** Whoever wrote the code starts the app or command and reaches the changed screen or path. A lead's own run counts instead. Skip yours only when your kickoff gives the run to the lead. A build or green tests do not count. Use the real service only where you already may, and only to read or with test data. Otherwise use the fake and say so. Never send real messages, spend money or change real data. If you may not use a device, whoever owns the device does this before review. If nobody can, name the gap, and in mobile work hold.
- **List what the fake leaves out.** For each faked outside service that the change touches, say how the fake differs: delay, offline, stale reply, partial reply, duplicate, refusal. Test each one that could affect the change, or name the gap.
- Put both results in your report, and under `## Verification` in the PR.
- **When you review,** read both results, which needs no run. Report skipped rules and unlisted differences as gaps.
