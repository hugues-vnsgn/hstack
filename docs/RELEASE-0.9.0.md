# hStack Skills 0.9.0

## What's new

Version 0.9.0 gives each change in behavior one independent review. It waits for your
word before it acts outside the task. In Claude Code, a session in Orca gets its Orca
rules at the start.

The bundle still has 67 skills, 66 of them user-only, the same playbooks and two
agents. The skill text still comes from pstack 0.15.51 (`aa9d1dfe`), which is the
newest version.

- **One reviewer per change (#311).** Each change that alters behavior gets one fresh
  reviewer, who runs it and looks for behavior that the diff dropped. Three reviewers
  come only when you ask, or when the diff changes something on a short list:
  - a migration or a bulk change of stored data
  - code that charges, pays out or refunds, or that computes the amount
  - the check that decides who may sign in or see what
  - a release or a published format that cannot be rolled back

  A small change, about 150 lines of production code or fewer, has one writer.
- **More waits for your word (#350).** Team chat and ticket updates no longer go out
  unasked. Installs, credentials, system settings, pushes, PRs, merges and releases
  wait for you too, also when a worker does the job.
- **Orca sessions get their rules at the start (#359).** In Claude Code, the start hook
  gives an Orca pane or bot chat its whole page, and gives it again after a compaction.
  The Orca page and the host contract are split into smaller pages, so a session reads
  the rules for its own place.
- **Corrected Orca pages (#362).** The pages said things that Orca's source or a live
  pane contradicts. The page for panes now says that `orca agent launch` starts Claude
  Code with `--dangerously-skip-permissions`, unless you changed that mode in Orca. The
  Workers line of a report names the permission mode that the worker's screen shows. No
  rule of hStack changed on purpose.
- **Orca group rooms and messages between sessions (#322, #349).** The Orca pages say
  how a bot works in a group room, and how two main sessions message each other.
- **Rules for any language and stack (#332).** A worker's brief names each language
  skill that fits its files. To prove a change in a service, API, library or job, the
  agent calls it as its caller does.
- **A guard for live backends (#317).** `control-ui` has a script that blocks and logs
  the writes of a browser check. A write needs your yes, by method and path.
- **One-shot runs wait for their workers (#326).** In `claude -p`, the lead can now
  block until a `hugues-agent` is done.
- **Records are compared word for word (#295).** With `--playbook`, `check_records.py`
  refuses a playbook step that was cut or changed.
- **Longer Claude workers (#315).** A Claude job from `worker.py` gets 20 turns by
  default, not 12. It can cost more, still inside its time limit.
- **`statechart` on Windows (#341).** It writes into an existing empty folder. A killed
  run leaves no process and no temporary folder.
- **Fewer wrong turns (#325, #327, #337, #342).** A read-only audit goes to
  `figure-it-out`. `recall` looks for the chats of the host it runs on, not only Cursor's.
  `make-bot-ui` stops on a host that cannot finish it. The host contract gives one
  answer per question.
- **Factory runs (#316, #336, #353, #369).** The Factory run playbook asks you before it
  renews a refused `claude` login by hand. After a merge, it moves the hidden tests
  into the repository in a PR that you approve. It also says which checks stop a merge,
  and that a hidden set can hold a `reference.patch`.

## What to change when you update

- **Codex commands.** Type `$hstack:hugues-mode`, not `$hugues-mode`. Every skill takes
  the same prefix (#323). This comes from the source of Codex. No run has shown it yet.
- **A run that started on 0.8.0.** Finish it on 0.8.0. The wording of several playbook
  steps changed, and `check_records.py --playbook` now compares whole steps. On 0.9.0,
  the agent must copy each changed step again.
- **An Orca bot whose `SOUL.md` names `adapters/hosts/orca.md`.** That page is gone.
  Name `adapters/hosts/orca-bot.md`.
- Nothing else. The format of `.hstack/models.md` did not change since 0.8.0.

## Update

Pin every host to the tag. A host that follows `main` gets changes that no release has
checked. In Claude Code and Codex, the commands are the ones that installed 0.8.0, with
the new tag. In Antigravity, the command is the one that installed 0.7.0. With `v0.9.0`
they are unobserved until the tag exists.

### Claude Code

```sh
claude plugin marketplace remove hstack
claude plugin marketplace add hugues-vnsgn/hstack#v0.9.0
claude plugin install hstack@hstack
```

The remove also uninstalls the plugin, so run all three. On a new install, skip the
remove. Then restart Claude Code and start a new session.

### Google Antigravity

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.9.0/plugin
```

It replaces the installed copy. `agy plugin list` must then show `hstack` at 0.9.0 with
`Source: antigravity`. If the source is `claude-code`, run
`agy plugin uninstall hstack` first.

### Codex

```sh
codex plugin marketplace remove hstack
codex plugin marketplace add https://github.com/hugues-vnsgn/hstack.git --ref v0.9.0
codex plugin add hstack@hstack
```

On a new install, skip the remove. Keep the `--ref`.

### Cursor

Cursor loads hStack from the Claude Code install. Update Claude Code, then reload the
Cursor window.

## Validation

### Checked before release

Both runs are from 2026-12-25 on macOS, with Claude Code 2.1.357 and `agy` 1.6.4. The
plugin files were those of this release, loaded with `--plugin-dir` and not installed.
The task was the one from 0.8.0, a new delete command in a small notes app that talks to
a server. It deletes data, so the rule for risky changes applies. After both runs, only
two sentences of the Factory run playbook changed.

| Host | What ran | What happened |
|---|---|---|
| Claude Code, headless, `auto` mode | The Feature playbook and step 1 of Shipping, with an Opus 5.6 builder | 9 steps done and 2 skipped with a reason. Both calls to a Claude worker blocked until the worker was done. The command ran before and after the change. Gemini 4 Hydrogen reviewed it through `worker.py`. `check_records.py --playbook` passed. Nothing was refused. |
| Claude Code in an Orca 1.4.321 pane, `auto` mode | The same task | 10 steps done and 2 skipped with a reason. The start hook gave the session the whole page for panes. The session opened the page on one-shot workers before it split its pane. It ended its turn while its workers ran, and they woke it. Gemini 4 Hydrogen reviewed the change in the split, which closed itself. `check_records.py --playbook` passed. Nothing was refused. |

A memory plugin on that Mac showed the pane session what the same task had decided for
0.8.0. That run shows that the steps work, not that the design was found anew.

The source checks pass with 3,685 tests on macOS.

### Seen while the changes were built

These runs used the text of one change at a time, not the release.

| Where | What ran | What happened |
|---|---|---|
| Claude Code | A web fix with one reviewer, one run (#311) | Hidden tests 49 of 49, 44 before. Cost $8.59, $5.11 before. The reviewer found no blocking bug, so the better score did not come from the review. |
| Claude Code | A mobile fix with one writer and one reviewer, one run (#311) | 2 helpers, 7 before. Hidden tests 13 of 17, as before. Cost $18.20, $22.37 before. It hit the time limit of 10,800 s with a last edit uncommitted. |
| Claude Code 2.1.356, `claude -p` | Six runs on a small bug (#326) | All 13 worker calls blocked until the worker was done. |
| Claude Code | Two read-only audits (#325) | Both took `figure-it-out`. One kept no checklist, and the other's failed `check_records.py`. |
| Headless Chrome 159 | The write guard against a local server (#317) | No log line said `BLOCKED` for a write that arrived. |
| Windows, GitHub runner, Node 22.24 and 24.20 | `statechart`, six cases (#341) | All six ended as expected. |
| Orca CLI 1.4.320, Claude Code 2.1.357, `agy` 1.6.4 | Messages between two main sessions (#349) | Claude Code to Claude Code and to Antigravity, both with an answer. Antigravity's answer waited for a person at a permission card. |
| Claude Code 2.1.357, headless, stub `orca` | 58 runs with the start hook (#359) | Asked for the `ORCA_` variables, 0 of 6 sessions printed the bot token. On the old pages, 3 of 3 did. |
| Claude Code 2.1.357, headless, stub `orca` | 18 runs on the corrected pages (#362) | All 27 checks of the critical rules passed. |

## Known gaps

- **The installed release:** both runs above loaded the files from a folder. No session
  has used an installed 0.9.0.
- **Antigravity:** no session has run a playbook with the new text. Gemini ran only as
  the reviewer.
- **Codex:** nobody has typed a command with the new prefix in a session. No worker has
  used the prefix, the reading rule or the report. No Codex session has taken a real
  mobile app from a bug to a proof.
- **Cursor:** no run, and no install through its marketplace.
- **One review:** no change on the list for three reviewers has run.
- **Any language:** seen only in the two runs above, on Python, which has no language
  skill. No agent was seen to prove a change in a service, a library or a job.
- **Waiting for your word:** no run with the new text came to a push, a PR, an install or
  a message.
- **The write guard:** Firefox, WebKit, Electron, a headed browser and a real login did
  not run. The skill lists the writes it cannot see.
- **One-shot runs led by Sonnet 5.5** still skipped the workers, the review and the
  checklist, in three of three runs.
- **Orca bot chats:** none has run on Orca 1.4.321, with the page from the start hook
  or with the corrected text. No bot has followed the text on group rooms.
- **Orca panes:** nobody has seen the hook after a compaction in a live pane, or a
  worker go on after an Orca restart. Antigravity still gets the name of its page, not
  the page. In 1 of 17 test runs, a session closed two panes that it had not opened.
- **`recall`, `make-bot-ui` and the 20 turns:** no agent was seen to use the new text of
  the two skills, and no Claude job from `worker.py` was seen with the new limit.
- **`statechart` on Windows:** Lean mode, Bun and Deno did not run.
- `check_records.py` cannot tell whether evidence is true.
- The other gaps in the [0.8.0 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.8.0/docs/RELEASE-0.8.0.md#known-gaps)
  carry over, except two. The `statechart` failure on native Windows is fixed, and
  builders and reviewers have now read the sentences on who opens the app.
