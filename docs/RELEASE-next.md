# hStack, next release (unreleased)

These notes collect merged changes for the next version. The release that ships
them renames this file to its version and fills in the release checks.

## What's new

Gemini 4 Neon replaces the Codex models as the second vendor in every default
role value. The Codex host stays supported. Only its models left the defaults.

- **Neon runs only through `agy`.** A new page,
  [`plugin/adapters/host-agy.md`](../plugin/adapters/host-agy.md), says how.
  `agy models` detects `gemini-4-neon-<effort>` without sending a prompt.
  `agy -p "$(cat <brief>)" --model gemini-4-neon-<effort> --output-format json`
  runs a worker from its checkout. The model id carries the effort, so hStack
  passes no `--effort`. When `agy` is missing or does not list the id, the
  ` or ` rule takes the next alternative, so a missing `agy` never fails a run.
- **New defaults.** Code, prose and judgment run on
  `claude-opus-5-5 xhigh or gemini-4-neon xhigh`. Swarm workers and verification
  run on `claude-opus-5-5 high or gemini-4-neon high`. Each panel seats Fable,
  Opus and Neon at `high`, and the cross-judge pool is
  `claude-opus-5-5 high or gemini-4-neon high, gemini-4-neon high or claude-opus-5-5 high`.
  In Claude Code with `agy` installed, the third panel seat and the cross-judge
  now run on a second vendor.
- **Setup.** `setup-hstack` runs `agy models` in step 1 and lists each Neon
  alternative it cannot detect as unverified. A rerun replaces each old
  `gpt-6-astra` or `gpt-6.1-sol` alternative with `gemini-4-neon` at the same
  effort and names the values it replaced.
- **Orca bot.** The bot starts a `gemini-4-neon <effort>` role line with
  `--agent antigravity --model gemini-4-neon-<effort>` and no `--effort`.

## Upgrade

Run `/hstack:setup-hstack` again to move a `.hstack/models.md` from an earlier
setup to Neon. Without a rerun, Claude Code keeps running the Claude alternative
of each role. After the rerun on Codex, a role runs on Neon when `agy` is
installed, else on `inherit-parent`. To keep a Codex model, pick it in setup's
step 3.

## Validation

- `agy` 1.5.25 on macOS, 2026-12-06. `agy -p "/model"` resolved each model and
  effort selection without sending a prompt. One prompt on `gemini-4-neon-low`
  returned `status` `SUCCESS`.
- The README's five source commands pass at the pull request head.

## Known gaps

Unobserved: a full worker run through `agy`, file edits and shell commands in
print mode without a permission flag, `agy`'s own agent tool when hStack runs
inside `agy`, the Orca bot's `antigravity` start, and `agy` from Codex or Cursor.
