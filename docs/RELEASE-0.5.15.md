# hStack 0.5.15

## What's new

Version 0.5.15 makes the `plugin/` folder a native Google Antigravity plugin.
Before this release, Antigravity read hStack only through
`agy plugin import claude`. That copy ran no hStack hook, and it gave
`hugues-agent` no edit, write or shell tool. Claude Code and Cursor read none
of the new files. The pin stays at upstream 0.15.48 (`9e278fe4`) with 554
ledger rows. The 64 skills, the 22 generic playbooks, the four mobile playbooks
and the two agents are unchanged in number.

- **Native loading (#199).** Antigravity reads
  `plugin/.antigravity-plugin/plugin.json` as hStack's manifest. At session
  start, the root `plugin/hooks.json` runs
  `sh ./hooks/host-detect.sh antigravity`. With that argument the script reads
  `PLUGIN_ROOT` and prints `injectSteps`, the only output Antigravity accepts.
  Claude Code's call to the same script is unchanged. `plugin/agents.json`
  points Antigravity at `plugin/antigravity-agents/`. The two agent files there
  have the same bodies as the files in `plugin/agents/` and add a `tools` list:
  `read_file`, `edit_file`, `write_file`, `run_command`, `manage_task` and
  `search_web`. An Antigravity agent without a `tools` list gets a small
  read-only set.
- **The Google Antigravity page (#199).** The new
  [Google Antigravity page](../plugin/adapters/hosts/antigravity.md) maps
  Claude Code's tools to Antigravity's. The
  [hosts index](../plugin/adapters/host.md) lists it under Agents, and
  the hook sends every Antigravity session to the index.
  [host-agy.md](../plugin/adapters/hosts/antigravity.md#call-gemini-through-agy) now names `invoke_subagent` as
  `agy`'s own agent tool.
- **Marketplace fields (#199).** The Antigravity manifest sets the
  `displayName` to `hStack`, the `logo` to `assets/logo.svg` and three
  `suggestedPrompts`. `plugin/assets/logo.svg` is the owner's logo.
  `plugin/README.md` is the page the Antigravity Marketplace shows before
  install. `scripts/check_plugin.py` holds the five manifests to one identity,
  pins the hook command and keeps each Antigravity agent's body byte-identical
  to its Claude Code agent. It also enforces the Marketplace rules for the
  `displayName`, the `logo`, the `suggestedPrompts` and the plugin README.
- **New description (#199).** The plugin description in all five manifests is
  now "Routes each coding task to a playbook and ends it in checked evidence,
  with optional mobile guidance, in Claude Code, Codex, Cursor and Google
  Antigravity." It has 155 characters.
- **Five manifests at release (#199).** The
  [Release workflow](../.github/workflows/release.yml) checks that all five
  manifests carry the version, the Antigravity manifest included.

## Upgrade

Update the plugin in Claude Code, then restart the Claude Code process and start
fresh sessions. Check that the resolved payload reports 0.5.15.

```sh
claude plugin marketplace update hstack
claude plugin update hstack@hstack
```

In Codex, upgrade the marketplace and add the plugin again.

```sh
codex plugin marketplace upgrade hstack
codex plugin add hstack@hstack
```

In Cursor, route A has no step of its own, because Cursor is expected to load
hStack from Claude Code's install. Route A is unobserved. For route B, copy the
plugin tree again, as in the
[0.5.8 upgrade](RELEASE-0.5.8.md#installing-in-cursor), then reload the window.

In Antigravity, run `agy plugin list` first. If it shows `hstack` with
`Source: claude-code`, that copy came from `agy plugin import claude`. Remove
it:

```sh
agy plugin uninstall hstack
```

Then install the release from GitHub:

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.5.15/plugin
```

If `agy plugin list` shows another `hstack` copy, whether the install
overwrites it is unobserved.

A `.hstack/models.md` from an earlier setup keeps its role values. The file
format and the `# defaults: 4` marker are unchanged, so no setup rerun is
needed.

The Bun install key is unchanged from 0.5.14, because neither `package.json`
nor `bun.lock` in `hugues-mode/scripts/` changed.

## Validation

Static checks establish source and wiring contracts only. They ran at the
release head in Docker, in the `python:3.14` image on Linux.

| Static release check | Result | Scope |
|---|---|---|
| `python3 -m unittest discover -s tests` | PASS, 685 cases, 1 skipped | Current source, installed adapters, helper contracts and historical restoration driver. |
| `./scripts/check-plugin.sh` | PASS, 64 skills | Plugin layout, the five manifests, the Antigravity files, installed payload and the upstream-name guard. |
| `python3 scripts/check_core.py` | PASS, 554 archive files, 22 core playbooks | Canonical source and core workflow contracts. |
| `python3 scripts/upstream-diff.py check` | PASS, 554 ledger rows | Pinned upstream source and responsibility accounting. |
| `python3 scripts/check_whitespace.py` | PASS | Repository whitespace. |

PR #199 adds 17 source cases. Eleven join `test_check_plugin` and give each new
checker rule its own negative case. Six join `test_host_adapters` and run the
hook script with the `antigravity` argument. The
test accounting lists them.

The Antigravity observations ran on Windows on 2026-12-10, with `agy` 1.5.27
unless the line names 1.5.28.

- `agy plugin validate ./plugin` reported no error, 64 skills, two agents and
  one hook. It gave three warnings. Antigravity skips the two files in
  `agents/` for their copies in `antigravity-agents/`, and it never reads
  `hooks/hooks.json`. Those files serve Claude Code and Cursor.
- Observed: `agy plugin install` of `plugin/` into a clean profile installed 64
  skills, two agents and one hook. It did so from a checkout and from
  `https://github.com/hugues-vnsgn/hstack/tree/feat/antigravity-host/plugin`.
- Observed: a copy loaded from a workspace ran the hook through `cmd /c` and
  `sh`, and the model received its message.
- Observed: `hugues-agent` listed `read_file`, `edit_file`, `write_file`,
  `run_command`, `manage_task` and `search_web`.
- Observed with `agy` 1.5.28 on Windows, in an
  [independent check](https://github.com/hugues-vnsgn/hstack/pull/199#issuecomment-7580064261)
  of the #199 head: the same validate result, the install from the
  `feat/antigravity-host` tree into an empty profile, and one `agy -p` session
  from a workspace copy. The session's hook message reached the model, and its
  agent listed the same six tools.
- Unobserved: the desktop app, macOS, Linux, `/hugues-mode` in Antigravity, and
  a full run.

The Bun helpers under `plugin/skills/hugues-mode/scripts/` and their suite are
unchanged since 0.5.14 and were not rerun.

## Known gaps

- The Antigravity desktop app is unobserved. Antigravity's documentation says
  that the app and the `agy` CLI share `~/.gemini/config/plugins/`.
- `agy` on macOS and on Linux is unobserved.
- Typing `/hugues-mode` in Antigravity is unobserved.
- No full hStack run in Antigravity has been observed.
- The [Google Antigravity page](../plugin/adapters/hosts/antigravity.md) lists
  the rest by row. Send, Wait and Close are unobserved, and so are the
  `invoke_subagent` arguments and a Windows machine without `sh` on `PATH`.
- On Windows, `agy`'s install from GitHub checks out `hooks/host-detect.sh`
  with CRLF line endings when Git's `core.autocrlf` is `true`. Observed: Git for
  Windows' `sh` ran that copy and printed the same output as an LF copy.
  Unobserved: another `sh`, such as one from WSL or Cygwin.
- When its parent passes no `hugues-mode` path, the Antigravity `hugues-agent`
  searches only the Claude config directory's `plugins/` folder,
  `~/.claude/plugins` by default. An Antigravity-only user's agent finds no
  copy there, so it stops and asks its parent for the path.
- The install from the `v0.5.15` tree is unobserved until the tag exists. The
  same command from the `feat/antigravity-host` tree was observed.
- The update from 0.5.14 to 0.5.15 is unobserved on every host.
- The gaps listed in the [0.5.14 notes](RELEASE-0.5.14.md#known-gaps) carry over
  unless this page says otherwise.
