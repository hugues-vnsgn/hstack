# hStack Skills 0.6.0

## What's new

The hStack skills ship from `main` again, on their own release line. Skills
releases tag `v<version>` from `plugin/`, and factory releases keep tagging
`factory-v<version>` from `factory/`, in the same repository. The new Factory
run playbook joins the two. With it, a coding agent drives one factory work
item from spec to merge, and the owner approves each write, publish and merge.

Version 0.6.0 restores the 0.5.18 plugin with no byte change, then adds the
Factory run playbook, five guard lines in other playbooks and fixed help links.
The bundle has 67 skills, 66 of them user-only, 23 generic playbooks, four
mobile playbooks and two agents. The hooks, the native build and test helpers
and `setup-hstack` are unchanged from 0.5.18.

- **The skills are back on `main` (#240).** `plugin/`,
  `.claude-plugin/marketplace.json` and `.cursor-plugin/marketplace.json`
  return byte for byte from `907f408`, the `v0.5.18` commit. The `legacy/0.5`
  branch stays frozen at 0.5.18. The skill content still derives from upstream
  0.15.51 (`aa9d1dfe`). The upstream ledger and its check stay on
  `legacy/0.5`.
- **A release line for the skills (#243).** The Release workflow takes a
  `line` input, `skills` or `factory`. A skills release checks the seven
  version fields in the five manifests, `docs/RELEASE-<version>.md` and that
  tag `v<version>` is unused. It publishes with `--latest=false`, so the
  factory release keeps GitHub's latest label. `scripts/release_check.py` holds
  the checks for both lines.
- **The Factory run playbook (#246).**
  `plugin/skills/hugues-mode/playbooks/factory-run.md` has seven steps. They
  are the fit check, the spec, repo onboarding, the holdout set, the run and
  its triage, one fresh Claude review past the diff, and the publish and merge.
  An owner-gate block holds in every step:
  - Only the owner types `hstack override-verifier`.
  - The owner approves each repo toml write, each holdout set write, each
    `allowed_*` entry, each `sandbox_allow` change, each publish and each merge.
  - For `BLOCKED_VERIFIER_UNAVAILABLE`, the agent may run the `hstack resume`
    part of the `next` line once.
  - The agent never pushes to, rebases or retargets a factory PR branch.
  - One owner-started run at a time, never queued and never under `/loop` or
    an autopilot.

  `hugues-mode` lists Factory run. At intake it routes a task there when the
  task is one change that lands alone, a builder with no shell can make it, and
  its repo has `~/.hstack/repos/<repo_id>.toml`.
- **Five guard lines (#246).** Babysit reads a PR that `hstack publish` opened
  in `check` mode only. Shipping, Opening a PR, Autopilot-full and
  Autopilot-stack never drive, push to, rebase, retarget or merge such a PR.
  It lands only through `hstack merge`.
- **The playbook needs the factory from `main` for now.** It uses
  `hstack ingest gh`, holdout sets and the `next` line that `hstack status`
  prints for each blocked or failed run (#244). All three are on `main`, and
  none is in `factory-v0.1.0`. Until `factory-v0.2.0` ships, install the
  factory from a checkout of `main`, as
  [docs/FACTORY.md](FACTORY.md#install) describes.
- **A drift test keeps the skills true to the factory (#242).**
  `tests/test_plugin_drift.py` scans `plugin/**/*.md` and reads the factory's
  own parser, run states and config key sets. In code spans and fences, each
  `hstack <sub>` must be a real subcommand, and each `--long` flag must be one
  of its options. Each `BLOCKED_*`, `FAILED_*`, `*_CHECKING` and
  `*_REVIEWING` token must be a run state. TOML and frontmatter under a
  "Factory run" heading must use real repo config, holdout or spec keys. A
  skill that names a missing command, flag, state or key fails CI in the PR
  that adds it.
- **A reseal script and a seal test (#241, #245).** `scripts/seal_plugin.py`
  rewrites the plugin's three seal files from `plugin/` alone:
  `adapters/runtime/payload.json`, the manifest hash in
  `adapters/runtime/payload.py` and the runtime hashes in
  `adapters/host_tools.py`. It refuses a symlinked or world-writable payload
  file, and a skip list in `payload.py` that it cannot match to the plugin's
  own verify. `tests/test_plugin_seal.py` runs the seal and that verify on a
  copy of the tracked files, so a plugin edit without a reseal fails CI.
- **Help links that resolve (#247).** The guide left `main` at the ADR-0010
  cutover, so the seven guide links in `hugues-help` returned 404. They now
  point at `blob/v0.5.18/docs/guide/`. `plugin/README.md` adds the pinned
  Antigravity install form `tree/v<version>/plugin`.

## Install and update

Each command block below carries a label. Observed means it ran on the
maintainer's Mac. Every command that names `v0.6.0` is unobserved until the tag
exists.

Pin every host to the tag. A marketplace that follows `main` with no ref gets
skills changes that no release has checked.

### Claude Code

For a new install, add the pinned marketplace and install the plugin.
Unobserved.

```sh
claude plugin marketplace add hugues-vnsgn/hstack#v0.6.0
claude plugin install hstack@hstack
```

If an `hstack` marketplace is already configured, remove it first. Claude
Code's documentation says that adding a marketplace that is already on disk
exits 0 and keeps it as it is. It also says that removing a marketplace
uninstalls its plugins, so install the plugin again after the add. Unobserved.

```sh
claude plugin marketplace remove hstack
claude plugin marketplace add hugues-vnsgn/hstack#v0.6.0
claude plugin install hstack@hstack
```

Then restart the Claude Code process and start fresh sessions. A process
started before the update can keep loading its old cache. Check that the
resolved payload reports 0.6.0. To return to 0.5.18, run the same three
commands with `#v0.5.18`. Unobserved.

### Codex

For a new install, add the pinned marketplace and the plugin. Unobserved.

```sh
codex plugin marketplace add https://github.com/hugues-vnsgn/hstack.git --ref v0.6.0
codex plugin add hstack@hstack
```

If an `hstack` marketplace entry exists, remove it, add it with the ref, then
add the plugin again.

```sh
codex plugin marketplace remove hstack
codex plugin marketplace add https://github.com/hugues-vnsgn/hstack.git --ref v0.6.0
codex plugin add hstack@hstack
```

The remove and add were observed on 2026-12-21 with `--ref legacy/0.5`. After
them, `~/.codex/config.toml` held `ref = "legacy/0.5"` for the `hstack`
marketplace, `hstack@hstack` stayed enabled, and none of the 767 cached plugin
files changed. The same commands with `--ref v0.6.0`, and the
`codex plugin add` that installs 0.6.0, are unobserved.

Keep the `--ref`. A Codex entry without a ref follows `main`.

### Antigravity

The installed copy follows no marketplace, so update it with these steps.
Unobserved with `v0.6.0`.

1. Run `agy plugin list`.
2. If the list shows `hstack`, whatever its source, run
   `agy plugin uninstall hstack`.
3. Install the release from GitHub:

   ```sh
   agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.6.0/plugin
   ```

4. Run `agy plugin list` again. The `hstack` entry must show 0.6.0 and
   `Source: antigravity`.

Keep step 2, because whether an install from the GitHub tree replaces an
installed copy is unobserved.

### Cursor

Route A installs nothing in Cursor. Cursor loads hStack from Claude Code's
install, so update Claude Code as above, then reload the Cursor window. Route A
was observed with 0.5.8 on 2026-11-01. With 0.6.0 it is unobserved.

### Existing setup

A `.hstack/models.md` from an earlier setup keeps its role values, because
`setup-hstack` did not change. The Bun install key is unchanged from 0.5.18,
because neither `package.json` nor `bun.lock` in `hugues-mode/scripts/`
changed.

## Validation

Static checks prove source and wiring only. They ran at the release head on
macOS, with Python 3.15.2.

| Static release check | Result | Scope |
|---|---|---|
| `python3 -I -B scripts/seal_plugin.py` | PASS, exit 0 | Rewrote the three seal files after the version bump. |
| `python3 scripts/release_check.py skills 0.6.0 --tags-from-git` | PASS, exit 0 | The seven version fields, this file and the absent `v0.6.0` tag on `origin`. |
| `claude plugin validate .` | PASS, exit 0 | The Claude marketplace manifest. Claude Code 2.1.353. |
| `uv run --locked pytest tests/test_plugin_drift.py tests/test_plugin_seal.py tests/test_release_check.py -q` | PASS, 53 passed | The drift test, the seal test and both release lines. |
| `./scripts/check-all.sh` | PASS, 1767 passed | Whitespace, `ruff`, `mypy --strict` and every test in `tests/`. |

These were observed on macOS before this release.

- Observed for #240: `git diff --quiet 907f408 HEAD -- plugin .claude-plugin
  .cursor-plugin` was empty. The plugin's payload verify and
  `host_tools.py bind` passed on a clean `git archive` export, with 767 assets.
- Observed for #243: `release_check.py skills 0.5.18 --tags-from-git` failed
  only because tag `v0.5.18` exists.
- Observed for #244: on a scratch hStack home, the `hstack` binary printed the
  `next` line for a run seeded in each of the eight blocked and failed states,
  and `hstack resume` refused each of the six final states.
- Observed for #246: a copy of the playbook with a planted `hstack doctr`,
  `BLOCKED_PR_DRIFT` and `nope_key = 1` gave exactly those three drift
  findings. The holdout example in the playbook loaded with
  `factory.config.load_holdout_set`.
- Observed for #247: every hStack link in `hugues-help` and
  `plugin/README.md` returned HTTP 200, except the `v<version>` placeholder.

## Known gaps

- No host has run the Factory run playbook. Every step is unobserved live.
- The `next` lines of `hstack status` have not been seen on a run that a live
  pipeline blocked. They were seen only on seeded runs.
- The playbook depends on factory commands that no factory release ships yet.
  `factory-v0.1.0` lacks `hstack ingest gh`, holdout sets and the `next` lines.
- The Release workflow's skills line has never run on GitHub.
- Every install and update command that names `v0.6.0` is unobserved until the
  tag exists. That covers the Claude Code add and the remove then add, the
  Codex `--ref v0.6.0` entry and its `codex plugin add`, the Antigravity
  install from `tree/v0.6.0/plugin`, and Cursor route A on 0.6.0.
- The update from 0.5.18 to 0.6.0 is unobserved on every host. The Claude Code
  remove then add is unobserved with any ref.
- From this commit until the tag, `main` already carries version 0.6.0. A
  marketplace that follows `main` with no ref can install 0.6.0 before the
  release.
- `main` no longer runs the static checks that 0.5.18 listed:
  `check-plugin.sh`, `check_core.py`, `upstream-diff.py` and `check_docs.py`
  stayed on `legacy/0.5`. On `main`, the seal test, the drift test, the release
  check and `claude plugin validate` cover the plugin. No check on `main`
  reads the plugin's authored Markdown links or the Antigravity and Cursor
  manifests beyond their version fields.
- The drift test checks `--long` flags only, not short `-x` flags, and reads
  `hstack` commands only inside code spans and fences.
- The `hugues-help` guide links point at the 0.5.18 guide, which does not
  describe the Factory run playbook or the new release line.
- The gaps listed in the [0.5.18 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.5.18/docs/RELEASE-0.5.18.md#known-gaps) carry
  over unless this page says otherwise.
