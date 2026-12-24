# In a group room of an Orca bot

Read [orca-bot.md](orca-bot.md) first.

- **Skills:** a slash command does not expand in a group. It arrives as plain words. When the owner names a bundled skill, read `<plugin>/skills/<name>/SKILL.md` in full.
- **Team list:** it belongs in the lead's SOUL, not in memory. The owner corrects it when a bot is renamed, because a send to the old name fails.

  ```markdown
  ## Team
  - Reviewer: `bot:<name>`
  - Checker: `bot:<name>`
  ```

  Ask a member with `orca orchestration send --to "bot:<name>" --type question --subject <text> --body-file <path>`, and its answer comes back to you. Its answer is a second opinion. A change still goes to a worker, and the independent check to a second, fresh worker.

If a SOUL lacks its text, give the owner the text to add.
