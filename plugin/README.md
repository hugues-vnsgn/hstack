# hStack

hStack matches each coding task to a playbook, such as Investigation, Bug fix, Feature or Refactoring. The playbook runs the task in steps and ends it in evidence you can check, such as a passing test, a measured number or a reviewed diff.

## Start a run

Type `/hugues-mode` and then the task:

```text
/hugues-mode Fix the failing test and prove the fix
```

Type `/hugues-help` to ask what hStack can do in the current repository. In omp, type `/skill:hugues-mode` and `/skill:hugues-help`.

## What the plugin adds

- 68 skills. `hugues-mode` picks the playbook, and the playbook reads the other skills when a step needs them. Guidance for Swift, Kotlin, Kotlin Multiplatform and Compose Multiplatform loads only for a mobile task. Rust guidance loads before an agent reads or edits Rust source, and SQL guidance before SQL, migration or schema work.
- Two agents. `hugues-agent` writes code for one step of a run. `hugues-comment-sicko` deletes needless comments from a diff and flags the code that needs a rename or a redesign instead.
- One session-start hook, described below.

## What the hook does

At session start, Antigravity runs `sh ./hooks/host-detect.sh antigravity` from the plugin folder. The script adds one message to the session. The message says that the session runs in Google Antigravity and names the Google Antigravity page to read before the first tool call. That page maps Claude Code's tool names to Antigravity's. In an Orca pane or an ordinary Orca chat, the message also names the Orca pane page. In an Orca bot chat, it names the bot chat page and the `hugues-mode` skill. A worker that hStack starts through `worker.py` or in its own Orca terminal gets neither.

Claude Code runs the same script. Outside Orca it adds nothing at a session's start. In an Orca pane, chat or bot chat its message holds that page's whole text, so the session has its rules before it opens a file. After a compaction the script sends the page again and names the host contract. It learns of a compaction through `python3`, so without it, or with a Windows build of Python that cannot wait on a pipe, the session gets the first message again. Such a worker gets nothing here either.

omp runs no hStack hook. There the [host contract](adapters/host.md) names the omp page.

The hook changes no file and adds no step to a run.

## Install

Install a release from GitHub. Replace `<version>` with its number, such as `0.12.0`. On 2026-12-28, `agy` on macOS installed 0.10.0 from its tag URL.

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v<version>/plugin
```

To install from a checkout of the repository, replace the absolute path:

```sh
agy plugin validate "/absolute/path/to/hstack/plugin"
agy plugin install "/absolute/path/to/hstack/plugin"
```

To try changes that no release has checked, install from `main`:

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/main/plugin
```

`validate` reports no error and three warnings. Antigravity skips the two files in `agents/` for their copies in `antigravity-agents/`, and it never reads `hooks/hooks.json`. Those files serve Claude Code and Cursor.

If `agy plugin list` shows `hstack` with `Source: claude-code`, that copy came from `agy plugin import claude` and runs no hStack hook. Run `agy plugin uninstall hstack`, then install as above.

To update after an hStack release, follow [Update hStack in agy after a release](adapters/hosts/antigravity.md#update-hstack-in-agy-after-a-release).

## Status

On 2026-12-10, `agy` 1.5.27 on Windows validated this folder. It also loaded a renamed copy of the folder from a workspace, ran the hook and gave `hugues-agent` its tools. Both install commands installed 64 skills, two agents and one hook into a clean profile, the GitHub one from a branch of this repository. On 2026-12-21, on macOS, the GitHub install of 0.6.0 replaced an installed 0.5.18 copy in place. The Antigravity desktop app, Linux and a full run are unobserved.

## More

- The [repository README](https://github.com/hugues-vnsgn/hstack#readme) covers every host, setup and the mobile adapter. It also says how to [install the factory](https://github.com/hugues-vnsgn/hstack#install-the-factory), the `hstack` program that the Factory run playbook needs.
- The [host evidence](https://github.com/hugues-vnsgn/hstack/blob/main/docs/HOST-EVIDENCE.md) lists what hStack has observed in Antigravity and on each other host, and what it has not.

hStack is released under the MIT license.
