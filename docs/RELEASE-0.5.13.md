# hStack 0.5.13

## What's new

Version 0.5.13 replaces the Codex models with Gemini 4 as the second model
vendor, fixes a SwiftPM false pass that stayed open under an explicit interop
mode of `none`, and brings the user guide up to date with 0.5.12. Each model
tier has its own Gemini model: Neon for Primary, Hydrogen for Light and Carbon
for the Fable seat. All three run only through Google's Antigravity CLI, `agy`.
Codex stays a supported host. Only its models left the defaults. The pin stays
at upstream 0.15.48 (`9e278fe4`) with 554 ledger rows. The 64 skills, the 22
generic playbooks, the four mobile playbooks and the two agents are unchanged in
number.

- **Neon runs only through `agy` (#187).** A new page,
  [`plugin/adapters/host-agy.md`](../plugin/adapters/hosts/antigravity.md#call-gemini-through-agy), says how.
  `agy models` detects `gemini-4-neon-<effort>` without sending a prompt.
  `agy -p "$(cat <brief>)" --model gemini-4-neon-<effort> --mode <mode> --output-format json`
  runs a worker from its checkout, with `--mode plan` for read-only roles and
  `--mode accept-edits` for roles that edit. The model id carries the effort, so
  hStack passes no `--effort`. When `agy` is missing, lists no such id, has no
  Gemini quota left or returns any error, the ` or ` rule takes the next
  alternative, so `agy` never fails a run.
- **New defaults (#187, #189).** Code, prose and judgment run on
  `claude-opus-5-5 xhigh or gemini-4-neon xhigh`. Swarm workers and verification
  run on `claude-opus-5-5 high or gemini-4-hydrogen high`. Each panel seats
  Fable, Opus and Neon at `high`. The Fable seat's next alternatives are Opus
  and `gemini-4-carbon`, and the Opus seat's second is `gemini-4-hydrogen`. The
  cross-judge pool is
  `claude-opus-5-5 high or gemini-4-hydrogen high, gemini-4-neon high or claude-opus-5-5 high`.
  In Claude Code with `agy` installed, the third panel seat and the cross-judge
  now run on a second vendor.
- **Setup (#187, #189).** `setup-hstack` runs `agy models` in step 1 and lists
  each Gemini alternative it cannot detect as unverified. It writes
  `# defaults: 4`. Setup names and migrates no Codex models, so an old
  `gpt-6-astra` or `gpt-6.1-sol` alternative is an undetected slug that its
  existing confirmation and validation steps handle. Setup also says which
  seats spend Gemini quota and how to keep them on Claude.
- **Gemini 4 Carbon (#189).** A role value can name `gemini-4-carbon <effort>`.
  hStack runs it exactly as Neon. It runs only through `agy`, with
  `--model gemini-4-carbon-<effort>` and no `--effort`, and in an Orca bot with
  `--agent antigravity --model gemini-4-carbon-<effort>`. `agy` 1.5.25 lists
  Carbon at `low`, `medium` and `high` and not at `xhigh`, so setup writes a
  Carbon alternative at `high` when its target is `xhigh`. Carbon is the Fable
  seat tier's Gemini model, so it is the last alternative of the first seat in
  `arena runners` and `interrogate reviewers`. Setup detects it with
  `agy models` and keeps an undetected one as unverified, as it does Neon. The
  workers adapter's model row, arena's runner and judge steps and interrogate's
  reviewers route it like Neon.
- **Gemini 4 Hydrogen (#189).** A role value can name
  `gemini-4-hydrogen <effort>`. hStack runs it exactly as Neon. It runs only
  through `agy`, with `--model gemini-4-hydrogen-<effort>` and no `--effort`,
  and in an Orca bot with
  `--agent antigravity --model gemini-4-hydrogen-<effort>`. `agy` 1.5.25 lists
  Hydrogen at `low` through `xhigh`, as it does Neon. Hydrogen is the Light
  tier's Gemini model: swarm workers, verification and the Opus seat of each
  panel. Setup detects it with `agy models` and keeps an undetected one as
  unverified. The workers adapter's model row, arena's runner and judge steps
  and interrogate's reviewers route it like Neon.
- **Orca bot start (#187, #189).** The bot starts a `gemini-4-neon <effort>`
  role line with `--agent antigravity --model gemini-4-neon-<effort>` and no
  `--effort`. A lead bot did this 14 times from 2026-11-30 to 2026-12-02, and
  each receipt showed `agent` `antigravity`, `model` `gemini-4-neon`, `effort`
  `high` and `mode` `structured`. The Orca build was not recorded. A Carbon or
  Hydrogen line starts the same way. That start is unobserved.
- **Orca bot reviewer (#189).** The independent check now runs on another
  vendor than the builder when a seat allows it. The bot takes the first seat
  on the `interrogate reviewers` line whose first alternative `worker-start`
  can run is from the other vendor, Claude against Gemini. With the default
  line and a Claude builder that is the third seat, on Neon. When no seat
  differs, the bot keeps the first seat that names a model, as before. The
  evidence folder records both vendors.
- **Codex host (#189).** hStack still runs in Codex. The workers adapter's Codex
  column now sends a `gemini-4-*` alternative through `agy` from Codex's shell,
  and when Codex's agent tool rejects a Claude ID, the ` or ` rule takes the
  role's Gemini alternative. Neither is observed in Codex yet.
- **SwiftPM `none` false pass fixed (#190, closes #180).** On Swift 6.4.2
  (Xcode 27.2), a failing Swift Testing `#expect` inside an XCTest case printed
  no warning under `SWIFT_TESTING_XCTEST_INTEROP_MODE=none`. Both XML reports
  listed the case with no failure, so the helper reported `passed` with exit 0.
  The helper now counts the XCTest cases that ran. A run under exactly `none`
  in which an XCTest case ran and no failure was counted is `incomplete`, with
  the counts kept and the mode named in the diagnostics. A `--disable-swift-testing`
  run gets the same check. A run with a counted failure stays `failed`, and a
  skipped XCTest case does not trigger it. On the same package, the default,
  `limited`, `strict` and an unrecognized mode all failed. The
  [execution contract](../plugin/skills/hugues-mode/references/native-execution.md) says that a
  passing XCTest run under explicit `none` is not established.
- **User guide covers 0.5.12 (#191).** The guide gains a section on UI motion,
  gestures and edge states, the Swift availability rule and the concurrency
  reference, a section on Swift tests that use XCTest assertions, a
  troubleshooting row for the Claude Code session-marker failure, and a
  refreshed Appendix A. It names the two hosts that web support still needs
  proof on. Documentation only.

## Upgrade

Update or reinstall the plugin on each host, as in the
[0.5.8 upgrade](RELEASE-0.5.8.md#upgrade), then restart the Claude Code process
and start fresh sessions. Check that the resolved payload reports 0.5.13.

```sh
claude plugin marketplace update hstack
claude plugin update hstack@hstack
```

```sh
codex plugin marketplace upgrade hstack
codex plugin add hstack@hstack
```

A `.hstack/models.md` from an earlier setup keeps its role values, and a rerun
of `/hstack:setup-hstack` keeps every role whose models differ from the new
default. Until you rerun it, hStack asks once per session for that rerun,
because the file lacks `# defaults: 4`. Without a rerun, Claude Code keeps
running the Claude alternative of each role. To move to the Gemini models,
delete the role lines that name `gpt-6-astra` or `gpt-6.1-sol`, or the file, and
run setup. To keep a Gemini seat on Claude, put its Claude alternative first or
delete its Gemini alternative.

A file with `# defaults: 4` that a build of main wrote between 0.5.12 and this
release has Neon as the Gemini alternative in the Light roles and in the Fable
seat. Setup treats those as your choices and keeps them. To get Hydrogen and
Carbon there, delete those role lines, or the file, and run setup again.

The Bun install key is unchanged from 0.5.12: neither `package.json` nor
`bun.lock` in `hugues-mode/scripts/` changed.

A consumer whose request sets `SWIFT_TESTING_XCTEST_INTEROP_MODE=none` now gets
`incomplete`, not `passed`, from a `swift test` run that executed an XCTest case
and counted no failure. A suite that passed only because of `none` reports
`incomplete`. That is the fix, not a regression. Leave the mode unset, so the
helper sets `complete`, or set `complete` or `strict`.

## Validation

Static checks establish source and wiring contracts only. They ran at the
release head on macOS with Python 3.15.2 and Node 22.23.4.

| Static release check | Result | Scope |
|---|---|---|
| `python3 -m unittest discover -s tests -v` | PASS, 660 cases | Current source, installed adapters, helper contracts and historical restoration driver. |
| `./scripts/check-plugin.sh` | PASS, 64 skills | Plugin layout, manifests, installed payload and the upstream-name guard. |
| `python3 scripts/check_core.py` | PASS, 554 archive files, 22 core playbooks | Canonical source and core workflow contracts. |
| `python3 scripts/upstream-diff.py check` | PASS, 554 ledger rows | Pinned upstream source and responsibility accounting. |
| `python3 scripts/check_whitespace.py` | PASS | Repository whitespace. |

Each of #187, #189, #190 and #191 passed the repository's `maintenance` check
and the `claude-review` bot review before merge.

The `agy` and Orca observations:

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

The SwiftPM `none` fix was captured on macOS with Swift 6.4.2 (Xcode 27.2) on
2026-12-04. One package, `swift-tools-version:6.0` with one XCTest case that
runs `#expect(lib() == 2)` while `lib()` returns 1, ran three times through the
helper:

- With `none`, and with `none` plus `--disable-swift-testing`, the console was
  a plain XCTest pass with no warning, the XCTest XML listed the case with no
  `failure`, and exit was 0. The 0.5.12 helper recorded `passed`.
- With the mode unset, the helper set `complete`. The case failed with exit 1
  and the console showed `Expectation failed: lib() == 2`.

Three captures of those runs back new replay tests in `test_native_exec`. The
fixed helper reads `incomplete` for both `none` runs, with the counts kept and
the mode named, and `failed` for the default run. The `incomplete` cases failed
against the helper at the base commit. The `failed` guard and the skipped-case
guard pass there by design. A live run of the fixed helper over the recorded
package returned `incomplete` under `none`, with and without
`--disable-swift-testing`.

The Bun helpers under `plugin/skills/hugues-mode/scripts/` and their suite are
unchanged since 0.5.12 and were not rerun.

## Known gaps

- No full worker run through `agy` has been observed. Neither has how
  `--mode plan` and `--mode accept-edits` treat file edits and shell commands in
  print mode, the result of a quota error, or `agy`'s own agent tool when hStack
  runs inside `agy`. `agy` versions after 1.5.25 are unobserved.
- What `agy` does with `gemini-4-carbon-xhigh`, and whether Carbon draws on the
  Gemini Models quota lines, are unobserved.
- An Orca start of Carbon or Hydrogen is unobserved. So is a bot run that
  applies the cross-vendor reviewer pick.
- `agy` from Codex or Cursor is unobserved, and so is a Codex session whose
  agent tool rejects a Claude ID and falls to the role's Gemini alternative. No
  Codex or Cursor session ran for this release.
- The `none` fix was observed on macOS with Swift 6.4.2 only. Toolchains older
  than 6.4 and Xcode projects with their own interop settings are unobserved.
  [#180](https://github.com/hugues-vnsgn/hstack/issues/180) is fixed, so the
  0.5.12 gap that listed it as open is closed.
- The update from 0.5.12 to 0.5.13 is unobserved on every host.
- The gaps listed in the [0.5.12 notes](RELEASE-0.5.12.md#known-gaps) carry over
  unless this page says otherwise.
