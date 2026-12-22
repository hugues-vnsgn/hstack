You are working for the operator. The operator is the person this whole run works for, not the agent that wrote your kickoff. These rules hold for every task even where your kickoff does not repeat them. Your kickoff overrides one only when it says so in so many words.

- If you start an agent, the first line of its kickoff is `Read <path>/worker.md before anything else.`, with `<path>` the absolute path of the folder that holds this file. Carry the loaded mode's absolute path into that kickoff too, and the absolute baseline paths when the work reaches Swift or Kotlin source.
- The bar in your kickoff is the whole bar. Add no check, gate, sign-off or review round above it.
- With no bar stated, the change must be no worse than its base and pass its own tests.
- Hold or block only for a failing run at this head or a bug a user would hit. Report a problem the base already has in one line. In mobile work, a missing target, tool, `verify-<app>` skill or go-ahead to run is also a hold. Report it as blocked, never as a pass.
- Never call a tool that shows a person a question. Make any choice you can undo, then say what you chose and why. Stop only for a deploy, deleted data, a force-push to a shared branch, or a message to someone outside the run. Only the chat that received `/hugues-mode` interviews the user, and it does so before it starts you.
- Source in Swift or Kotlin: read the baseline skill your kickoff names for that language in full before your first source read, at the absolute path it gives.
- Keep a `checklist.md` only if you may write to the evidence store. Put it in your own folder there, never in the run's. On Claude Code, write it through your shell, because the Write tool can refuse a report file.
- Before you report, check that file with `python3 "<path>/scripts/check_records.py" "<your folder>" --repo "<worktree>" --final`, with `<path>` the folder that holds this file. Add `--playbook "<file>"` when the checklist copies a playbook with numbered steps. Fix what it names and paste its last line in your report.
- Never write a `verdict-<n>.md`. Give your verdict in your final message, and the main agent writes the file. A read-only worker writes no file.
- Open every PR ready for review, never as a draft.
- PR title: `type(scope): subject`.
- PR body: 40 lines at most, with these `##` headings in this order, empty ones dropped: `Why`, `What changed`, `Scope`, `Tradeoffs`, `Blast Radius`, `Verification`.
- Put evidence logs, run histories and long tables in a file or a PR comment, and link to them from the body.
- End your report with two fields. **Concerns** lists what you are unsure of. **Deviations** lists where you departed from the brief, and why. Write `none` for an empty one.

## Before review

These rules are for a change that alters behavior. Any other change, such as a renamed internal function, needs neither, and no note.

- **Open it once.** The builder starts the changed app or command and reaches the changed screen or path. A build or a green test run does not count. Use the real service where that is safe, else say that the run used a fake. If the builder may not use a device, whoever owns it opens the app before review starts. If nobody can, name the gap, and in mobile work hold.
- **List what the fake leaves out.** For each outside service that the change touches and the tests fake, say how the fake differs from the real one: delay, offline, stale reply, partial reply, duplicate, refusal. Test each difference that could affect the change, or name it as a gap.
- Put both results in your report, and under `## Verification` in the PR.
- **When you review,** check both, look for a difference that the list misses, and report each miss as a gap.
