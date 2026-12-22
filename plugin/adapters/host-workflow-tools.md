# Playbook rereads and executable helpers

## Resolve bundled commands on every host

Use the absolute loaded `skills/hugues-mode/SKILL.md` found by
`hugues-agent` as [host.md](host.md) directs. Its grandparent's parent is
`<plugin>`. Keep that root for this run, including helpers and subagents.
On Codex, the available skills list supplies the absolute `hugues-mode` path.
On Claude Code, the loaded skill's base directory supplies it. A known loaded
path wins over discovery, even when that path is a maintainer checkout.
Never replace it with a newer checkout or another cached version.

Translate each bundled command before execution. Quote the resulting absolute
script path and keep the consumer working directory and arguments. Resolve
consumer plans, stores and log files against that directory.

| Canonical operand and caller | Installed command |
|---|---|
| `scripts/watch-pr/watch-pr` in babysit and shipping, including `--queued-stack` | `bun "<plugin>/skills/hugues-mode/scripts/watch-pr/watch-pr" <same arguments>` |
| `scripts/log.sh` in show-me-your-work | `bash "<plugin>/skills/show-me-your-work/scripts/log.sh" <same arguments>` |

The same rule covers a bundled script named from its owning skill directory.
The example `scripts/snapshot.sh` in a decision-log row is consumer evidence,
not a bundled helper. Consumer commands retain their own paths.
An absent loaded root or script holds the dependent step. Do not search the
consumer or another plugin copy to fill it. Worker dispatch carries the loaded
mode path through [workers and models](host-workers.md); a helper resolves this
table itself, without a hand-written script path in its brief.

## Agent-store translation

Before a plan, program or decision trail needs the inherited "agent store",
use the operator-named directory or the
existing program's recorded directory. With none established, use
`~/hstack-evidence/<date>-<task>/`. Resolve that choice once to an absolute path
and carry it into briefs, helpers, pickup notes and replacement coordinators.
Resume the recorded store rather than creating a new dated directory.

Keep the relative layout: plans under `docs/`.
Explicit plan and log targets still win. Pass the
complete log-file path to `log.sh`. Keep all state outside
the installed plugin. This is a path translation, not a new runtime or permission
to access another program's state.

## Codex sandbox

Prefer launching with `codex --add-dir <evidence store> --add-dir <worktree root>`.
The chief's 2026-10-20 observation confirmed writes under the added worktree root
with the sandbox still on. It did not establish access to every native tool.
Otherwise request per-command escalation.

Known escalation needs include `adb`, `xcrun simctl` / CoreSimulator, the Gradle
wrapper, `swift build` / `swift test` for ModuleCache, and `git` index writes in a linked worktree.
Keep the resolved evidence store. A `/tmp` fallback is allowed only when the final message names it.
Run commands directly. Never use a wrapper script that runs arbitrary arguments.

## Reread an owned playbook

Every loop tick rereads its playbook. Use the host's file-read tool on the absolute
path under `<plugin>`. Inherited text that reads one with
`git show origin/main:skills/...` means this read, and a plan that you fill in names
the absolute path. Consumer-owned trunk reads stay on consumer Git.

Record the plugin manifest's `version` when the run starts. The Antigravity and Cursor
install paths carry no version, so an update there replaces the files under a live run.
If the version changed or the root is gone, stop and reconcile with the operator.
Never move a live run to another copy.

## Helpers that need setup

Before Bun helpers, read [helper setup](host-helper-setup.md) in full.
The bootstrap can install dependencies.
Do not execute it without installation authority. Missing runtimes, dependencies,
cloud workers, forge APIs or loop primitives hold their operation, preserve its
intended gate and report the gap. Native local workers substitute for cloud only
where the core permits local execution. Never simulate a race sequentially.
Remote actions require explicit scope.
