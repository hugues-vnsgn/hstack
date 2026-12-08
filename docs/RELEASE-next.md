# hStack, next release (unreleased)

These notes collect merged changes for the next version. The release that ships
them renames this file to its version and fills in the release checks.

## What's new

Gemini 4 Neon replaces the Codex models as the second vendor in every default
role value. The Codex host stays supported. Only its models left the defaults.

- **Neon runs only through `agy`.** A new page,
  [`plugin/adapters/host-agy.md`](../plugin/adapters/host-agy.md), says how.
  `agy models` detects `gemini-4-neon-<effort>` without sending a prompt.
  `agy -p "$(cat <brief>)" --model gemini-4-neon-<effort> --mode <mode> --output-format json`
  runs a worker from its checkout, with `--mode plan` for read-only roles and
  `--mode accept-edits` for roles that edit. The model id carries the effort, so
  hStack passes no `--effort`. When `agy` is missing, lists no such id, has no
  Gemini quota left or returns any error, the ` or ` rule takes the next
  alternative, so `agy` never fails a run.
- **New defaults.** Code, prose and judgment run on
  `claude-opus-5-5 xhigh or gemini-4-neon xhigh`. Swarm workers and verification
  run on `claude-opus-5-5 high or gemini-4-neon high`. Each panel seats Fable,
  Opus and Neon at `high`, and the cross-judge pool is
  `claude-opus-5-5 high or gemini-4-neon high, gemini-4-neon high or claude-opus-5-5 high`.
  In Claude Code with `agy` installed, the third panel seat and the cross-judge
  now run on a second vendor.
- **Setup.** `setup-hstack` runs `agy models` in step 1 and lists each Neon
  alternative it cannot detect as unverified. It now writes `# defaults: 4`. A
  rerun on a file without that line replaces each `gpt-6-astra` or `gpt-6.1-sol`
  alternative with `gemini-4-neon` at the same effort, once, and names the values
  it replaced. Setup also says which seats spend Gemini quota and how to keep them
  on Claude.
- **Orca bot.** The bot starts a `gemini-4-neon <effort>` role line with
  `--agent antigravity --model gemini-4-neon-<effort>` and no `--effort`. A lead
  bot did this 14 times from 2026-11-30 to 2026-12-02, and each receipt showed
  `agent` `antigravity`, `model` `gemini-4-neon`, `effort` `high` and `mode`
  `structured`. The Orca build was not recorded.
- **Gemini 4 Carbon.** A role value can name `gemini-4-carbon <effort>`, such as
  the second `arena runners` seat. hStack runs it exactly as Neon. It runs only
  through `agy`, with `--model gemini-4-carbon-<effort>` and no `--effort`, and in
  an Orca bot with `--agent antigravity --model gemini-4-carbon-<effort>`.
  `agy` 1.5.25 lists Carbon at `low`, `medium` and `high` and not at `xhigh`, so
  setup writes a Carbon alternative at `high` when its target is `xhigh`. No
  default holds Carbon and it is in no tier. Setup detects it with `agy models` and
  keeps an undetected one as unverified, as it does Neon. The workers adapter's
  model row, arena's runner and judge steps and interrogate's reviewers route it
  like Neon.
- **Gemini 4 Hydrogen.** A role value can name `gemini-4-hydrogen <effort>`.
  hStack runs it exactly as Neon. It runs only through `agy`, with
  `--model gemini-4-hydrogen-<effort>` and no `--effort`, and in an Orca bot with
  `--agent antigravity --model gemini-4-hydrogen-<effort>`. `agy` 1.5.25 lists
  Hydrogen at `low` through `xhigh`, as it does Neon. Setup detects it with
  `agy models` and keeps an undetected one as unverified. The workers adapter's
  model row, arena's runner and judge steps and interrogate's reviewers route it
  like Neon.
- **Orca bot reviewer.** The independent check now runs on another vendor than
  the builder when a seat allows it. The bot takes the first seat on the
  `interrogate reviewers` line whose first alternative `worker-start` can run is
  from the other vendor, Claude against Gemini. With the default line and a
  Claude builder that is the third seat, on Neon. When no seat differs, the bot
  keeps the first seat that names a model, as before. The evidence folder
  records both vendors.

## Upgrade

Run `/hstack:setup-hstack` again to move a `.hstack/models.md` from an earlier
setup to Neon. Until then, hStack asks once per session for that rerun, because
the file lacks `# defaults: 4`. Without a rerun, Claude Code keeps running the Claude alternative
of each role. After the rerun on Codex, a role runs on Neon when `agy` is
installed, else on `inherit-parent`. To keep a Codex model, pick it in setup's
step 3. Later reruns keep it. To keep a Neon seat on Claude, put its Claude
alternative first or delete its Neon alternative.

## Validation

- `agy` 1.5.25 on macOS, 2026-12-06. `agy -p "/model"` resolved each model and
  effort selection without sending a prompt. One prompt on `gemini-4-neon-low`
  returned `status` `SUCCESS`.
- `agy` 1.5.25 on macOS, 2026-12-07. `agy models` listed `gemini-4-carbon-low`,
  `-medium` and `-high` and no Carbon `xhigh`. `agy -p "/model" --model
  gemini-4-carbon-high --output-format json` resolved the model without sending a
  prompt. One prompt on `gemini-4-carbon-low` returned `status` `SUCCESS`.
- `agy` 1.5.25 on macOS, 2026-12-08. `agy models` listed `gemini-4-hydrogen-low`,
  `-medium`, `-high` and `-xhigh`. `agy -p "/model"` with `--model
  gemini-4-hydrogen-high` and with `--model gemini-4-hydrogen-xhigh` each resolved
  the model without sending a prompt. One prompt on `gemini-4-hydrogen-low`
  returned `status` `SUCCESS` and moved the Gemini Models five-hour line from 100%
  to 99% and its weekly line from 83% to 82%.
- A lead bot's transcripts, 2026-11-30 to 2026-12-02, Orca build not recorded.
  14 `worker-start` calls with `--agent antigravity --model gemini-4-neon-high`
  and no `--effort`. Each receipt showed `agent` `antigravity`, `model`
  `gemini-4-neon`, `effort` `high`, `mode` `structured` and a
  `structworker_<uuid>` terminal. The workers were fresh reviewers, and a
  verdict from 2026-12-01 listed `worker.md`, the mode file, the hosts index and
  `orca.md` as read before the task.
- The README's five source commands pass at the pull request head.

## Known gaps

Unobserved: a full worker run through `agy`, how `--mode plan` and
`--mode accept-edits` treat file edits and shell commands in print mode, the
result of a quota error, `agy`'s own agent tool when hStack runs
inside `agy`, a bot run that applies the cross-vendor reviewer pick, an Orca
start of Carbon or Hydrogen, what `agy` does with `gemini-4-carbon-xhigh`,
whether Carbon draws on the Gemini Models quota lines, and `agy` from Codex or
Cursor.
