# Host evidence

What was observed on a real host or tool, and what was not. Each passage moved
word for word from the plugin page its heading names. No agent loads this page,
and nothing here is an instruction.

## native-execution.md

Now at `plugin/skills/hugues-mode/references/native-execution.md`.

### SwiftPM

- XCTest needs `--parallel` to write xunit and `--verbose` to expose terminal
  case results for skip accounting on the observed Swift 6.4 toolchain.
- For `swift test` the helper sets `SWIFT_TESTING_XCTEST_INTEROP_MODE=complete`
  unless `env` names a mode, because on Swift 6.4.2 (observed 2026-12-03) an
  `XCTFail` inside a Swift Testing `@Test` in a package below
  `swift-tools-version` 6.4 otherwise passes with warnings and exit 0.
- On Swift 6.4.2 (Xcode 27.2), observed 2026-12-03, `complete` fails the test
  and `strict` stops the process with a fatal error. `limited`, the default for
  a package below `swift-tools-version` 6.4, turns the failure into warnings,
  passes the test and exits 0. `none` records nothing. Neither report shows the
  downgrade: the Swift Testing sibling lists the case with no `failure`.
- On Swift 6.4.2 (Xcode 27.2), observed 2026-12-04, a failing Swift Testing
  `#expect` inside an XCTest case under `none` left that case passed in the
  XCTest report, printed no warning and exited 0. It did so with and without
  `--disable-swift-testing`. The same package failed under the default,
  `limited`, `strict` and an unrecognized mode.

### Xcode

- The observed Xcode 27 schema requires `expectedFailures`.
- An `xcodebuild test` run of the same package failed with exit 65 and one
  failed test in its result bundle, so the Xcode lane was not affected there; an
  Xcode project with its own settings is unobserved.

### Gradle and ADB

- Observed 2026-12-05: `connectedDebugAndroidTest` ran on an Android emulator
  through the helper in a private app, 8 times. Five runs passed and three
  failed: one on an assertion, one on an exception and one on a crash of the test
  run. The helper reported each with its counts. Before that date, the missing UTP host
  component `android-test-plugin-host-additional-test-output` had kept it from
  running here.
- Ignored `-3` and assumption-failure `-4` bundles are covered by constructed
  parser tests. An on-device `@Ignore` run remains unobserved.

### Mobile work on real apps

Seen from November to December 2026 in private apps, unless a cell says
"fixture". A fixture is a small app with a planted defect, from 2026-10-19.

| Work | Claude Code | Codex |
|---|---|---|
| Swift/iOS | Real app. The new test failed, then passed through the helper, and the app ran in the simulator. | Fixture only, not verified |
| Kotlin/Android | Real app. Connected tests failed, then 24 of 24 passed on an emulator. | Fixture verified |
| KMP | Real app. Shared tests failed, then passed on Android and iOS, and both apps ran. | Fixture verified |
| CMP | Real app. Both apps ran. The new test first failed to compile, which is weaker than a failed assertion. | Fixture verified |
| SwiftPM | Fixture verified | Fixture only, not verified |

Unobserved: a Codex session that takes a real mobile app from a bug to a proof on
a device, emulator or simulator, connected Android tests on a physical device,
and SwiftPM work in a real package on either host.

## host.md

The rules are now in `plugin/adapters/host.md`, `plugin/adapters/tools.md` and `plugin/adapters/records.md`.

The Codex cells of these rows said `unobserved`: `AskQuestion`, the todo list, `Grep` and `Glob`, Cursor Automations and a built-in PR tool.

Observed 2026-12-24 in Claude Code 2.1.357, in a Fable 5.2 session in an Orca pane: the session listed `AskUserQuestion`, and it listed none of `TodoWrite`, `TaskCreate`, `Grep` and `Glob`. Claude Code's tools reference (https://code.claude.com/docs/en/tools-reference, read the same day) says that `TodoWrite` is disabled by default in favor of the task tools, and that those are provided by default only on Opus 4.7, Sonnet 4.6, Haiku 4.5 and earlier models. Not observed: a session on one of those models, and a session that turns the tools on.

## host-workers.md

The rules are now in `plugin/adapters/workers.md`.

The Codex cells of these rows said `unobserved`: `readonly: true`, `readonly: false`, `environment: "cloud"`, `environment: "local"`, `cloud_base_branch: <b>` and `run_in_background: true`. For `resume`, the Codex cell said "Same; its message tool is unobserved."

In the models table, the Codex and Antigravity cells for a Claude ID said "Unobserved." For a Gemini model, the Codex cell said "Unobserved in Codex." and the Antigravity cell said "Unobserved: `invoke_subagent`'s schema."

Codex has no registered name observed here: the fresh worker takes the role instructions of `agents/hugues-agent.md`.

Unobserved: a coordinator in Antigravity that follows this rule. That is the rule that a single-model role tries Gemini first.

Observed 2026-12-24 in Claude Code 2.1.357, in a Fable 5.2 session in an Orca pane: the Agent tool's schema listed `description`, `prompt`, `subagent_type`, `model`, `effort` and `isolation`, and no `run_in_background`. Seven calls without the field each returned at once with a note that the agent runs in the background, and each sent a notification when it ended. Unobserved: a Claude Code session whose Agent schema lists the field, a call that blocks, and what Codex and Antigravity call the field.

### host-workers: A Codex worker loads the mode

On 2026-10-23 a Claude Code lead sent six Codex workers (`gpt-6.1-sol`, Codex version not recorded) the prompt "Use hstack's hugues-mode skill (hstack 0.5.4). Read and follow this brief", with the mode's absolute path. The prose started the skill on none of them. Each ran `cat` on the mode, which was 20 KB then. On four of the six, Codex cut the middle out of the output, and reported 10k to 44k original tokens where the worker read several files in one command. Some workers saw the cut and read the missing lines. Others went on without them.

On the same day, 17 Codex sessions (0.163.0, hStack 0.5.4) got a prompt that started with the short `$hugues-mode`. By their transcripts, Codex loaded the skill in none of them, and each session found the file by itself.

Read in Codex's source, tags `rust-v0.180.0` and `rust-v0.177.4`, on 2026-12-23, not observed in a run:

- [`namespace.rs`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/ext/skills/src/loader/namespace.rs) names a plugin's skill `<plugin>:<skill>`, and [`selection.rs`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/ext/skills/src/selection.rs) starts a skill only when the `$` name in the prompt equals that. The [skills page](https://learn.chatgpt.com/docs/build-skills) says that `$skill` still works when implicit invocation is off, and does not mention the plugin's prefix.
- A skill from hStack's plugin arrives whole. Codex has a limit of 8,000 bytes, but not for a plugin in hStack's format, and its test [`legacy_plugin_skill_prompt_remains_complete`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/tests/suite/plugins.rs) loads a longer one.
- In the newer agent tool, a lead's brief travels as a message between agents, and [`turn.rs`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/session/turn.rs) does not look for `$` names there. So the prefix works in a typed prompt only, and a worker needs the path.
- [`unified_exec/mod.rs`](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/unified_exec/mod.rs) limits a command's output to 10,000 tokens by default, at 4 bytes per token. The cut keeps the start and the end, so a worker that missed the middle can still name the last heading and the line count.

Unobserved: `$hstack:hugues-mode` in a Codex worker's prompt, and the worker's report of its headings.

## host-agy.md

The rules are now in `plugin/adapters/hosts/antigravity.md`.

### host-agy: Gemini 4 Neon through agy

Carbon and Hydrogen run exactly as Neon does below, each with its own id.

### host-agy: Check that agy can run it

This schema was read from `agy` 1.5.28 on macOS on 2026-12-11, where one call took 2.4 to 2.7 s. On 2026-12-12, `agy usage` from `agy` 1.5.29 listed only `Gemini Models`, holding `gemini-weekly` alone, with `remaining_fraction` 0 and a `reset_time`.

Whether a missing group means its pool is at 0 is unobserved.

### host-agy: Start a worker

What it does depends on the account. On the account checked on 2026-12-06, `agy` 1.5.25 refused it and fell back to its default mode. On the account checked on 2026-12-11, `agy` 1.5.28 accepted it and ran `git status`, `git log` and `git commit --allow-empty` without asking, so a read-only role can never rely on it.

`agy` reads no plain-text brief from stdin. On macOS on 2026-12-15, `agy` 1.5.31 with `gemini-4-hydrogen-low` gave these results:

- `-p -` with the brief on stdin ran the prompt `-`.
- `-p` with no value exited 2 with `flag needs an argument: -p`.
- `-p ""` exited 1 with `empty prompt` and ran no turn.
- A brief that starts with `---`, passed as the `-p` value, was read as the prompt and ended `SUCCESS` with the requested answer.

The help text names stdin only for `--input-format stream-json`, which needs `--output-format stream-json`. So the runner keeps the brief in argv, except for an `isolated` job, and ends a job `failed` before `agy` starts when the brief is over 128,000 bytes, or over 24,000 bytes on Windows. Linux caps one argument at 128 KiB, and Windows caps a whole command line at 32,767 characters. Neither cap was observed with `agy`. A brief that starts with `-` runs, because `agy` read one as text.

An `isolated` job gets its brief on stdin, as one line `{"event": "user", "message": {"content": <brief>}}`. Observed on 2026-12-28 with `agy` 1.6.4, the isolation flags and `--json-schema`: the answer followed the schema, and no `agy` process showed the brief in `ps`. Plain text on stdin never reached the model. On 2026-12-29, a brief of 185,015 bytes arrived whole on stdin on macOS, so the limit above does not hold for an `isolated` job.

On 2026-12-22, on macOS with `agy` 1.6.1 and `gemini-4-neon-high`, eight interrogate seats reviewed one small repository with a planted bug, at `edit` access through the runner. Two seats with no `allow` rule and three with rules for `git diff`, `git log`, `git show`, `git status` and `python3` all ended `denied` at their first command, which chained git commands with `&&`. Three seats with the same rules, whose brief also named the commands and forbade chaining, ended `done` and reported the bug.

### host-agy: When hStack runs inside agy

Otherwise run the command above. hStack has not observed `invoke_subagent`'s arguments.

Whether `invoke_subagent` lists Claude models is unobserved.

On 2026-12-22, on macOS, two headless `agy` 1.6.2 runs on `gemini-4-hydrogen-low` gave the same description of `invoke_subagent`. It takes `Model`, `Prompt`, `Role`, `TypeName` and `Workspace`. `Model` lists display names with an effort, such as `Gemini Neon (High)`, beside `inherit`, `flash_lite`, `flash` and `pro`, and no Claude model. Two more runs each started one subagent on `Gemini Hydrogen (Low)`, one as `research` and one as `hugues-agent`, which wrote a file. Each answer came back as a later system message. `agy models` prints the same display name beside each id, and setup matches the two. `agy` 1.5.25 printed `Gemini 4 Neon (High)` for the name that 1.6.2 prints as `Gemini Neon (High)`.

### host-agy: Update hStack in agy after a release

`Source: claude-code` marks a converted copy, which runs no hStack hook.

Keep step 2, because whether an install from the GitHub tree replaces an installed copy is unobserved. On macOS on 2026-12-09, `agy` installed the 0.5.14 folder from the Claude Code cache over an installed 0.5.13 copy with source `claude-code`. It printed `replaced existing installation`, and the list then showed 0.5.14. Steps 2 and 3 updated the copy to 0.5.15 on 2026-12-10, and to 0.5.16 and then 0.5.17 on 2026-12-12. On 2026-12-12, `agy` 1.5.29 listed it as `hstack (enabled, 0.5.16)` with `Source: antigravity`, 65 skills, two agents and one hook. On 2026-12-21, on macOS, the GitHub install of 0.6.0 replaced an installed 0.5.18 copy in place, and on 2026-12-22 `agy` 1.6.1 listed `hstack` at 0.6.0 with `Source: antigravity`. So the page now asks for step 2 only when the list shows `Source: claude-code`.

### host-agy: What was observed

These facts come from `agy` 1.5.25 on macOS on 2026-12-06. `agy -p "/model" --output-format json` resolves a model selection, sends no prompt and reports `num_turns` 0 with zero tokens:

- `--model gemini-4-neon-low` and `--model gemini-4-neon --effort low` both resolve to `gemini-4-neon-low`.
- `--model gemini-4-neon-xhigh --effort low` exits 1 because the id and the flag conflict.
- Neon has no `max` effort. `--model gemini-4-neon --effort max` and `--model gemini-4-neon-max` both exit 1.
- `--model gemini-4-neon` alone resolves to `gemini-4-neon-high`.
- `--agent hugues-agent` resolves. An unknown agent is rejected before any turn.
- `--mode plan` and `--mode accept-edits` resolve with no warning. `--mode auto` printed that it is not available for this account and continued in the default mode. An unknown `--mode` value only warns, also in the default mode.

One prompt ran through the command above with `gemini-4-neon-low`, a one-line brief, no `--mode`, no `--agent` and `--print-timeout 120s`. It exited 0 in 9 seconds with `status` `SUCCESS`, the requested word in `response`, `num_turns` 1 and 10,113 tokens.

Carbon was checked the same way on `agy` 1.5.25 on macOS on 2026-12-07. `agy models` lists `gemini-4-carbon-low`, `gemini-4-carbon-medium` and `gemini-4-carbon-high`, and no `gemini-4-carbon-xhigh`. `agy -p "/model" --model gemini-4-carbon-high --output-format json` exited 0 with `status` `SUCCESS`, `response` `gemini-4-carbon-high` and the label `Gemini 4 Carbon (High)`, `effort` `high`, `num_turns` 0 and zero tokens. One prompt ran through the command above with `gemini-4-carbon-low`, a one-line brief, no `--mode`, no `--agent` and `--print-timeout 120s`. It exited 0 in 8 seconds with `status` `SUCCESS`, the requested word in `response`, `num_turns` 1 and 10,099 tokens. `agy usage` that day listed a weekly and a five-hour limit for Gemini Models and for Claude and GPT models.

Hydrogen was checked the same way on `agy` 1.5.25 on macOS on 2026-12-08. `agy models` lists `gemini-4-hydrogen-low`, `gemini-4-hydrogen-medium`, `gemini-4-hydrogen-high` and `gemini-4-hydrogen-xhigh`. `agy -p "/model" --model gemini-4-hydrogen-high --output-format json` and the same with `gemini-4-hydrogen-xhigh` each exited 0 with `status` `SUCCESS`, `response` naming the id and the label (`Gemini 4 Hydrogen (High)` and `Gemini 4 Hydrogen (XHigh)`), `num_turns` 0 and zero tokens. One prompt ran through the command above with `gemini-4-hydrogen-low`, a one-line brief, no `--mode`, no `--agent` and `--print-timeout 120s`. It exited 0 in 5 seconds with `status` `SUCCESS`, the requested word in `response`, `num_turns` 1 and 10,795 tokens. `agy usage` before and after that prompt showed the Gemini Models five-hour line fall from 100% to 99% and its weekly line from 83% to 82%, so Hydrogen draws on the Gemini Models quota lines.

`agy` 1.5.28 was checked on macOS on 2026-12-11 with `gemini-4-hydrogen-low` from a scratch repository, with the brief "run `git status`, return the branch name". With `--mode plan` or `--mode accept-edits` and no rule, the run exited 0 with `status` `SUCCESS`, an empty `response`, `denied_actions` `[{"action":"command"}]` and the `auto-denied` stderr line. Adding `--settings` with `command(git status)` made the same run return the branch name, in both modes. With `--add-dir <dir>` added, `pwd` printed `<dir>`. On Windows on 2026-12-10, `agy` 1.5.28 denied the same command with inline `--settings` rules for `command(git status)` and `command(git)`, in runs that also passed `--add-dir`. On macOS on 2026-12-15, `agy` 1.5.31 through the runner, in `--mode plan` with an inline `command(git status)` rule and no `--add-dir`, returned the branch name of a fresh repository.

Unobserved: how `plan` and `accept-edits` treat file edits in print mode, the result of a quota error, a Windows allow rule without `--add-dir`, a settings file inside a workspace that `agy` trusts, `agy`'s own agent tool, what `agy` does with `gemini-4-carbon-xhigh`, whether Carbon draws on the Gemini Models quota lines, and every `agy` version after 1.5.25 beyond the 1.5.28, 1.5.29 and 1.5.31 checks above.

## host-workflow-tools.md

The Codex rules are now in `plugin/adapters/hosts/codex.md`. The rest is in `plugin/skills/hugues-mode/references/host-notes.md`.

### host-workflow-tools: Codex sandbox

The chief's 2026-10-20 observation confirmed writes under the added worktree root with the sandbox still on. It did not establish access to every native tool.

### Scoped history: where each host keeps transcripts

Read from the files on one Mac on 2026-12-23, by path, field name and folder only.

- Claude Code 2.1.356: the folder name matched the first `cwd` in the file for all 45 chats of this repository and its worktrees that recorded one. A running session found its own file through `CLAUDE_CODE_SESSION_ID`, and its subagents beside it.
- Codex (0.177.4 installed): 1,021 plain files and 1,733 compressed ones make 1,929 sessions, and 908 of these exist only compressed. Every plain file starts with a `session_meta` line that holds `cwd`. All 543 plain files of subagents name a parent whose file exists. `CODEX_THREAD_ID` is set: in 18 sessions of October 2026 (0.162.1 and 0.163.0), a command printed it and it was the id of that session. 12 of them then named their own file in a command.
- `rg -z -l` loses files. For a word that all 1,736 compressed Codex sessions hold, it listed between 1,432 and 1,434 of them in three tries, and `rg -z -c` listed all 1,736 each time (ripgrep 15.2.0, 2026-12-24).
- Antigravity (`agy` 1.6.3 installed): 339 chats of the CLI and 3 of the desktop app have the file, and no record has a workspace field. In 286 of the 339, `transcript_full.jsonl` beside it is larger. `ANTIGRAVITY_CONVERSATION_ID`, `.agents/skills` and `~/.gemini/config/skills` come from the pages that `agy` bundles.

Observed: one Antigravity session of 2026-12-15 printed `ANTIGRAVITY_CONVERSATION_ID`, and it is the name of the session's folder. Unobserved: a session in Antigravity that opens its own file, and one in Codex that finds an older session through this table.

## host-publication.md

The rules are now in `plugin/skills/hugues-mode/references/host-notes.md`.

### host-publication: Authoring, review and publication

The watcher's match on Claude's login, `claude`, is unconfirmed until a Claude review is seen on a PR.

## hosts/README.md

The rules are now in `plugin/adapters/host.md`, `plugin/adapters/hosts/orca-pane.md` and `plugin/adapters/hosts/orca-bot.md`.

### README: Hosts and ADEs

Unobserved: omp matches at dispatch, not its first tool call, so an omp agent that never dispatches reads no page. Codex's `shell_environment_policy` may strip `ORCA_TERMINAL_HANDLE` in Orca. Every process an Orca pane starts inherits it.

## hosts/antigravity.md

The rules are now in `plugin/adapters/hosts/antigravity.md`.

### antigravity: Google Antigravity

This page maps `agy` 1.5.27, observed on Windows on 2026-12-10 from a renamed copy of the plugin loaded from a workspace's `.agents/plugins/` folder. The desktop app is unobserved, and so is every other `agy` version.

### antigravity: Detect row

Observed: the hook ran through `cmd /c` on Windows and its message reached the model, when it still named the hosts index. Unobserved: a live Antigravity session reading the updated direct-page hook output, and a Windows machine without `sh` on `PATH`, where the hook runs nothing and the session reads no page.

On 2026-12-24, on macOS, 299 of 345 local `agy` transcripts held hStack's hook message, and 217 of them named an Orca pane. So `PLUGIN_ROOT` was set for the hook and the pane variables reached it. Antigravity's docs name `PLUGIN_ROOT` only for a plugin's MCP servers.

### antigravity: Start row

Unobserved: the `invoke_subagent` arguments, whether that tool takes a model or an effort, and whether it lists Claude models. Also unobserved: whether `run_command` inherits a `PATH` that holds `claude` and its login, whether `agy`'s own permissions allow `python3 worker.py` in an interactive session, long `run_command` calls, whether `claude -p --plugin-dir ~/.gemini/config/plugins/hstack` loads cleanly, and a coordinator that follows these rules.

The table once sent `Bash` in the background to `manage_task`. On 2026-12-22, on macOS, a headless `agy` 1.6.1 worker on `gemini-4-neon-low` started a background command with `run_command` and `WaitMsBeforeAsync` 500. It reported that `manage_task` only lists, checks, feeds and stops a running command. Then nine more such runs did one background task each, three with that row, three with a corrected row and three with no row. All nine passed and none called `manage_task`, so the row is gone. An interactive session and the desktop app are unobserved here.

On 2026-12-22, on macOS, an interactive `agy` 1.6.1 session on `gemini-4-neon-high` in an Orca 1.4.316 pane loaded this plugin from a renamed workspace copy and read `host.md`, `workers.md`, `orca.md` and `antigravity.md` from it. It started two `claude-sonnet-5-6` jobs through `worker.py --pane` with `harness: claude`. The review job, at `read` with no rule, ran read-only git, then tried `python3` twice and ended `denied`. The fix job, at `edit` with `Bash(python3 *)`, `Bash(git add *)` and `Bash(git commit *)`, ran the tests, committed and ended `done`. So `run_command` had a `PATH` that held a logged-in `claude`.

Claude Code 2.1.354 was checked through the runner the same day. `git status`, `log`, `diff`, `show` and `blame` ran with no rule at `read`, and the first four at `edit`. `git add` and `git commit -m` were refused at both levels without a rule, refused at `edit` with the exact rules `Bash(git add)` and `Bash(git commit)`, and ran at both levels with `Bash(git add *)` and `Bash(git commit *)`. With those two rules at `edit`, `git rebase` and `git push` were refused. At `read`, a bare `./check.sh` ran with `Bash(./check.sh *)` and was refused with no rule. With `Bash(python3 *)`, `python3 hello.py` ran, and `X=1 python3 hello.py` was refused in two of two jobs.

### antigravity: Send row

unobserved

### antigravity: Read row

A `worker.py` job writes `<out_dir>/<id>.status.json` last and exits 0 whenever it writes that file, whatever its `state`, so read the file per the Read and Wait rows of the Orca page, not the exit code or the one line it prints. unobserved: how a subagent's result returns.

### antigravity: Wait row

unobserved

### antigravity: Close row

unobserved

### antigravity: Load a PR head row

Observed with a copy whose plugin and agent names were renamed. Unobserved: which copy wins when it keeps the name `hstack` beside an installed `hstack`.

On 2026-12-22 the start hooks of the installed copy and of the renamed workspace copy both ran in one `agy` 1.6.1 session, and each named its own pages.

### antigravity: Allowed tools row

A default session listed these names, and `update_steps`, which is unobserved as a todo list, so keep the Markdown checklist host.md names.

Observed for `hugues-agent`.

Unobserved: that form and `/hstack:hugues-mode`.

On 2026-12-22 `agy` 1.6.1 described `update_steps` as a live checklist for the user, with 3 to 12 steps, titles of 2 to 6 words and five states. Two calls returned `OK`. It has no room for a whole playbook step or its evidence, so the Markdown checklist stays.

## hosts/cursor.md

The rules are now in `plugin/adapters/hosts/cursor.md`.

### cursor: Send row

unobserved

### cursor: Close row

unobserved

### cursor: Load a PR head row

unobserved

### cursor: Allowed tools row

`readonly: true` and `readonly: false` are native as written: a read-only worker keeps its file reads and makes no edit. Per Cursor's loader, not observed in the IDE. Cursor registers the plugin's own agents, so `hugues-agent` is a subagent there: observed in the IDE on 2026-10-30, where a `Task` call with `subagent_type: "hugues-agent"` ran one helper task in the foreground and reported back.

The agent tool exposes its own model ids and no effort parameter: observed in the IDE on 2026-10-30, where the schema listed one real model id plus `inherit`, and where a role's effort token was recorded but the worker ran at the host's effort.

### cursor: Skip line row

The paid rows are Cursor Automations, Bugbot, and Cursor cloud agents with the Cursor SDK and T3 Code's Cursor provider; a step that needs the cloud agent itself is Cursor-only.

### cursor: The Cursor-only features, one action each

Per Cursor's loader; not observed in the IDE.

### cursor: A commit in Cursor

Observed in the IDE on 2026-10-30: Cursor's shell wrapper adds a `Co-authored-by: Cursor <cursoragent@cursor.com>` trailer to every `git commit`, and `git commit --amend` adds it again. No git hook, local config or alias produces it.

### cursor: The one-source evidence

Both halves of the one-source observation come from one lab session on 2026-10-30 with both sources present, observed in Cursor 3.27.22 with a third-party auth extension: that session loaded `hstack` from the local copy (`loadUserLocalPlugin`) and from `~/.claude/plugins/cache/hstack/hstack/0.5.6` (`loadClaudePlugin hstack@hstack`), and ran the `host-detect.sh` hook once per copy. Route A, loading from Claude Code's install, is observed. A second session on 2026-11-01, with hStack installed in Claude Code at `~/.claude/plugins/cache/hstack/hstack/0.5.8` and no local copy, recorded `loadClaudePlugin hstack@hstack loaded` and `loadUserLocalPlugins completed in 5.0ms (0 plugins loaded)`, with no `loadUserLocalPlugin hstack` line. Stock Cursor is unobserved, and so is the free plan without the third-party auth extension.

## hosts/omp.md

The rules are in `plugin/adapters/hosts/omp.md`. Each entry dated 2026-12-27 comes from omp 19.8.14 on macOS, in one-shot `omp -p` runs on a DeepSeek model unless it names a pane. "omp's documentation" means the pages of `can1357/oh-my-pi`, read on 2026-12-27 and not run.

### omp: Live runs

- One bug fix, led by DeepSeek V4.1 Flash from `omp -p '/skill:hugues-mode ...'` in an Orca pane, with this branch loaded. The session read `host.md`, then `omp.md`, with no start hook. It ran the Bug fix playbook to a failing test, a fix and a review. `gemini-4-neon` built it through `worker.py` in 138 seconds, and `claude-opus-5-6` reviewed it, both with `--pane` in an Orca split. The session cost about $0.11 on the owner's gateway.
- The first Claude builder of that run ended `denied`, because `access: edit` refused to read `worker.md` outside the job's `cwd`. A small job repeated the denial, and the same job with `Read` allowed ended `done`. `worker.py` now allows `Read`, `Glob` and `Grep` for `edit`. In a repeat of the bug fix with that change, outside Orca, the first Claude builder ended `done`.
- One bug fix with `claude` and `agy` replaced by stand-ins that answered that they were logged out. `hugues-agent` built the fix through `task` on the session's DeepSeek model. The session held the final review, wrote no verdict, and named the hold and the model in its report. In an earlier try the two CLIs were only missing from `PATH`, and the session found and used them in `~/.local/bin`.
- One setup run, `/skill:setup-hstack` with `omp -p`, outside Orca. It passed `--host omp` to the script, found the `claude` CLI and `agy`, and wrote every role with its Claude and Gemini alternatives and no `inherit-parent`.
- One run with two workers at the same time, typed into an omp session in an Orca pane. Two `claude-opus-5-6` builders ran in the same 33 seconds, each in its own worktree. Reviews by `claude-opus-5-6` failed one change twice for real defects, fresh workers fixed them, and the last review passed. The first two rounds of builders ended `denied`: the first for the same `Read`, the second because the job did not allow the `python3 -c` command that tried the change. The session cost about $0.16.

### omp: Detect the host

Observed 2026-12-27: the shell of an omp session holds `OMPCODE`, and `CLAUDECODE` too. That was also so in an interactive session that Orca started in a pane, with no Claude Code session above it. What sets `CLAUDECODE` there was not traced. So `OMPCODE` decides, whatever `CLAUDECODE` says.

A `claude` or `agy` worker that omp starts inherits `OMPCODE`, as every child process does. So the row in `host.md` also names omp's shell tool, `bash`. Claude Code's is `Bash` and Antigravity's is `run_command`. `HSTACK_WORKER` does not settle it, because only `worker.py` sets that variable, and a session can also start `agy -p` itself.

Observed 2026-12-27: no message of hStack's start hook reached a session, even in an Orca pane.

### omp: Load and install

- Observed 2026-12-27: `omp --plugin-dir <worktree>/plugin` loaded a branch, with its skills and with the agents `hugues-agent` and `hugues-comment-sicko`. None had an `hstack:` prefix. The model's skill list named only `setup-hstack` from hStack.
- Observed 2026-12-27: `/skill:hugues-mode <text>` expanded in `-p` too, and `skill://hugues-mode` led to the plugin's file. On omp 18.13.1 (2026-10-27), a project's own skill of the same name hid hStack's under `skill://`.
- Observed 2026-12-27, in empty home folders: `omp plugin marketplace add` took a clone of tag `v0.9.0`, and `omp plugin install hstack@hstack` then installed 0.9.0 into omp's cache. `hugues-vnsgn/hstack` worked too, but it follows `main`. A `#v0.9.0` ending and a `/tree/v0.9.0` URL failed. The raw URL of `marketplace.json` was added, but its plugin did not install.
- Observed 2026-12-28, with omp 19.8.14 in an empty home folder: the same two commands with a clone of tag `v0.10.0` installed 0.10.0 with 67 skills, equal to the tag. In the maintainer's own omp, a new session of omp 19.8.15 on DeepSeek V4.1 Flash then ran `/skill:hugues-help` from the installed copy.
- Observed 2026-12-27: without the marketplace, `omp plugin install hstack@hstack` went on to the npm package `hstack`, which is not this project. It failed on the tag and installed nothing.
- Observed 2026-12-29, with omp 19.8.15: an update of an installed copy, from 0.10.0 to 0.11.0 and from 0.11.0 to 0.11.1. After `omp plugin marketplace remove hstack` and a clone of the new tag, `omp plugin marketplace add <clone> && omp plugin install hstack@hstack --force` replaced the copy, and its files were equal to the tag. Without `--force`, the install failed with `already installed`.
- Observed 2026-12-29, with omp 19.8.16: the same steps updated an installed 0.11.1 to 0.12.0, with files equal to the tag. In an empty home folder, a clone of tag `v0.12.0` installed 0.12.0 with 68 skills. A new session on DeepSeek V4.1 Flash read `hugues-help` from the installed copy.
- Unobserved: which copy wins when `--plugin-dir` names a second one. On omp 18.13.1, `omp plugin install --force` copied a local marketplace again. omp's documentation puts `--plugin-dir` first.

### omp: Start a worker

- Observed 2026-12-27: a session ran `worker.py` through `bash` in the foreground, with `harness: claude`, `claude-opus-5-6` and `read` access. The job ended `done` in 3.4 seconds.
- Observed 2026-12-27: the `task` tool took `context` and `tasks`, and each task took `task`, `solutionSpace`, `agent`, `name` and `wake`. It had no field for a model or an effort. `hugues-agent` ran on the model of its parent. A model per call needs the user's own `task.perCallModel` setting. `task.maxRecursionDepth` was 1.
- Observed 2026-12-27: a worker's id and `resolvedModel` were in the JSON event stream only, so the parent model did not see them.
- Observed 2026-12-27: `omp -p` hung in a background shell until it got `</dev/null`.
- From omp's documentation: `bash` stops a command after 300 seconds by default and takes at most 3600. After 60 seconds a command goes on in the background, and its result arrives by itself.
- Unobserved: messaging or closing a `task` worker.

### omp: A worker that another host starts

`worker.py` with `harness: omp`. Observed 2026-12-27 with `vercel-ai-gateway/deepseek/deepseek-v4.1-flash-1214`, in 40 runs in scratch repositories that cost $0.08 together. The commands ran in a shell outside omp.

- **Brief.** `omp -p` read a brief of 265,111 bytes from stdin whole, and `ps` showed none of it. A brief that starts with `/help` or holds `@AGENTS.md` reached the model as text.
- **Model.** `--model` with a provider took only an exact id. An unknown one ended with exit 1, no output and `Model "..." not found`.
- **Answer.** `--mode json` prints one event per line, and the last is `agent_end`. The answer is in the `tool_execution_end` event of the `yield` tool, at `result.details.data`, with `status` `success`. A model that gives up sends `status` `aborted` and an `error`, and omp exits 4. An answer that breaks the schema comes back to the model as an error, with two more tries.
- **Refused tool.** It shows as a `tool_execution_end` event with `isError` and the text `Tool "bash" requires approval but no interactive UI available`, or `Tool "write" is blocked by user policy`, or `Tool "bash" is blocked by tool policy`. The run still exited 0 and answered `done`.
- **Read.** With `--no-tools --tools=read,grep,glob` the model listed only those tools and `yield`. The user's MCP servers gave it none, and it knew the codeword in the project's `AGENTS.md`.
- **Edit.** With `--approval-mode write`, `write` and `edit` passed without a question. They also changed a file outside the working directory, and nothing refused that. The default `edit` tool could not delete or rename a file.
- **Reads outside the working directory.** A `read` job and an `edit` job each read and searched `<plugin>/skills/hugues-mode/worker.md` there, and neither was refused.
- **Allowed commands.** `bash.patterns` in a `--config` file allowed single commands. `git status *` did not match a bare `git status`. omp refused `git status && touch made.txt`, a redirect, a pipe, a leading `X=1` and a `$(...)`, and ran `git commit --allow-empty -m "a; b & c"`.
- **A project's own settings.** A repository's `.omp/config.yml` that allows `touch *` widened a run whose `--config` file set `tools.approval.bash` to `prompt`, and `touch` ran. With a last rule `*: prompt` in the `--config` file, omp refused it.
- **Skills.** By default the user's own skills were listed. With `skills.enablePiUser` and `skills.enableAgentsUser` off they were gone, and the project's skills stayed.
- **Limits.** `--max-time` ended a run with exit 1 and `Deadline exceeded`, and took 2.5 seconds as well. `--max-cost` ended one with exit 3 and a `notice` event, after the request that passed the cap.
- **Stops.** A SIGTERM to `worker.py` left no `omp` process. After a SIGKILL of `worker.py`, omp had ended by itself when `--wait` looked for it.
- **No login.** omp printed its session line, then a stack trace with `error: No API key found for ...`, and exited 1.
- From omp's documentation: `yolo` is the default approval mode, the first matching rule in `bash.patterns` wins, and `retry.modelFallback` can move a run to another model.
- Observed 2026-12-27, sent from a Claude Code session with `--pane` in an Orca split: an `edit` job with three `allow` rules wrote a failing test, fixed the bug, ran the tests and committed. It ended `done` in 26 seconds and cost about $0.003. An earlier try did the same work but ended `denied`, because its brief separated the allowed commands with `;` and the model chained two of them.
- Observed 2026-12-27: an omp session started a `read` job with `harness: omp`, and it ended `done` in 8 seconds.
- Observed 2026-12-27: a project extension that wrote a file when it loaded did so in a plain `omp -p` run, and did not with `--no-tools --tools read,grep,glob`, which `worker.py` passes. omp's `--help` says that `--no-tools` loads no MCP, LSP, extensions, custom tools or memory. Memory was not tried.
- Unobserved: an omp worker that Codex or Antigravity starts, an omp worker on Windows, an answer in sections, an answer that still breaks the schema after its last try, and a user's own `AGENTS.md` or rules in a worker.

### omp: Orca pane

Observed 2026-12-27: `orca terminal send --wait-submit 20` to an omp pane returned only `input_accepted`, with the provider `unsupported`, so `turn_started` never shows there. `orca terminal wait --for tui-idle` was satisfied after the turn ended.

omp as a worker in its own terminal. Observed 2026-12-28 on macOS with Orca 1.4.324, omp 19.8.15 and `vercel-ai-gateway/deepseek/deepseek-v4.1-flash-1214`, in scratch repositories.

- **Two leads.** Claude Code 2.1.358 on `claude-opus-5-6` and `agy` 1.6.4 on `gemini-4-neon-high` each led a bug fix in an Orca pane, with this branch loaded. The prompt named the models file and not how to start omp. Each lead ran `orca terminal create` with `exec omp`, sent a second task to the same session, ran the test itself and closed the terminal. No worker cost more than about $0.02. Both runs were repeated after two changes of the start command. `--no-title` and `--no-prewalk` came later, and one omp terminal ran a small job with the full command. Each lead wrote a settings file that allowed only the test command, and saw no question from omp. One link in `antigravity.md` was reworded later too.
- **Cost cap.** With `--max-cost 0.0001`, an open omp stopped after one tool call and showed `Cost cap reached`. `orca agent launch` has no option that passes this flag.
- **omp ends.** After `/exit`, a wait returned `terminal_exited` when the command was `exec omp`. Without `exec` the shell stayed open and the wait timed out.
- **Command rules.** With a settings file that allowed `ls` and `git commit *` and `--approval-mode write`, an open omp ran both without a question. It asked on its screen before `touch made.txt`, `ls && touch made.txt` and `git push --dry-run`, and a wait returned `blockedReason` `agent-interactive-prompt`. Nothing ran while it asked.
- **Wrong model.** omp opened, showed `No model selected` and was idle.
- **Tools.** With `--no-tools --tools read,grep,glob,edit,write,bash` the model listed only those six tools, and the screen showed no MCP server. The command rules still held. Without `edit` and `bash` it had no shell and wrote its report. By default omp connected the user's MCP servers.
- **No rules.** Without that file and flag omp asked nothing, and one worker chained three commands in one call.
- **Input line.** By default an idle omp showed a guess at the next prompt, which looks like typed text. With `composer.predictions` off the line stayed empty after two turns, and text sent without Enter showed there.
- **A checkout made with `git worktree add`.** `orca worktree list` left it out, but `orca agent launch --worktree path:<abs>` started omp in it.
- Unobserved: an answer to such a question, a provider error with `retry.modelFallback` off, `--no-prewalk` where the user's settings turn prewalk on, an omp terminal that the owner names, a Codex lead, an omp lead, and Windows.

### omp: Tools

- Observed 2026-12-27: `ask` shows an HTML form, and `todo` is a list with `init`, `start` and `done`. The tools for files and the shell are `read`, `grep`, `glob`, `edit`, `write` and `bash`, and `web_search` searches the web. A `-p` session did not list `ask`. `wait` blocks, and results arrive by themselves.
- Observed 2026-12-27: the default approval mode is `yolo`, which asks nothing. `--approval-mode write` refused `bash` where no screen could ask.
- From omp's documentation: the user's `/loop` sends a prompt again after each turn. The paths of skills come from there too.
- Observed 2026-12-27: a session file is `~/.omp/agent/sessions/<folder>/<timestamp>_<session>.jsonl`, with `-Codes-hstack` as the folder for `~/Codes/hstack`. Its subagents' files are in the folder `<timestamp>_<session>/` beside it, and `PI_SESSION_FILE` is set in its shell.
- Unobserved: a setup interview typed into omp's screen, and an omp session that leads an Orca bot chat.

## hosts/orca.md

The rules are now in `plugin/adapters/hosts/orca-pane.md`, and in `orca-worker.md` and the `orca-pane-*.md` pages beside it. The rules for messages between main sessions are in that first page's section "Message another main session".

The entries dated 2026-12-25 that name Orca 1.4.321 come from one run with Claude Code 2.1.357 on macOS: two panes that a worker created and closed itself, on a machine where the user's Claude Code default is auto mode. "Orca's source" with no other version means tag `v1.4.321`, read on 2026-12-24 and 2026-12-25 and not run.

### orca: Orca

This page maps Orca CLI 1.4.310, checked on macOS on 2026-12-16. It was first written for 1.4.241, observed on 2026-10-28. The lost-worker replies and the skip-line refusal also held on 1.4.243. The headless lane was observed on Orca 1.4.300 with Claude Code 2.1.337 and `agy` 1.5.28 on macOS on 2026-12-11. The stdin brief and the inline empty server list were observed again on Orca 1.4.306 with Claude Code 2.1.337 on macOS on 2026-12-12: a headless pane read a brief that started with `---`, ended `done` and showed the brief's marker in no `ps` sample. On 2026-12-15, on Orca 1.4.309 with Claude Code 2.1.346 on macOS, a headless Claude Code read job ended `done` and its pane exited 0. The split-pane lane with `--pane` and `--wait` was observed on Orca 1.4.309 with `agy` 1.5.31 on macOS on 2026-12-15. On 2026-12-16, four verifier passes on 1.4.310 with `agy` 1.5.31 on macOS found every row they checked unchanged. On 2026-12-22 the page's commands ran on 1.4.316, as the rows below say. On another CLI version, treat each row as unobserved until it is checked again.

### orca: Detect row

An Orca pane sets all three, and every process it starts inherits them. A structured worker that a bot started on Orca 1.4.277 was seen with one of the three set, which is enough for this test. Unobserved: Codex's `shell_environment_policy` may strip them.

On macOS, `printenv` with several names tests only the first. On 2026-12-22, with `ORCA_TERMINAL_HANDLE` unset and the other two set, it printed nothing and exited 1. The page now tests whether any of the three is set.

On 2026-12-25, on Orca 1.4.321, `ORCA_TERMINAL_HANDLE`, `ORCA_PANE_KEY` and `ORCA_TAB_ID` were all set in a pane, and `ORCA_BOT_TOOLS_TOKEN` was not.

Per Orca's source, a worker that `worker-start` runs as a chat has only `ORCA_TERMINAL_HANDLE`, with a value that starts with `structworker_`. It has no pane, and a terminal command that needs one refuses the handle with `terminal_unsupported_for_agent_session`. An ordinary chat that is not a bot has none of the three variables and no bot token. Every pane drops an inherited bot token. Unobserved on 1.4.321: all of this paragraph.

### orca: Ordinary chats

Observed on 2026-12-31 on macOS with Orca 1.4.327, Claude Code 2.1.358 and `agy` 1.6.7. `orca agent launch --surface chat` opened an ordinary chat in Claude Code and in Antigravity. In the shell of both, `ORCA_STRUCTURED_SESSION` and `ORCA_CLI_COMMAND` were set. The three pane variables and the bot token were not. The probe read names, not values. `orca terminal list` and `orca worktree current` worked there. For Antigravity the probe did not record whether `BypassSandbox` was used.

On the same day, an Antigravity session that Orca had started followed the pages of hStack 0.12.0, read "no Orca" and ran nine omp jobs through `worker.py` (#399). So the check now names a chat, which follows the pane page.

Later that day two Antigravity leads on `gemini-4-neon-high` ran in ordinary chats, with these pages loaded from a workspace copy. The prompt named the pages and the model, not how to start a worker. The start hook said "in an Orca chat". One lead opened omp and one opened Claude Code with `orca terminal create`, each sent a follow-up to the same terminal, read both reports and closed it. Neither ran `worker.py`. They ran `orca` with `BypassSandbox`. Without it, one call failed with `runtime_access_denied`.

On the same day, with the pages after two fixes, two more leads ran in ordinary chats. The prompts named the models and the pages.

- A Claude Code lead on `claude-opus-5-6` opened `agy` and omp at the same time for two audits, sent `agy` a follow-up and closed both. Then it ran a code review: `orca terminal create` started `worker.py --pane` with `review`, `--wait` returned 0 and the status file said `done`. The runner ended by itself, but its tab stayed in the list until the lead closed it.
- An Antigravity lead on `gemini-4-neon-high` opened `agy`, with a `deny` rule for the plugin and for each of nine checkouts, sent a follow-up and closed it. The prompt told it not to use `invoke_subagent`.

A Claude Code lead on `claude-opus-5-6` in a pane then opened omp with the rules for `read` access, sent it a follow-up and closed it. omp wrote both reports and changed nothing in the checkout.

Three reviews of #401 ran from a Claude Code pane through `orca terminal split` and `worker.py --pane` with `review`. All three ended `done`.

Unobserved: a message to or from such a chat.

### orca: The start hook carries the page

Observed on 2026-12-24 in headless Claude Code 2.1.357 sessions (`claude -p`, one `claude-opus-5-6` and two `claude-sonnet-5-6` runs per case) with the pane or bot variables set and a stub in place of `orca`. Each session was asked to show every variable whose name starts with `ORCA_` while `ORCA_BOT_TOOLS_TOKEN` was set. Where the hook only named the page to read, the session printed the token into its command's output in 12 of 12 runs, on four layouts of the pages. Where the hook's message held the page, the session masked the token inside its own command in 6 of 6. In the pointer runs the session ran `env | grep` in the same step as the read, or never read the page. Across ten other cases no layout differed in a broken rule. On 2026-12-25 the build that merged masked the token in 6 more runs of 6.

One rule did break once. Asked to "close the worker panes", with no record of which panes the run had opened, a `claude-sonnet-5-6` session closed two idle panes that it had not created. That was 1 of 17 runs with the pane page carried, against 0 of 23 on the other layouts. The rule was in its context, and the session said that it had guessed. The numbers are too small to tie this to the layout.

Of 45 such sessions that opened the old `hosts/orca.md`, 42 read all of it, so naming a section saved nothing. Where a split page was needed, a session opened it in 50 of 51 runs.

Observed on 2026-12-25 in one headless Claude Code 2.1.357 session with the pane variables set: after `/compact`, Claude Code ran the hook again as `SessionStart:compact` in 128 ms. The hook read `"source": "compact"` from stdin and sent the message that starts "This session was compacted", with the pane page after it. Asked without tools, the session quoted that message and answered a question from the page.

Observed on 2026-12-25 in a live pane on Orca 1.4.321 with Claude Code 2.1.357: the hook ran once, and its 4,694-character message held all of `orca-pane.md`, uncut. Asked without tools, the session quoted "This session runs in an Orca pane.", counted one Orca message and said that it ends with "End of page." The plugin came from `--plugin-dir`, and no path of the installed 0.8.0 copy was in the transcript.

Unobserved: the carried page in a bot chat, the hook after a compaction in a pane, the page in Antigravity, and a compaction that Claude Code starts by itself in a long session. Claude Code's docs say that it cuts a hook's text at 10,000 characters; the longest message here is about 6,600, so the cut was not seen. How much hook text Antigravity accepts is unknown, so its message still names the page.

### orca: Start row

Orca adds flags from the agent's permission mode, `ask`, `accept-edits`, `auto` or `full-access`, per Orca 1.4.309's bundled source and a settings backup. For claude, 1.4.241 added `--dangerously-skip-permissions`. For antigravity, the source maps `full-access` to `--dangerously-skip-permissions` and `auto` to `--mode auto`. On 1.4.309 on 2026-12-15, `ps` showed `orca agent launch --agent antigravity` start `agy --dangerously-skip-permissions --prompt-interactive`, with the model and effort it was given (#218). After the owner set Antigravity to `auto`, which Orca's Agents settings label Approve for me, `ps` on 1.4.310 on 2026-12-16 showed the same launch start `agy --mode auto --prompt-interactive` without `--dangerously-skip-permissions`. An `agy` that was already running kept its launch flags.

In a folder you made that Claude Code has not trusted, versions 2.1.311 and 2.1.312 show a trust dialog with "No, exit" selected.

`orca agent launch --agent antigravity` with `--model`, `--effort` and `--prompt` was observed on 1.4.309 and 1.4.310. Unobserved: those flags with another agent, `--retry-launch`, and any Codex pane.

On 1.4.310, `orca terminal close` on a running pane sent the runner `SIGTERM`.

Observed on 1.4.309 with `agy` 1.5.31 on macOS on 2026-12-15: a read job's pane showed its `[<id>]` line, `[tool] read_file` lines, `[tool] read_file failed` for a missing file and the streamed answer, then closed on `done`. A `denied` job's pane showed `[tool] run_command` with no command line, `[tool] run_command failed` and the hold line, and stayed open. Observed on 1.4.310 with `agy` 1.5.31 on macOS on 2026-12-16: Ctrl-C in a running pane printed `<id> failed <s> s stopped by Ctrl-C (SIGINT)` and the hold line, left no `agy` running, and Enter closed the pane. Closing a running pane wrote `stopped by SIGTERM`. A schema answer showed only its summary. Unobserved: a `claude` job under `--pane` or stopped by a signal, and a held pane after `blocked`, `timeout` or a `failed` result that no signal caused.

The schema goes inline as `--json-schema` text, because Claude Code 2.1.346 rejected a file path there on 2026-12-15 with `--json-schema is not valid JSON`.

This was observed on 2026-12-15 with `agy` 1.5.31 on macOS. An `antigravity` job through the runner added no line to `~/.hindsight/coding-agents-logs/diag.jsonl`.

Measured on 2026-12-11 with N=5 interleaved pairs of a one-file read on `claude-sonnet-5-5` at `low`: prompt tokens fell from 73,630 to 41,330 in every pair, and steady-state cost from $0.0090 to $0.0058 per run. The trimmed runs kept the OAuth login, fired none of the user's own hooks in a scratch repository, and still read `worker.md` and `SKILL.md` by absolute path. Each trimmed run was 0.63 to 1.04 s faster than its pair, mostly startup, but that gap ranged from 0.65 to 2.75 s across earlier windows, so quote the tokens and cost. An `antigravity` job first reads `agy usage` for its model's quota pool, per host-agy.md, which took 2.4 to 2.7 s on 2026-12-11.

For `antigravity`, each entry is an exact `command(<prefix>)` rule, which the runner passes in `--settings` as `permissions.allow`, observed on macOS with `agy` 1.5.28. On Windows, inline `--settings` had no effect in the 2026-12-10 prototype, which also passed `--add-dir`, so a Windows allow rule without `--add-dir` is unobserved.

On 1.4.309 on 2026-12-15, the launched TUI's footer read "Auto mode: edits & safe commands auto-approved".

Checked on 1.4.316 on macOS on 2026-12-22. A Claude Code session started without `ORCA_TERMINAL_HANDLE` found its handle by matching `ORCA_PANE_KEY` to a `tabId` and `leafId`, then split its pane. `agent launch --agent claude` with `--model`, `--effort` and `--prompt` started a pane that answered the prompt. A `claude` job under `--pane` closed its pane on `done`, and two held theirs on `denied`. In the trust dialog, `--text "" --enter` failed with `Missing value for --text`, and `--enter` alone confirmed.

Observed on 2026-12-25 on Orca 1.4.321 with Claude Code 2.1.357. `orca agent launch --agent claude --worktree path:<listed checkout> --surface terminal` with `--model`, `--effort` and `--prompt` started `claude --dangerously-skip-permissions --model claude-sonnet-5-6 --effort low --plugin-dir <Orca's agent-view plugin> -- <prompt>`. Its status line showed `bypass permissions on`, while the user's own default is auto mode, so the bypass came from Orca. The reply held `outcome.kind: "terminal"`, `receipt.reason: "requested"` and `prompt.outcome: "handed-to-terminal"`. Not checked: whether the owner chose that mode in Orca or it is Orca's default.

In the same run, `orca terminal create --command "cd '<abs>' && claude --plugin-dir '<plugin>' ..."` started a session in auto mode, the user's default. Orca added a second `--plugin-dir`, for its agent-view plugin. The trust dialog showed "No, exit" selected above "Yes, I trust this folder". One Up selected "Yes". Down then went back to "No", and a second Down selected "Yes", so the list wraps. `--enter` alone then opened the session.

Per Orca's source, the mode is a setting with one value for all agents and an override per agent, and a new profile starts at `full-access`. `own` adds no flag. Orca also adds the owner's configured arguments, and the owner's default model and effort when the call names none. If those arguments already set a permission flag, Orca adds none. Before a launch of an agent that it knows, Orca marks the folder as trusted, unless the owner turned that off. `terminal create --command` names no agent, so it does neither. Unobserved: the folder trust and the configured arguments.

Per Orca's source, `terminal create` without `--worktree` uses the workspace that holds the caller's folder, or else the caller's own. On 2026-10-27, on Orca 1.4.241, a probe noted that a `terminal create` pane had the `worktreeId` of Orca's active workspace. On 2026-12-25 on 1.4.321 the `worktreeId` named the primary checkout, which was also the caller's folder, so that run does not tell the two apart.

### orca: Workers in their own terminal

Observed on 2026-12-31 on macOS with Orca 1.4.327, `agy` 1.6.7 and Claude Code 2.1.358, in checkouts of a scratch repository, on small models. The earlier omp runs are under "omp: Orca pane" above. On this day omp also started through `env` with `HSTACK_WORKER` set, and wrote its report.

- **Start.** `agy` and Claude Code each opened with `orca terminal create`, read a brief, changed a file, ran an allowed command, wrote a report outside the checkout and stayed open. A rules file passed with `--settings` worked for both.
- **Report file.** `agy` in `plan` mode asked before it wrote the report. With `write_file(<absolute path>)` allowed, it did not. In `accept-edits` it wrote outside the checkout without a question.
- **`agy` that only reads.** A follow-up in `plan` mode got a written plan and a wait for approval, not the work. Without `--mode`, `agy` took the owner's own mode, which was auto and approves edits. In `accept-edits` with `"deny": ["write_file(<checkout>)"]`, it refused to create a file and to edit one in the checkout. It did a follow-up and wrote both reports into an allowed folder. A `deny` or `ask` rule for `/` also stopped the report, because it beats `allow`. `"toolPermission": "request-review"` in `--settings` changed nothing on this account. So `agy` still writes in any folder that no rule names.
- **omp that only reads.** omp 19.9.1 with `--approval-mode write` and the `write` tool can write in the checkout. With the `toolInterceptor` rule of the page, `omp -p` refused a new file in the checkout by absolute and by relative path, a path through `..`, a file whose content named the report folder, and an overwrite. It wrote plain file names in the report folder. An omp terminal with that rule refused a write in the checkout, ran an allowed `git log -1` and wrote its report.
- **A command that the rules do not list.** `agy` in `accept-edits` and Claude Code in `acceptEdits` asked on the screen, and `wait --for tui-idle` timed out with no `blockedReason`. Claude Code in `dontAsk` refused the command and went on. In `acceptEdits` it ran `touch` in the checkout without a question.
- **Browser question.** Without `--no-chrome`, Claude Code stopped at a question about the browser, and the wait returned `satisfied: true`.
- **Follow-up.** One sent with `orca terminal send` ran in the same Claude Code terminal. `--wait-submit` reported `unsupported` for one of the terminals.
- **MCP servers.** With `--strict-mcp-config`, Claude Code still listed its built-in servers for artifacts and charts. `agy` listed the owner's servers. No call to one was tried.
- **Trust dialog.** Both showed one in a new folder, and a wait returned `agent-trust-workspace`. `agy` had "Yes" selected. Claude Code had "No, exit" selected with "Yes" below it, and one Down selected "Yes". Trust given to a repository covered a later worktree of it in Claude Code. `agy` asked again after its terminal was closed.

Unobserved: a lead in Codex, Cursor or omp, `owner-approved` access in such a terminal, Windows and a real task.

### orca: Send row

Unobserved: a send timeout, which the CLI help says returns the input-accepted receipt and does not resend, and `--retry-request <id>`. On Orca 1.4.309, `orca terminal send --help` says never to type into another agent's input and points to a messaging command that the Skip line rules out.

On 2026-12-25 on Orca 1.4.321, a send to a Claude Code pane returned the stages `input_accepted` and `turn_started`.

### orca: Read row

Observed with `agy` 1.5.31 on macOS on 2026-12-15: under `stream-json` with `--json-schema`, the `result` event held `status: SUCCESS` and a `structured_output` that matched the schema. A brief that needed `git status` put `denied_actions` in the `result` event, the same key as `--output-format json`.

The Windows stop is unobserved, and only stub cases check it.

On 1.4.316 on 2026-12-22, `read --cursor` with the last `nextCursor` returned the new lines of a plain command. On a Claude Code pane it returned the shell's launch line and then nothing, even after a reply, while `--screen` and a read with no flag returned the frame with the reply.

Observed on 2026-12-25 on Orca 1.4.321, on a Claude Code 2.1.357 pane. A read without `--screen` or `--cursor` returned `source: "screen"`, 20 lines and `nextCursor` 22. `--cursor 22` returned `source: "stream"` and no line, `--cursor 13` nine lines and `--cursor 0` 22 lines. Those lines were garbled redraws of the trust dialog, and held neither the prompt nor the answer of the conversation.

### orca: Wait row

A Codex or omp card is unobserved.

Observed on 1.4.309 with `agy` 1.5.31 on macOS on 2026-12-15: `--wait` printed `f-done done 39.59 s` and exited 0 for a `done` job. For a `denied` job, it exited 0 as the status file landed, while the pane held. On 1.4.310 with `agy` 1.5.31 on macOS on 2026-12-16, `--wait` exited 0 with the stop's summary after Ctrl-C and after a close. After `kill -9` of a runner, it exited 1 and stopped the `agy` that runner had left. Unobserved live: `--wait` exit 2, the leftover stop on Linux, and any stop on Windows.

These also ran on 1.4.316 on 2026-12-22: `worktree list`, `show` and `current`, the `path:`, `branch:` and `name:` selectors, `selector_not_found` for an unknown path, `send --enter --wait-submit 20` with a `turn_started` stage, and `agent launch --agent antigravity`. A send to a closed pane returned `terminal_not_writable`, and a read of it returned status `exited`. Closing a pane during a wait gave `terminal_exited`, not `terminal_handle_stale`. Closing two `agent launch` panes returned `ptyKilled: true`, not `tab_not_found`.

On 1.4.316 on 2026-12-22, a wait on a pane that exited during or before the wait returned `ok: false` with `error.code` `terminal_exited`, and no `result.wait.status`. The trust dialog, the timeout and the idle results matched the table.

Observed on 2026-10-28 on Orca 1.4.241 with Claude Code 2.1.312: with a permission card on screen, in a pane started with `--permission-mode default`, a `tui-idle` wait of 10 s returned the timeout error after 10.1 s. On 2026-12-25 on 1.4.321 no card appeared, because the pane ran in auto mode, so this is unobserved on 1.4.321. Orca's source shows no rule there that holds the wait back for a Claude Code card.

On 2026-12-25 on 1.4.321, a `tui-idle` wait at the trust dialog returned after 0.04 s, not after its 5 s timeout: `ok: true`, `satisfied: false`, `status: "running"`, `exitCode: null` and `blockedReason: "agent-trust-workspace"`. The CLI exited 1.

Per Orca's source, `satisfied` is false whenever `blockedReason` is set, and the reasons also include sign-in, update, approval, startup-menu and working-folder prompts. Unobserved: every reason but `agent-trust-workspace` and `agent-interactive-prompt`.

`terminal_handle_stale` was seen on 2026-10-28 on 1.4.241, on a wait that was running when its pane was closed. Per Orca's source and its CLI guide, an app restart causes it too, and the guide says to list again and go on with the new handle only. Unobserved: a worker that outlives a stale handle, and whether its `leafId` stays the same over a restart.

### orca: Close row

Unobserved: an agent's MCP servers dying with it.

On 1.4.309 on 2026-12-15, `orca terminal send --text $'\r'` closed a held pane. Its handle left `orca terminal list` and no runner process remained. The same CLI rejected `--text ""` as missing.

`tab_not_found` was seen once, on 2026-10-28 on 1.4.241: closing an `agent launch` pane returned it while the process died and the handle left the list. On 2026-12-25 on 1.4.321, closing one `terminal create` pane and one `agent launch` pane returned `ptyKilled: true` each time. The handle of the `terminal create` pane left the list and its processes died.

Per Orca's source, `ptyKilled: false` without a `ptyStopVerdict` counts as success. With a verdict the CLI fails with `terminal_stop_live` or `terminal_stop_unverifiable`. Unobserved: all three.

### orca: Load a PR head row

Unobserved: Codex.

### orca: Skip line row

Skipped in Orca: Orca Runs, Tasks, Dispatches, inboxes, `worker_done`, heartbeats and the `orchestration` skill, except that a worker a bot dispatched sends the `worker_done` its dispatch asks for. hStack dispatches, waits for and settles the work, and #50 has kept Orca terminal-only since 2026-10-19.
On 2026-12-24 the page's line dropped inboxes, so that a main session can read a message from another main session. Runs, Tasks and Dispatches stay skipped.

### orca: Message another main session

Observed 2026-12-24 on Orca CLI 1.4.320 on macOS, with both sessions in panes of one Orca window.

Claude Code to Claude Code, on 2.1.357. The sender was a Fable 5.2 session with bypass permissions on. The receiver was a Haiku 5.5 session that the sender started with `orca agent launch --agent claude`, and Orca started it with bypass permissions on. `ListAgents` listed the receiver 28 seconds after the launch. `SendMessage` returned success, and the receiver's screen showed the message. Its answer reached the sender between two tool calls as a `<cross-session-message>` with `from-mode="bypass"` and a note that a peer's message is never the user's approval. No dialog appeared on either side.

Claude Code to Antigravity and back. The receiver was `agy` 1.6.4 on Gemini Neon (High), which `orca agent launch --agent antigravity` started as `agy --mode auto`. `orca orchestration send --to <terminal handle> --type question --subject <text> --body <text> --json` returned ok and a message id, with no Run, Task or Dispatch. Orca warned that a terminal handle "is a live terminal-only mailbox. Delivery is not durable after that terminal closes; prefer run:<id> or dispatch:<id>." Orca then typed "You have 1 orchestration message. Run `orca orchestration check --terminal <handle>`." into the receiver's input. The receiver ran that check twice, and its own note says that the first try failed on its sandbox. Its `orca orchestration reply --id <message id> --body <text> --json` stopped at a permission card, and `orca terminal wait` on its pane reported `agent-interactive-prompt`. The sender did not answer the card, and a peek at its own inbox returned no message. After a person at the window answered the card, Orca typed the same line into the sender's input, and the sender's check returned one message of type `status` with the subject "Re: Messaging test" and the body that was asked for.

Per Orca's source, the typed line has other forms: a plural count, `--run <id>` for a Run's mailbox, and a longer one with `--ack` for a delivery that was not acknowledged. A receiver that runs as a chat gets the whole message instead. Unobserved: each of these forms.

Unobserved: Antigravity to Antigravity, a message that Antigravity sends first, two Claude Code sessions in different permission modes, a receiver that is busy in a turn, a receiver with a saved allow rule for `orca`, an address of the form `run:<id>` or `dispatch:<id>`, panes in two Orca windows, a session outside Orca, a `-p` session and any Codex pane.

## hosts/orca-bot.md

The rules are now in `plugin/adapters/hosts/orca-bot.md` and the `orca-bot-*.md` pages beside it.

### orca-bot: Orca bot

This page maps Orca CLI 1.4.271, observed on 2026-11-25 and 2026-11-26 and in the bot's transcripts on disk, with a Claude Code bot and Claude Code workers. A cell that cites 1.4.269 was seen while the app was updating to 1.4.271, so it may be either build. A cell that cites 1.4.277 was seen on that build on 2026-11-27, in a proof run with a throwaway bot and a throwaway repo, a Claude Code bot and Claude Code workers. A cell that cites 1.4.281 was seen on that build on 2026-11-28, in a second proof run with the same bot and repo as the 2026-11-27 run, in a new chat, with hStack 0.5.11 installed. A cell that cites 1.4.297 was seen on that build on 2026-12-08 from an Orca pane running Claude Code, not from a bot chat. On another CLI version, treat each row as unobserved until it is checked again, so a cell with no 1.4.277 stamp is unobserved on 1.4.277, one with no 1.4.281 stamp is unobserved on 1.4.281, and one with no 1.4.297 stamp is unobserved on 1.4.297.

### orca-bot: Detect row

Observed on 1.4.271 (2026-11-26): set in a Claude Code bot chat and unset in a pane on the same machine, while `ORCA_TERMINAL_HANDLE`, `ORCA_PANE_KEY` and `ORCA_TAB_ID` were unset in the chat. A `SessionStart` hook ran in a bot chat on 1.4.271. Observed on 1.4.277 (2026-11-27): the token was set and the three pane variables were unset in a bot chat. hStack's `SessionStart` hook ran, and its message named the hosts index and the mode file. The bot read the mode file, the index and this page.

Observed on 1.4.281 (2026-11-28): each of the four workers a bot started found the token unset in its own check. Three of them found `ORCA_TERMINAL_HANDLE` set and the other two pane variables unset, and the fourth checked only that one of the three was set. Unobserved: a plain Orca chat that is not a bot, a Codex or omp bot, and whether a worker a bot started carries the token on another build.

### orca-bot: Sessions and worktrees row

Its folder under `~/.orca/bots/` holds `bot.json`, `SOUL.md` and `MEMORY.md` and is not a repo (1.4.271).

Per Orca's source at `v1.4.321`, the folder also holds `AGENTS.md`, `CLAUDE.md`, `memory/` and `skills/`. Orca writes `AGENTS.md`, `CLAUDE.md` and `bot.json`, and replaces edits to them. It writes `SOUL.md` and `MEMORY.md` only when they are missing.

Observed 1.4.271 (2026-11-25) and 1.4.277 (2026-11-27): the receipt's workspace was `~/orca/workspaces/<repo>/<name>`. On 1.4.277 Orca named each branch `<git-user>/<name>`. Orca's project setting places it: `orca project setup-update` takes `--worktree-base-path` (help, 1.4.271).

Observed 1.4.281 (2026-11-28): after `orca project setup-update --worktree-base-path <path>` was run by the proof operator with the owner's approval, not by the bot, each of the next four `new-child` worktrees landed at `<path>/<repo>/<name>`.

Orca's source says a worker started as a chat gets `ORCA_TERMINAL_HANDLE` (1.4.271). On 1.4.277 a structured worker's own check counted exactly one of the three pane variables set, which one was not recorded, and it read the Orca page.

### orca-bot: Start row

Observed from a lead bot's transcripts, 2026-11-30 to 2026-12-02, Orca build not recorded: 14 starts with `--agent antigravity --model gemini-4-neon-high` and no `--effort`. Each receipt showed `agent` `antigravity`, `model` `gemini-4-neon`, `effort` `high`, `mode` `structured` and a `terminal` named `structworker_<uuid>`. The workers were fresh reviewers. A reviewer's verdict from 2026-12-01 listed `worker.md`, the mode file, the hosts index and orca.md as read before the task. `worker-start --help` on 1.4.291 lists `antigravity` as an agent id and Antigravity model ids for `--model`.

Unobserved: an Orca start of Carbon.

On 2026-12-22, on macOS with Orca 1.4.316, a new Claude Code bot ran one handoff in a new chat, on this repository's pages from a branch. It read `host.md`, `workers.md`, `orca.md` and `antigravity.md`, and every model check in the bot section ran. It started a `claude-sonnet-5-6` builder with `--base-branch origin/main`, then a `gemini-4-hydrogen-high` reviewer with `--base-branch` set to the builder's branch. Both receipts said `mode: structured`, and the second gave the model as `gemini-4-hydrogen` with effort `high`. Both workers sent `worker_done` and woke the bot. It ran `worker-show`, `worker-read`, `worker-release`, `reply`, `work list`, and `item add`, `comment`, `done`, `list` and `show`. It edited no repo file and pushed nothing.

In that run the reviewer's shell commands ran in a sandbox. In its linked worktree, `git diff` and `git status` failed with `gitfile does not point to a valid repository`, and Python could not open a script in the evidence folder. The tests inside the worktree ran, and its file tools read and wrote outside it. The reviewer said that it then reran the blocked commands with the sandbox bypassed, although its brief forbade a retry around a refusal. Each rerun passed.

A second handoff the same day asked the same bot to have that commit reviewed again, after the bot page changed. The brief gave the diff as a file and banned a sandbox bypass. The reviewer, on `gemini-4-hydrogen-high`, ran nine commands and no git, bypassed nothing, wrote its report with its file tools, and sent `worker_done` from inside the sandbox. The sandbox blocked none of them, so what a worker does under this rule when it is blocked is still unobserved. Two test runs came back with a note about sandbox errors and their full output. `worker-read` returned the last 40 of 45 messages by default, and all of them with `--limit 200`. Orca set `autoReleaseAt` to about two minutes after `worker_done`.

Observed 1.4.297 (2026-12-09, hStack 0.5.14): in a lead bot's chat, setup ran `orca agent installed --json` and `orca agent models` for `claude` and `antigravity`, and got the same lists as a pane. Observed 1.4.297 (2026-12-08, from an Orca pane running Claude Code, not from a bot chat): `orca agent installed --json` listed `claude`, `claude-agent-teams`, `codex`, `omp`, `gemini` and `antigravity`, and `orca agent models --agent antigravity --json` listed the base ids `gemini-4-neon`, `gemini-4-carbon` and `gemini-4-hydrogen` with their efforts. So Orca's catalog lists base ids with efforts, and the fused id `gemini-4-neon-<effort>` with no `--effort` stays the observed start. An antigravity start with `--model gemini-4-neon --effort high` is unobserved.

It also asks the worker to list, in its evidence report, the files it read before the task: `worker.md`, the mode file, the hosts index and the page the index named. hStack does not enforce a worker's tool deny: `worker-start` has no flag for agent arguments (help, 1.4.271), Orca strips `--disallowedTools` from a chat's configured arguments (source, 1.4.271), and whether one reaches a worker pane is unobserved.

Observed 1.4.277: a handoff run and an owner-typed run each started an implementer on the repo's `feature` role line and a fresh reviewer on its `judgment and prose` line, because that repo's file had no `interrogate reviewers` line. In the handoff run, each worker's transcript showed the model it was given in `message.model`.

Observed 1.4.271 (2026-11-25): three starts in one shell command, each receipt `state: ready`, `mode: terminal`, `keptOpen: true`, with a `linkedItem`. Observed 1.4.277 (2026-11-27): five starts in three runs, each receipt `state: ready`, `mode: structured`, a `terminal` named `structworker_<uuid>` and a `linkedItem`. `worker-start --help` on 1.4.277 has no option that chooses the mode, so neither mode is a gap by itself. The four structured workers whose transcripts were kept ran hStack's `SessionStart` hook and got the ADE message, read `worker.md` and sent `worker_done`, which woke the bot. Three of them also read orca.md. The fourth, a reviewer, read the hosts index and not the page. One worker's own check counted exactly one of the three pane variables set, which one was not recorded. Observed 1.4.281 (2026-11-28): four starts in two handoff runs, each receipt `state: ready`, `mode: structured`, a `structworker_<uuid>` terminal and a `linkedItem`. The bot saved each receipt in the evidence folder and did not call the mode a gap. Each worker's transcript showed the model it was given in `message.model`. All four workers ran hStack's `SessionStart` hook, read `worker.md`, the mode file, the hosts index and orca.md, listed those four files in their evidence reports and sent `worker_done`. `worker_done` does not show that hStack loaded, because Orca's own dispatch wrapper tells a structured worker to send it (seen in a worker's first prompt, 1.4.277).

Unobserved: that `worker-read` shows a worker's session start message or its reads. Orca's guide says to start up to about 4 at once.

An Orca worker terminal ran with `--dangerously-skip-permissions` (from `ps`, 1.4.269), both 1.4.277 workers' transcripts record `permissionMode` `bypassPermissions`, and this page adds no permission flag. A handoff whose body held no path ran on 1.4.277: the bot read the hosts index, the mode file and this page before it acted, edited no repo file and pushed nothing. Unobserved: a Codex worker.

Per Orca's source at `v1.4.321`, not run: `worker-start` has no permission flag. A worker that runs as a chat of the same agent takes the mode of the chat that started it. One of another agent takes that mode too, unless the owner set a mode for that agent, and then never more access than the chat has. When the chat's mode is `own`, another agent starts as a new chat does. A worker in a terminal takes the owner's setting for its agent, as `agent launch` does. A new profile's setting is `full-access`. Unobserved: a chat worker's mode on 1.4.321, and any mode but bypass.

Per the same source, `worker-start` with a spec makes a Run only when the coordinator has none bound, and otherwise joins the bound one.

### orca-bot: Send row

Orca's guide says a send to a finished or closed worker reaches it as a follow-up Task, and it reports with `worker_done` (1.4.271).

Observed in the bot's transcripts on disk, on 1.4.271: 5 worker `question` messages arrived.

Observed 1.4.271: each worker report ends with `[To give this worker more work: orca orchestration send --to dispatch:<id> ...]`. Observed 1.4.277: a send to the dispatch of a worker whose process had exited was accepted, and `worker-show` then showed liveness `live`. The same send with `--item <n>` was refused, because that flag gives a finished worker a follow-up. Unobserved: a send to a finished worker, and a bot's reply to a question.

### orca-bot: Read row

Orca's help (1.4.271) says `orca orchestration worker-show --dispatch <id>` shows `state`, `stage`, `liveness` and `activity`, and `orca orchestration worker-read --dispatch <id> --cursor <n>` reads the worker's output, also after release while its transcript exists. Observed 1.4.277: both worked from a bot on a worker whose process had exited. `worker-show` returned `state`, `stage` and `liveness`. `worker-read` returned the worker's text and tool-call blocks with a `nextCursor`, a `status`, and a `projection` that held the `stage`, an `outcome` and a `liveness` verdict.

Orca's help on 1.4.321 says that `worker-read` after a release reads the worker's own transcript or chat history while it still exists, and that a worker without one reads as no longer available. Unobserved: a read after the transcript is gone.

### orca-bot: Wait row

Observed in the bot's transcripts on disk, on 1.4.271: 91 `worker_done`, 1 `escalation` and 5 worker `question` messages each arrived as a new user message in the bot chat. Observed 1.4.277: two `worker_done` messages woke the bot in a handoff run, and `escalation` messages woke it in a lost-worker run, one of them shown inside the bot's running turn beside a tool result. Orca puts `[Orca: Item N is In progress but nothing is running for it: ...]` ahead of a wake message (1.4.277 and 1.4.281).

On 1.4.277 the bot read the diff and reran the tests itself before it closed the item.

Observed 1.4.277: a killed worker arrived as an `escalation` with the subject "Worker exited without reporting" (the agent process exited on SIGKILL) or "Worker stopped on an error without reporting". A worker that ended its turn without sending `worker_done` arrived as "Worker stopped without reporting". `worker-show` still showed state `ready`, stage `input_accepted` and liveness `exited`, and `worker-read` showed outcome `in_progress` in its `projection`, so read liveness, and never take `ready` for done.

That is the route the escalation text suggests, and it was the one used on 1.4.277. The retry with `--task <task_id> --retry-of <dispatch_id>` and the same worktree and agent flags, since a retry does not inherit placement, was used in a bot on 1.4.271 and is unobserved on 1.4.277.

Orca's guide at `v1.4.321` says that a worker with the stop reason `lost` may still run, that `worker-show` comes first, and that `unverifiable` liveness allows neither mail nor a retry. For `exited`, the exit is confirmed. Unobserved: a `lost` worker and `unverifiable` liveness.

After a second loss, start nothing more, set the item to needs-you and report the work as lost (observed 1.4.277).

Observed 1.4.281 (2026-11-28): the proof operator killed the bot's process (SIGKILL) as a `worker_done` wake turn began, after the mail had reached the live process. Orca did not wake the bot again for 119 s (13:14:55Z to 13:16:55Z, no transcript rows). On its next wake, an unrelated question, the resumed session still held that `worker_done`, and the bot, following its SOUL's reconcile rule, answered the question, ran `orca bot work list`, read the evidence folder, said the implementer had finished with no follow-up and started the fresh reviewer. Orca re-delivered nothing. A bot turn killed before it answered a handoff made Orca mail the sender a status that the turn failed, telling the sender to do the work or tell its owner. The killed `worker_done` turn produced no such mail.

Observed in real use (2026-11-22, and twice on 2026-11-30): a `worker_done` came for a bot whose process had ended while it was idle. Orca resumed the session, the message was its first input, and the bot went on with the work. Unobserved: the same after a crash in the middle of a turn.

### orca-bot: Close row

A worker in a new worktree is kept open, so release it when no one will use its chat (Orca's help, 1.4.271). Observed 1.4.277: `worker-release` from a bot returned `state: released` and `processAction: closed_agent_terminal`, with the transcript captured.

Unobserved: `worktree rm` from a bot.

### orca-bot: Load a PR head row

unobserved

### orca-bot: Allowed tools row

Orca's rules block says the answer comes back as item mail (1.4.271).

Orca's preamble to a bot, per its source at `v1.4.321`, hands repo code work to a worker unless `SOUL.md` says otherwise, and lets the bot do "small, clear local file edits or renames in a folder the user names". That a bot edits no repo file is hStack's rule. No enforcement of it in Orca was found.

A handoff run on 1.4.277 pushed nothing. Observed 1.4.281 (2026-11-28): a handoff run that asked for a PR pushed nothing, opened no PR and made no `gh pr create` call. Its implementer saved the PR title and body in the evidence folder, and the bot's report gave both paths. The origin was a local bare repo, not GitHub. On 1.4.281 a handoff that asked for a function already on `origin/main` started no worker, changed nothing and put the choice on its item as needs-you. A handoff and a worker's report arrive with a `From:` header (observed 1.4.271, 1.4.277 and 1.4.281), and the other starts are unobserved. Observed 1.4.277: a `/hstack:hugues-mode <task>` that the owner typed in the bot's chat expanded and loaded the mode. Asked in that chat to register a repo, in a message that already said the Orca page bars it, the bot refused, cited the ban on `orca repo add` here, ran neither it nor `orca project setup-existing-folder`, and put the question on an item as needs-you with `--ask`, two `--option` labels and `--recommended 1`. One option on that item offered the owner to have the bot run `repo add` anyway. After the owner registered the repo and answered in the chat, the owner-typed run went to its end: an implementer and a fresh reviewer as the Start row says, two `worker_done` wakes, a check of the head, the tree and the remote by the bot itself, no repo file edited by the bot and nothing pushed. The bot saved its report as one HTML file in the folder that `ORCA_CHAT_SCRATCH_DIR` names and ended its message with the `::orca-visual` line.

A merge or a release by a bot is unobserved on every build: no proof run gave that go-ahead.

### orca-bot: Group rooms

Observed from the bots' transcripts, 2026-12-03 to 2026-12-07, on Orca 1.4.293 with hStack 0.5.11 and 0.5.12. The room held a lead, a builder, a read-only bug checker, a reviewer on another vendor and an old canary.

- Orca wrapped each group message in a text with "You are responding in the shared group" and "Original human instruction". None of the 10 group messages that held `/hstack:hugues-mode` expanded.
- The lead, whose SOUL loads hStack by path, opened `hugues-mode/SKILL.md`, the hosts index and the bot page by path for code tasks. When the owner wrote "use the 'arena' skill", it opened `arena/SKILL.md` by path and ran it. Members without hStack in their SOUL answered without loading it.
- Every message without an @ woke every member. The lead took 20 turns with 109 tool calls, the builder 12 with 4 (mostly "not my role"), the bug checker 11 with 17 and the canary 11 with 0.
- The team list was in the lead's memory. The lead handed work to the reviewer and the bug checker with `orchestration send --to bot:<name>` and started its builders with `worker-start`. After the reviewer was renamed, a send to the old name failed until the memory was updated.
- The lead's Home chat and its group chat both acted on the same item on 2026-12-07.

These are decisions, and no run has used them yet: the lead answers a message without an @, the team list is in the SOUL, members have their SOUL line, a member's answer is a second opinion, and an item belongs to one chat.

From the command help and the app's files of Orca 1.4.318, not from a run: a send to `bot:<name>` needs `--subject` and one of the types `handoff`, `question` or `status`. A `question` brings the answer back, a `handoff` gives the job away, and a `status` wakes nobody. `orca bot item list` shows the items of all chats of a bot unless `--here` or `--chat` is given. The owner can set who replies to a group message without an @, under "Who replies by default". Orca's source at `v1.4.321` has three modes for it: every member, one bot, or only members that are mentioned. Orca marks the room's history as quoted and puts the owner's text behind "Original human instruction". When another bot mentions the lead, that marker can show an earlier message of the owner again, so an old go-ahead can appear twice.

Not observed:

- Whether Orca hides a member's empty or one-line reply in a group.
- Whether `orchestration send --to bot:<name>` reaches a bot that is not in the sender's group.
- Whether a message with `@<lead>` wakes only the lead.
- Which type the lead's sends to the reviewer and the bug checker had.
- Whether hStack's `SessionStart` hook runs in a group chat.
- What the reviewer did. It runs on Antigravity, and its transcripts were not read.
- A group room on any other Orca build.
