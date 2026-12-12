# hStack 0.5.16

## What's new

Version 0.5.16 moves the pin from upstream 0.15.48 (`9e278fe4`) to 0.15.51
(`aa9d1dfe`). It adds a headless worker runner and a Claude Code
`SubagentStart` hook, and it lets a lead Orca bot merge and release on the
owner's word. Upstream added 89 files, changed 13 and removed none, and the
ledger grew from 554 to 643 rows. The skill count goes from 64 to 65, and 64 of
them are user-only. The 22 generic playbooks, the four mobile playbooks and the
two agents are unchanged in number. The native build and test helpers are
unchanged.

- **A headless worker runner (#201).** `plugin/adapters/worker.py` runs one
  Claude Code or Antigravity worker from a `job.json`, then exits. The
  [Orca page](../plugin/adapters/hosts/orca.md) adds it as a headless lane. The
  coordinator starts the runner with `orca terminal create`, waits for the pane
  to exit and reads `<id>.status.json`. The runner builds the `claude -p` or
  `agy -p` command from its own table, so there is no trust dialog and no send.
  It reports each run as `done`, `blocked`, `denied`, `failed` or `timeout`. An
  `agy` `SUCCESS` that denied a tool reads `denied`, which closes #195.
  Antigravity never gets `--add-dir` or `--mode auto`, and an `allow` list
  reaches `agy` as one `--settings` object. The runner sits beside
  `native_exec.py`, so `host_tools.py` still loads only its four read-only
  runtime modules.
- **A trimmed Claude Code start (#201).** A `claude` job passes
  `--setting-sources project --strict-mcp-config` and an `--mcp-config` file
  with no servers. It keeps `--plugin-dir` and never passes `--bare`. The runner
  deletes the file afterwards. `trim_claude: false` keeps the user's full setup.
  On 2026-12-11, in five interleaved pairs of a one-file read on
  `claude-sonnet-5-5` at `low`, prompt tokens fell from 73,630 to 41,330 in
  every pair. Steady-state cost fell from $0.0090 to $0.0058 per run.
- **An empty `agy` quota pool skips the worker (#201).** Before any turn, an
  `antigravity` job reads `agy usage` for its model's pool. When a bucket of
  that pool is at 0, the job returns `blocked` and names the bucket and its
  reset time. An unreadable usage check never blocks. `skip_quota_check: true`
  turns the check off for one job.
  `python3 <plugin>/adapters/worker.py --check-quota <model id>` prints the
  verdict as JSON. [host-agy.md](../plugin/adapters/host-agy.md) records the
  `agy usage` schema and the Workers line wording.
- **The `SubagentStart` hook (#201).** In Claude Code,
  `plugin/hooks/subagent-start.sh` runs when an `hstack:hugues-agent` or
  `hugues-agent` subagent starts. It tells the subagent to read `worker.md`
  before anything else, then the hugues-mode `SKILL.md` in full. It prints
  nothing for any other agent, and nothing without `CLAUDE_PLUGIN_ROOT` or
  `python3`. The written kickoff rule in hugues-mode stays.
  [ADR 0009](adr/0009-a-subagent-start-hook-hands-hugues-agent-the-operator-rules.md)
  records the decision. Google Antigravity reads the root `hooks.json`, which
  has no such entry, so an Antigravity `hugues-agent` still depends on the
  kickoff rule.
- **The Antigravity hook names pages (#201).** In Antigravity, `host-detect.sh`
  now names the
  [Google Antigravity page](../plugin/adapters/hosts/antigravity.md) instead of
  the hosts index. It also names the Orca page in an Orca pane, and the Orca bot
  page in an Orca bot chat. In a bot chat it tells the session to read the
  hugues-mode skill in full before any code task. The Claude Code message still
  names the hosts index.
  [ADR 0004](adr/0004-adapters-for-ades-and-agents.md) records the change.
- **A lead Orca bot may merge and release (#202).** A lead bot pushes, opens a
  PR, merges a PR or cuts a release only when the owner typed the go-ahead in
  the bot's own chat for that job. It merges or releases only after the
  independent check passed that exact head SHA, and it merges with
  `gh pr merge --match-head-commit <sha>`. A run started by a handoff, a
  schedule, an event or a webhook never pushes, opens a PR, merges or releases.
  Release-prep edits run in a worker's own worktree, because the bot edits no
  repo file. The [Orca bot page](../plugin/adapters/hosts/orca-bot.md), the
  [bot kit](orca-bots.md), the README and
  [ADR 0007](adr/0007-an-orca-bot-uses-supervised-workers-as-transport.md) carry
  the rule.
- **Upstream 0.15.51 (#203).** The new user-only `no-prose` skill audits
  agent-facing prose. It moves each rule that a check can enforce into code and
  prunes the rest by blinded ablation. hStack adds the host invocation contract
  and the Codex policy file, points its Eval link at hugues-mode, and names
  project rules and skills folders without tying them to one host. `statechart`
  now also reads a Lean 4 proof pinned to Lean `v4.34.1` and draws a lemma chart
  and a proof tree. Its compiler, tests and corpus ship byte for byte. The Eval
  playbook takes upstream's new text, which scales an eval to the change and
  adds controls such as preregistration, negative-control tasks, ablation and
  blinded pairs. Its dispatchers stay on `claude-opus-5-5` at `medium`.
  `hugues-help`, its recipes and guide chapters 6 and 9 take upstream's
  additions with hStack names. The
  [upstream delta](upstream/delta-9e278fe4-aa9d1dfe.md) gives each file's
  disposition.
- **The user guide (#204).** The
  [HTML user guide](hstack-user-guide.html) covers the changes above, with a
  Headless workers subsection in section 22, the hook in section 21, the
  `no-prose` and Lean 4 entries in the command reference and the Eval controls
  in section 24.

## Upgrade

Update the plugin in Claude Code, then restart the Claude Code process and start
fresh sessions. A process started before the update can keep loading its old
cache, and with it the old hooks. Check that the resolved payload reports
0.5.16.

```sh
claude plugin marketplace update hstack
claude plugin update hstack@hstack
```

In Codex, upgrade the marketplace and add the plugin again. Codex loads no
plugin hook, so neither hStack hook runs there.

```sh
codex plugin marketplace upgrade hstack
codex plugin add hstack@hstack
```

In Cursor, route A has no step of its own, because Cursor is expected to load
hStack from Claude Code's install. Route A is unobserved. For route B, copy the
plugin tree again, as in the
[0.5.8 upgrade](RELEASE-0.5.8.md#installing-in-cursor), then reload the window.

In Antigravity, run `agy plugin list` first. Whether `agy plugin install`
replaces an installed `hstack` copy is unobserved. If the list shows `hstack`,
whatever its source, remove it:

```sh
agy plugin uninstall hstack
```

Then install the release from GitHub:

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.5.16/plugin
```

A `.hstack/models.md` from an earlier setup keeps its role values. The file
format and the `# defaults: 4` marker are unchanged, so no setup rerun is
needed.

The Bun install key is unchanged from 0.5.15, because neither `package.json`
nor `bun.lock` in `hugues-mode/scripts/` changed.

To use `statechart` on a Lean 4 proof, install Lean `v4.34.1`. The skill looks
in `LEAN_SYSROOT`, then for `lean` and `lake` on `PATH`, then for a pinned
`mise` install, and exits 2 on any other version.

## Validation

Static checks establish source and wiring contracts only. They ran one at a time
at the release head on macOS, with Python 3.15.2.

| Static release check | Result | Scope |
|---|---|---|
| `python3 -m unittest discover -s tests` | PASS, 721 cases, none skipped | Current source, installed adapters, helper contracts and historical restoration driver. |
| `./scripts/check-plugin.sh` | PASS, 65 skills | Plugin layout, the five manifests, the Antigravity files, installed payload and the upstream-name guard. |
| `python3 scripts/check_core.py` | PASS, 643 archive files, 22 core playbooks | Canonical source and core workflow contracts. |
| `python3 scripts/upstream-diff.py check` | PASS, 643 ledger rows | Pinned upstream source and responsibility accounting. |
| `python3 scripts/check_whitespace.py` | PASS | Repository whitespace. |

The version check from the [Release workflow](../.github/workflows/release.yml)
also ran locally for 0.5.16. It found 0.5.16 in all five manifests, found this
file and found no `v0.5.16` tag on `origin`.

PR #201 adds 36 source cases. Thirty join `test_worker_runner` and drive the
runner through stub `claude` and `agy` executables. Six join
`test_host_adapters.SubagentStartHook` and run the hook script on a
`SubagentStart` event. PR #202 and PR #203 add none, so 721 top-level cases
collect. The [test accounting](TEST-COVERAGE.md) lists them.

These runs were observed on macOS on 2026-12-11.

- Observed: with Claude Code 2.1.337 in an Orca 1.4.300 pane,
  `claude -p --plugin-dir <head>/plugin` started an `hstack:hugues-agent`
  subagent. The stream showed the `SubagentStart` hook response, and the
  subagent quoted the hook's message. A plugin copy without the hook entry got
  `NONE`. ADR 0009 records the run.
- Observed: the headless lane on Orca 1.4.300 with Claude Code 2.1.337 and
  `agy` 1.5.28. A headless pane ended with `status: exited` and `exitCode: 0`.
  The five trimmed-start pairs above ran there.
- Observed: the `agy usage` JSON schema, read from `agy` 1.5.28. One call took
  2.4 to 2.7 s.
- Observed: with `agy` 1.5.28, print-mode runs in `plan` and `accept-edits`
  denied a shell command that had no rule. An exact `command(git status)` rule
  passed as `--settings` let both modes run it. With `--add-dir <dir>`, `pwd`
  printed `<dir>`.

For the upstream merge, the `statechart` TypeScript tests ran in a scratch copy
outside the repository with Node 22.23.4. The pipeline and Lean test files ran
127 tests. Of those, 109 passed, none failed, and the 18 live Lean tests were
skipped because Lean was not installed. The CLI and message replay tests passed 166 of
167. The one failure is the relative-symlink launcher case, and it fails the
same way on the 0.15.48 bytes. These tests were not rerun at the release head.

The Bun helpers under `plugin/skills/hugues-mode/scripts/` and their suite are
unchanged since 0.5.15 and were not rerun.

## Known gaps

- No live Lean run has been observed. Lean `v4.34.1` was not installed, so the
  18 live Lean tests were skipped.
- The `statechart` relative-symlink launcher test fails in the scratch copy. It
  fails the same way on the 0.15.48 bytes, so the merge did not cause it.
- No host has run `no-prose`, and no Eval run has used the new controls.
- A merge or a release by an Orca bot is unobserved on every build. The handoff
  runs observed on Orca 1.4.277 and 1.4.281 pushed nothing and opened no PR.
- The `SubagentStart` hook was observed from a `--plugin-dir` load only. It is
  unobserved from the installed plugin cache, with a `matcher`, and in Cursor.
  Codex loads no plugin hook. An Antigravity `hugues-agent` still depends on
  the written kickoff rule.
- No live Antigravity session has read the new hook message, alone, in an Orca
  pane or in an Orca bot chat. On a Windows machine without `sh` on `PATH`, the
  hook runs nothing and the session reads no page.
- `plugin/README.md`, the page the Antigravity Marketplace shows, still says
  that the hook names the hosts index. Since #201 the hook names the Google
  Antigravity page.
- An `agy` quota bucket at 0 is unobserved, so its exact JSON is assumed. A
  Windows allow rule without `--add-dir` is unobserved. The runner's timeout,
  signal and failure paths are covered only by the 30 stub-based cases in
  `tests/test_worker_runner.py`.
- The install from the `v0.5.16` tree is unobserved until the tag exists.
- The update from 0.5.15 to 0.5.16 is unobserved on every host.
- The gaps listed in the [0.5.15 notes](RELEASE-0.5.15.md#known-gaps) carry over
  unless this page says otherwise.
