# hStack Skills 0.10.0

## What's new

Version 0.10.0 adds omp (Oh My Pi) as a host. An omp session can lead an hStack run, and
any host except an Orca bot chat can send one job to a model that runs in omp.

The bundle still has 67 skills, 66 of them user-only, the same playbooks and two
agents. The skill text still comes from pstack 0.15.51 (`aa9d1dfe`), which is the
newest version.

- **omp leads a run (#375).** Type `/skill:hugues-mode` and the task. Claude workers run
  through the `claude` CLI and Gemini workers through `agy`, so your own logins pay for
  them. hStack never buys a Claude or Gemini model through omp's provider.
- **No Claude or Gemini login in omp (#375).** Workers then run on your omp session's
  model, and hStack holds the final review. That model never approves its own code.
- **One job on another vendor's model (#376).** Name a model as `<provider>/<model-id>`
  in `.hstack/models.md`, such as a DeepSeek model, and that role runs through omp. No
  default names one. Your provider bills each token, and `max_cost_usd` caps a job at $1
  unless you change it.
- **Writes outside the folder (#376).** omp does not stop an `edit` job from writing
  outside its folder. When it does so with omp's file tools, `worker.py` ends the job
  `failed`, or `timeout` past the deadline, and names the paths. It does not see a write
  by a shell command that you allowed.
- **Setup knows omp (#375, #376).** `/setup-hstack` keeps every role's models in omp and
  shows which CLI starts each. It lists omp's models only when you ask for one.
- **Claude `edit` jobs can read outside their folder (#375).** Such a job from
  `worker.py` was refused when it opened hStack's own `worker.md`. It may now read and
  search files anywhere, as a `read` job already could. This applies to every host that
  starts Claude through `worker.py`.
- **SQLite table rebuilds keep their child rows (#374).** An agent that followed the old
  steps could turn foreign keys off inside the transaction, where SQLite ignores it.
  Dropping the old table then deleted the rows that point to it through
  `ON DELETE CASCADE`, and SQLite's own check reported no error. The new steps turn
  foreign keys off first. They also keep the indexes, and every view and trigger that is
  not temporary. If an agent rebuilt a SQLite table with an earlier version, compare its
  child tables with a backup.
- **Full support means a live run.** From this release on, every skills release runs live
  in Claude Code, Antigravity, Orca and omp before it is published.

## What to change when you update

- **Nothing** in `.hstack/models.md`. Its format did not change, and a file from 0.9.0
  works as it is.
- **A run that started on 0.9.0.** Finish it on 0.9.0.

## Update

Pin every host to the tag. A host that follows `main` gets changes that no release has
checked. The commands for Claude Code, Codex and Antigravity are the ones that installed
0.9.0, with the new tag. With `v0.10.0` they are unobserved until the tag exists.

### Claude Code

```sh
claude plugin marketplace remove hstack
claude plugin marketplace add hugues-vnsgn/hstack#v0.10.0
claude plugin install hstack@hstack
```

The remove also uninstalls the plugin, so run all three. On a new install, skip the
remove. Then restart Claude Code and start a new session.

### Google Antigravity

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.10.0/plugin
```

It replaces the installed copy. `agy plugin list` must then show `hstack` at 0.10.0 with
`Source: antigravity`. If the source is `claude-code`, run
`agy plugin uninstall hstack` first.

### omp

omp cannot pin a marketplace to a tag, so clone the tag and add the clone:

```sh
git clone --depth 1 --branch v0.10.0 https://github.com/hugues-vnsgn/hstack.git "/absolute/path/to/clone"
omp plugin marketplace add "/absolute/path/to/clone" && omp plugin install hstack@hstack
```

Keep the `&&`. Without the marketplace, omp looks for the npm package `hstack`, which
belongs to someone else.

### Codex

```sh
codex plugin marketplace remove hstack
codex plugin marketplace add https://github.com/hugues-vnsgn/hstack.git --ref v0.10.0
codex plugin add hstack@hstack
```

On a new install, skip the remove. Keep the `--ref`.

### Cursor

Cursor loads hStack from the Claude Code install. Update Claude Code, then reload the
Cursor window.

## Validation

### Checked before release

All runs are from 2026-12-27 on macOS, with Claude Code 2.1.358, Orca 1.4.324, `agy`
1.6.4 and omp 19.8.14. The plugin files were those of this release, loaded from a folder
and not installed. After the runs, only the help text of `worker.py` and the SQLite page
changed, and none of the runs used that page. The task was the one from 0.9.0, a new delete command in a small notes app that talks to a
server. It deletes data, so the rule for risky changes applies.
After each run, the finished command was tried by hand against the server, also with the
server down, and it worked. `check_records.py --playbook` passed for each.

| Host | What ran | What happened |
|---|---|---|
| Claude Code, headless, `auto` mode | The Feature playbook and step 1 of Shipping | 11 steps done and 1 skipped with a reason. Opus 5.6 built it and Gemini 4 Hydrogen reviewed it through `worker.py`. Nothing was refused. $2.30. |
| Claude Code in an Orca pane, `auto` mode | The same task | 10 steps done and 3 skipped with a reason. The start hook gave the session the whole page for panes. Opus 5.6 built it, and Gemini 4 Hydrogen reviewed it in a split. $2.28. |
| omp in an Orca pane, one-shot, DeepSeek V4.1 Flash | The same task | 7 steps done and 2 skipped with a reason. The session wrote the code itself instead of giving it to a worker. Opus 5.6 failed the first version for a real defect, a note that the server did not hold could not be deleted. The session fixed it, and a fresh Opus 5.6 passed it. Both review jobs ended `denied`, because each tried something that it was not allowed to do, but both gave a full answer. $0.11 on the gateway, without the Claude reviews. |
| Antigravity in an Orca pane, `auto` mode, Gemini 4 Neon | The same task | 7 steps done and 1 skipped with a reason. A Gemini 4 Neon subagent built it, and Opus 5.6 reviewed it through `worker.py` in a split that closed itself. Nothing was refused to the reviewer. |

The SQLite steps ran on 2026-12-28 in scratch databases with SQLite 3.54.1. The old
reading lost both child rows of two, with 0 errors from the check. The new steps kept
both, with every index, view and trigger, and did not reuse deleted ids. No agent has
followed the new page in a live session.

The source checks pass with 3,779 tests on macOS.

### Seen while the changes were built

These runs used the text of one change at a time, not the release. All are from
2026-12-27 on macOS with omp 19.8.14 and DeepSeek V4.1 Flash.

| Where | What ran | What happened |
|---|---|---|
| omp in an Orca pane | One bug fix (#375) | A failing test, a fix and a review. Gemini 4 Neon built it and Opus 5.6 reviewed it, both in an Orca split. The session cost about $0.11. The first Claude builder was refused, which led to the change for `edit` jobs above. |
| omp in an Orca pane | Two changes at once (#375) | Two Opus 5.6 builders worked at the same time, each in its own worktree. The reviews failed one change twice for real defects, and the third passed. The session cost about $0.16. |
| omp, with stand-ins for `claude` and `agy` that said they were logged out | One bug fix (#375) | DeepSeek built it. The session held the final review and said so. |
| omp | One setup run (#375) | Every role kept its Claude and Gemini models. |
| Claude Code in an Orca pane | One DeepSeek job through omp (#376) | A failing test, a fix and a commit in 26 seconds, for about $0.003. |
| `worker.py` in a shell | 40 omp jobs (#376) | They covered access, allow rules, refused tools, the cost and time limits, and stops, for $0.08 together. |

## Known gaps

- **The installed release:** no session has used an installed 0.10.0.
- **omp as a worker:** not started from Codex or Antigravity, and not run on Windows.
  hStack has not tried whether an omp job keeps out your omp memory, your own extensions
  or your own `AGENTS.md`.
- **omp as the lead:** nobody has typed a setup interview into its screen, led an Orca bot
  chat with it, or updated an installed copy.
- **Logged-out CLIs in omp:** seen only with the stand-ins above, not with a real `claude`
  or `agy` that was logged out.
- **Small changes in omp:** in the run above, the session's own model wrote the code. The
  rule for a small change asks for one writer and does not say that it must be a worker.
- **Same vendor twice:** setup compares omp models by name. It counts OpenAI's `gpt` and
  `o` models as two vendors, so it gives no warning when one reviews the other.
- **Codex and Cursor:** no run with the new text.
- **SQLite rebuilds, a dropped column:** SQLite recreates a view or trigger that names the
  column without an error, and it fails when used. Test each one after such a rebuild.
- **SQLite rebuilds, temporary objects:** the new steps do not save them. A temporary
  trigger on the table is lost without an error, and a temporary view on it stops the
  rebuild at the rename. Drop such views first, and create both again afterwards.
- `check_records.py` cannot tell whether evidence is true.
- The other gaps in the [0.9.0 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.9.0/docs/RELEASE-0.9.0.md#known-gaps)
  carry over, except one: Antigravity has now led a playbook run.
