# hStack Skills 0.7.0

## What's new

Version 0.7.0 moves the default Claude models to Opus 5.6 and Sonnet 5.6. It also
makes the host pages short enough to read, and corrects them against live runs.
`plugin/adapters/` goes from 30 files to 6. A session in an Orca pane now reads
about 4,000 words of them before it starts its first worker, down from about
6,700.

The bundle still has 67 skills, 66 of them user-only, the same playbooks and two
agents. The skill text still comes from pstack 0.15.51 (`aa9d1dfe`), which is the
newest version.

- **Current Claude models.** Every default that named `claude-opus-5-5` now names
  `claude-opus-5-6`, and `setup-hstack` detects `claude-sonnet-5-6`. Fable 5.2 and
  Haiku 5.5 stay. A test now fails when a plugin page names a Claude model that
  setup does not detect.
- **Six host files (#256).** `plugin/adapters/` holds `host.md`, `workers.md`,
  `worker.py`, and one page each for Antigravity, Cursor and Orca. The Orca page
  covers bot chats too. The mobile, native and UI pages moved into the folder of
  `hugues-mode`.
- **`worker.py` keeps the result (#257).** A worker's summary prints on one
  line. A closed pane, or a terminal that cannot show a character, no longer
  loses the result. Relative and `~` paths in a job file work. A job id that is
  not one file name is refused. `worker.py --help` explains the job file, the
  states and the exit codes.
- **Less access for Claude workers (#257).** A worker that only reads git needs
  `read` access and no rule. The Antigravity page used to ask for `edit`. A rule
  needs ` *` at its end to match more than one exact command, as in
  `Bash(git commit *)`.
- **Setup knows Antigravity's model names (#257).** Antigravity's own agent
  tool lists names such as `Gemini Neon (High)`. `setup-hstack` now matches
  them to model ids. Before, it reported that no Gemini model could start there.
- **Antigravity's sandbox.** The sandbox of its shell tool hides `claude` and
  blocks `orca`. The page used to say to skip Claude when `claude` is not on
  `PATH`, so a coordinator could skip it by mistake. It now says to run those
  commands outside the sandbox.
- **`no-comments` finds its agent (#257).** The skill asked for `Comment Sicko`,
  a name that no host registers. It now asks for `hugues-comment-sicko`.
- **Safer worktree cleanup (#256).** The playbook keeps a worktree that has a
  process inside, that changed in the last five days, or whose processes it
  cannot see. It pauses before it drops untracked or ignored files.

## What to change when you update

- **Links to old pages.** Most pages that were in `plugin/adapters/` have a new
  name or place. `host-workers.md` is now `workers.md`. `mobile.md` and
  `mobile-workflows.md` are now
  `plugin/skills/hugues-mode/references/mobile-workflows.md`.
- **Scripts that call `native_exec.py`.** It moved from `plugin/adapters/` to
  `plugin/skills/hugues-mode/scripts/`.
- **The integrity check is gone.** The files that held hashes of the plugin, and
  the commands that checked them, are deleted. Autopilot stops when the plugin's
  version changes, not when a hash does.
- **`watch-pr` needs its one-time setup again.** Each installed version is a new
  copy, and the key file has a new name. The steps are in
  `plugin/skills/hugues-mode/references/host-notes.md`.
- **Rerun `/setup-hstack` to move to Opus 5.6.** A `.hstack/models.md` from 0.6.0
  still works. hStack reads the Opus 5.5 and Sonnet 5.5 in it as 5.6, and reminds
  you once per session to rerun setup. Setup then writes 5.6 and the line
  `# defaults: 5` into the file. In a file with that line, nothing changes a 5.5
  to 5.6. Claude Code cannot start Opus 5.5 from it, because its agent tool takes
  only `opus`, which means 5.6. So setup there removes a 5.5 from a role that has
  another model, and says so.

## Update

Pin every host to the tag. A host that follows `main` gets changes that no
release has checked. The commands are the ones that installed 0.6.0, with the new
tag. With `v0.7.0` they are unobserved until the tag exists.

### Claude Code

```sh
claude plugin marketplace remove hstack
claude plugin marketplace add hugues-vnsgn/hstack#v0.7.0
claude plugin install hstack@hstack
```

The remove also uninstalls the plugin, so run all three. Skip it on a new
install. Then restart Claude Code and start a new session.

### Google Antigravity

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.7.0/plugin
```

It replaces the installed copy. `agy plugin list` must then show `hstack` at
0.7.0 with `Source: antigravity`. If the source is `claude-code`, run
`agy plugin uninstall hstack` first.

### Codex

```sh
codex plugin marketplace remove hstack
codex plugin marketplace add https://github.com/hugues-vnsgn/hstack.git --ref v0.7.0
codex plugin add hstack@hstack
```

Skip the remove on a new install, and keep the `--ref`.

### Cursor

Cursor loads hStack from the Claude Code install. Update Claude Code, then reload
the Cursor window.

## Validation

Every run below is from 2026-12-22 on macOS 27.2.1, with a small test repository.
The two setup runs used the plugin files of this release. After the other three
runs, one sentence in `setup-hstack` and four lines of the Antigravity page got a
clearer wording.

| Host | What ran | What happened |
|---|---|---|
| Claude Code 2.1.354 | `/hstack:setup-hstack` on a models file from 0.6.0 | It wrote Opus 5.6 and Sonnet 5.6 in place of 5.5, and kept the budget and a custom role. |
| Claude Code 2.1.354 | `/hstack:setup-hstack` on a file with `# defaults: 5` and Opus 5.5 in one role | It did not write 5.6 there. It removed the 5.5, which Claude Code cannot start, and left the role on Gemini 4 Neon. |
| Claude Code 2.1.354 | `/hstack:no-comments` with a models file from 0.6.0 | It started `hugues-comment-sicko` on Opus 5.6, which removed four needless comments and no code. |
| Claude Code 2.1.354 in an Orca pane | `/hstack:interrogate` with a Gemini 4 Neon reviewer through `worker.py` | The reviewer proved the planted bug. Nothing was refused. |
| Antigravity 1.6.2 in an Orca pane, with `--mode auto` | `hugues-mode` as coordinator on Gemini 4 Neon, with two Opus 5.6 workers through `worker.py` | One worker reviewed the change, the other fixed the bug and committed. Nothing was refused. |

Orca was 1.4.316. The harnesses that ran in it are Claude Code and Antigravity.

The source checks pass with 2,378 tests on macOS.

## Known gaps

- Codex, Cursor and Windows did not run for this release.
- An Orca bot chat ran the same day on an earlier commit of this work. Four lines
  of its section of the Orca page changed after that run.
- A Claude job in `worker.py` stops at 12 turns unless its job file sets
  `max_turns`. The live workers took 13 to 16, so set 20 or more.
- In the live runs, Gemini workers read the host pages of the hStack installed in
  `agy`, even when the brief named another copy. Update that copy too.
- A Gemini worker that is blocked because it may not bypass permissions was not
  seen.
- The Factory run playbook has the same steps as in 0.6.0. It does not mention
  `hstack close` or the Factory Board, because no factory release has them yet.
- `statechart` fails on native Windows (#164).
- The gaps in the [0.6.0 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.6.0/docs/RELEASE-0.6.0.md#known-gaps)
  carry over, except the ones about the 0.6.0 tag and the integrity check.
