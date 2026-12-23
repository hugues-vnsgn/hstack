# hStack Skills 0.8.0

## What's new

Version 0.8.0 checks more of what an agent says about its own work. A finished run
now leaves records that a script can check, and a change must be opened once before
its review.

The bundle still has 67 skills, 66 of them user-only, the same playbooks and two
agents. The skill text still comes from pstack 0.15.51 (`aa9d1dfe`), which is the
newest version.

- **Records that a script can check (#132).** A run that uses workers or ends in a PR
  keeps `checklist.md` and one `verdict-<n>.md` per review. `check_records.py`
  refuses a step marked done without evidence, and a commit that no passing review
  covers. Small tasks keep the host's own todo list.
- **Open it once before review (#263).** Whoever wrote the code, or the lead of the
  run, starts the changed app or command and reaches the changed screen or path. A
  build or a green test run does not count. `/interrogate` lists a skipped run under
  **Gaps**.
- **List what the fakes leave out (#263).** For each outside service that the tests
  fake, the PR says how the fake differs from the real one, and which differences
  were not tested.
- **Another vendor reviews risky changes (#264).** A change to money, login or
  permissions, saving or deleting data, or sending to people goes to a reviewer
  from another vendor than the builder's. When none can run, the verdict says what
  stopped it.
- **Docs-only PRs need no live run (#264).** Autopilot-full accepts
  `live lane n/a: <reason>` for a PR that changes no behavior. Text that an agent
  follows counts as behavior.
- **Fewer mobile device lanes (#261).** A mobile plan runs one lane for each review
  risk that applies, not a fixed ten for every PR. A docs change runs none.
- **A smaller plugin (#265).** The tests of `statechart` no longer ship. The plugin
  goes from 749 files and 4.2 MB to 307 files and 1.3 MB.

## What to change when you update

- **A run that started on 0.7.0.** It has no `checklist.md` in the new format, so
  `check_records.py` refuses it. Finish the run on 0.7.0, or add the file.
- Nothing else. A `.hstack/models.md` from 0.7.0 works as it is.

## Update

Pin every host to the tag. A host that follows `main` gets changes that no
release has checked. The commands are the ones that installed 0.7.0, with the new
tag. With `v0.8.0` they are unobserved until the tag exists.

### Claude Code

```sh
claude plugin marketplace remove hstack
claude plugin marketplace add hugues-vnsgn/hstack#v0.8.0
claude plugin install hstack@hstack
```

The remove also uninstalls the plugin, so run all three. Skip it on a new
install. Then restart Claude Code and start a new session.

### Google Antigravity

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.8.0/plugin
```

It replaces the installed copy. `agy plugin list` must then show `hstack` at
0.8.0 with `Source: antigravity`. If the source is `claude-code`, run
`agy plugin uninstall hstack` first.

### Codex

```sh
codex plugin marketplace remove hstack
codex plugin marketplace add https://github.com/hugues-vnsgn/hstack.git --ref v0.8.0
codex plugin add hstack@hstack
```

Skip the remove on a new install, and keep the `--ref`.

### Cursor

Cursor loads hStack from the Claude Code install. Update Claude Code, then reload
the Cursor window.

## Validation

Both runs are from 2026-12-22 on macOS. The task was a new delete command in a small
notes app that talks to a server. It deletes data, so the rule for risky changes
applies. The plugin files were those of `a86a7a6`. After the runs, two sentences in
`worker.md` changed, because both reviewers reported that the builder had not opened
the app, although the lead had.

| Host | What ran | What happened |
|---|---|---|
| Claude Code 2.1.354, headless, `auto` mode | The Feature playbook and step 1 of Shipping, with an Opus 5.6 builder | 7 steps done and 2 skipped with a reason. The app was opened before and after the change. Gemini 4 Hydrogen reviewed it through `worker.py`. `check_records.py` passed. Nothing was refused. |
| Claude Code 2.1.354 in an Orca 1.4.316 pane, `auto` mode | The same task | 10 steps done and 2 skipped with a reason. The app was opened before and after the change. Gemini 4 Hydrogen reviewed it in an Orca split. `check_records.py` passed. |

The source checks pass with 2,524 tests on macOS.

## Known gaps

- **Antigravity did not run for this release.** Less than 1% of its Gemini quota was
  left until 2026-12-26.
- Codex, Cursor and Windows did not run for this release either.
- No builder or reviewer has read the new sentences in `worker.md` in a real run.
- No Orca bot chat ran. One line of its section of the Orca page changed.
- The step from another vendor's reviewer down to one from the builder's vendor was
  not seen live. Gemini could still run both times.
- Autopilot-full with a docs-only PR has not run.
- No mobile plan has run with the new lane rule. It was applied by hand to three
  invented PRs.
- `check_records.py` cannot tell whether evidence is true. It checks that the
  evidence exists and that a verdict covers the commit.
- `statechart` fails on native Windows (#164).
- The gaps in the [0.7.0 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.7.0/docs/RELEASE-0.7.0.md#known-gaps)
  carry over.
