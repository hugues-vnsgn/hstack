## Native consolidation

All 643 pstack 0.15.51 source files are preserved byte-for-byte with their modes in
`provenance/upstream/pstack-0.15.51.tar.gz`. Canonical native bodies retain all 60 top-level skills,
both upstream agents, 22 generic playbooks and four mobile routes. The runtime
core mirror and generated body loaders are retired. The current ledger and
[consolidation map](consolidation.json) distinguish adapted runtime files from
provenance-only assets. Historical releases and source snapshots remain unchanged.
See [migration contracts](../NATIVE-CONSOLIDATION.md). The ledger target `0.2` means release `0.2.0`; this consolidation ships as `0.3.0` without moving any ledger target. A pin upgrade is separate.

A later native restoration made 46 of the 50 skills model-invocable, so every
description entered the host's per-turn skill list. The skill-list-budget work
reverses that: it returns to pstack's own router design, where only
`poteto-mode` (here `hugues-mode`) was model-invocable and read every other
skill as a file. At the 0.15.25 pin `poteto-mode` is manual-only too, so
`hugues-mode` is user-only ([ADR 0003](../adr/0003-hugues-mode-is-user-only.md)). Only `setup-hstack` stays
model-invocable now; the other 64 bundled skills are user-only (59 from pstack, three from Cursor's
`cursor-team-kit`, and the two hStack-authored Swift and Kotlin baselines), which is the host invocation table's `user_only` list in [consolidation.json](consolidation.json).
The invocation-exposure change moves no upstream responsibility or destination.
Issue #105 adds hStack-authored mobile baselines in the separate authored inventory.
Its conditional native-forensics pointer changes that playbook's disposition to
`port with adaptation` while preserving the five upstream steps.

The router rewrite (issue #22) then moves `plugin/skills/hugues-mode/SKILL.md`
further from pstack's `poteto-mode/SKILL.md`, which stays `port with adaptation`
in the ledger. The title reads "Hugues mode" with the host invocation contract
beneath it, and the four Cursor-only frontmatter fields (`mode`, `icon`,
`color`, `reminder`) are gone. `AskQuestion` is now Claude Code's
`AskUserQuestion` (Codex's question tool is unobserved), `Task` is the host's
agent tool and `poteto-agent` is `hugues-agent`. The four mobile routes joined
the Playbooks list, and the model-defaults paragraph now lives in
[the worker reference](../../plugin/adapters/host-workers.md#model-defaults-and-role-labels).
The rewrite also restated many rules as the behavior to do. Issue #83 put
pstack 0.15.25's wording back in all of them, so the body now differs from
upstream only by these renames, the host translation and the mobile routes.
ADR 0003 later took `poteto-mode`'s frontmatter description and manual-only
flag, and replaced `AskUserQuestion` in the question trigger with asking the
user, plus an interview on a call no experiment can settle.
The next upstream sync of this file is a manual merge against this body, not
a line-by-line port.

## pstack 0.15.51 merge

The pin moves from 0.15.48 to 0.15.51 at upstream `aa9d1dfe`, the `/no-prose`
commit (#1422), whose pstack tree is `defc4895`. Upstream changed 13 files,
added 89 and removed none. Four statechart files whose hStack bytes still
equalled the 0.15.48 upstream bytes took the new bytes, and the 88 new Lean 4
files ship verbatim. `statechart` took upstream's change by a clean three-way
merge. Guide chapters 6 and 9, `hugues-help`, its recipes and the Eval playbook
each had one conflict, resolved by taking upstream's text and putting hStack's
names, links and model ID back. [ADR 0006](../adr/0006-follow-upstream-and-record-what-hstack-adds.md)
decided each adaptation again.

- `no-prose` is new and user-only. It audits agent-facing prose, moves
  enforceable rules into code and checks, and prunes the rest by blinded
  ablation. hStack adds the host invocation contract and the Codex policy file
  `agents/openai.yaml`, points its Eval link at `hugues-mode`, and names project
  rules and skills folders host-neutrally where upstream names two Cursor
  folders (kind one, host adapter). `hugues-help`, its recipes and guide
  chapter 9 list it.
- `statechart` adds Lean 4: it compiles a proof into a lemma dependency chart
  and a proof tree and flags gaps, failing steps, native code and custom axioms.
  hStack ships the compiler, its tests and its corpus verbatim. Lean was not
  installed here, so the 18 live Lean tests were skipped. The offline Lean and
  pipeline tests ran in a scratch copy: 109 passed and none failed. The CLI and
  message replay tests passed 166 of 167, and the one failure, the relative-symlink
  launcher case, fails the same way on the 0.15.48 bytes on this Mac.
- The Eval playbook takes upstream's whole new text: change-scaled sizing,
  preregistration, paired and negative controls, ablation, deterministic checks
  before the judge, swapped-order judging, repeat trials and blinded pairs. hStack
  keeps `claude-opus-5-5 medium` for dispatcher agents.
- Upstream's README and both manifests stay in the provenance archive only.
- Changed and added rows carry the release target `unreleased-pstack-0.15.51`
  until a release ships them.

## pstack 0.15.48 merge

The pin moves from 0.15.43 to 0.15.48 at upstream `main` (`9e278fe4`), the second
`/reframe` commit, whose pstack tree is `97157353`. Upstream changed 15 files,
added 3 and removed none. Five statechart files whose hStack bytes still equalled
the 0.15.43 upstream bytes took the new bytes, and the two new scripts ship
verbatim. Guide chapter 2, `hugues-help` and the `statechart` skill took upstream's
change by a clean three-way merge. [ADR 0006](../adr/0006-follow-upstream-and-record-what-hstack-adds.md)
decided each adaptation again, and none of the three kinds had text to attach to
in the Gemini hunks.

- `reframe` is new and user-only. It teaches the expert words for what the
  operator is building, borrows words from neighboring fields, and rewrites the
  description with them. hStack ports the body unchanged and adds the host
  invocation contract and the Codex policy file `agents/openai.yaml`. `hugues-help`
  and the guide chapter on the mode list it.
- Statechart takes upstream's native Windows fix verbatim: the group kill moves
  to `kill.ts` and the janitor to `janitor.ts`, so no script spawns `/bin/sh`,
  TLC's `\r\n` line ends are read, and `SKILL.md` says to run Node directly on
  Windows. No Windows run was observed here. The suite needs TLC and Java and was
  not run whole. Its CLI and message tests, which replay committed TLC output, ran
  once in a scratch copy: 166 of 167 passed, and the one failure, a relative-symlink
  launcher case, fails the same way on the 0.15.43 upstream bytes on this Mac.
- Upstream's panel Gemini seat becomes `gemini-4-neon-xhigh` in the router, arena
  and setup, and setup migrates an old Gemini entry in a user's rule. hStack's
  panels seat Fable, Opus and a GPT model, and `.hstack/models.md` has never held
  a Gemini slug, so none of those three hStack bodies changed.
- Upstream's README, both manifests and its Claude Code harness document stay in
  the provenance archive only.
- Changed and added rows carry the release target `unreleased-pstack-0.15.48`
  until a release ships them.

## pstack 0.15.43 merge

The pin moves from 0.15.36 to 0.15.43 at upstream `main` (`2f87c854`), the
0.15.43 bump, whose pstack tree is `71d8e1d1`. Upstream changed 80 files, added
2 and removed 24, and its text got markedly shorter. Files whose hStack bytes
still equalled the 0.15.36 upstream bytes took the new bytes: the 14 principles,
eight statechart files, three playbooks and the helper package manifest. The rest took upstream's intent by a
three-way merge, and every hStack adaptation that still had text to attach to
stayed. [ADR 0006](../adr/0006-follow-upstream-and-record-what-hstack-adds.md)
now says what hStack keeps beyond upstream: a host or ADE adapter, a stack
adapter, or a fix for friction cited from the owner's runs.

- Model routing follows upstream: Opus 5.5 at `xhigh` for code, prose and
  judgment, and at `high` for trivial, swarm and verification work. Panels seat
  Fable 5.2 and Opus 5.5 at `high` beside hStack's existing non-Claude seat, and
  Fable runs outside a panel only on request or after two failed Opus runs. No
  role runs above `xhigh`, the `hardest tasks` role is retired and the
  `unlimited` budget becomes `large`. Upstream's Cursor slugs (`-fast`, the
  Gemini names) are not copied; each maps to the model IDs hStack already uses,
  and "fast" maps to nothing. `setup-hstack` writes `# defaults: 3`, reads an old
  `unlimited` as `large` and drops a `hardest tasks` line without asking. Old
  Sonnet role lines in a user's models file stay as user choices.
- Orchestrate is deleted with its router trigger and every reference to it.
- The plan checker is deleted: the `plan-check` verb, its translation and its
  helper receipts. The Multi-phase plan has five steps. The mobile ten-lane rule
  stays as a mobile adaptation, now attached to step 4 of that plan.
- `how`, `why`, `architect` and `reflect` are upstream's single files. Their
  reference files and nine worker roles are retired, so the retained design and
  research receipts list only `architect`, `how` and `why` themselves and say
  that the owner-approved retained references are replaced. `reflect` keeps the
  Claude Code and Codex cache and skill folders.
- `hugues-mode/worker.md` is new: the operator's rules for any started agent.
  Its never-ask-a-person and hold-only-for-a-failing-run rules apply to started
  workers only, so the router keeps the interview rule (ADR 0003) and mobile
  hold semantics stay a mobile adaptation. The Swift and Kotlin baseline paths,
  the mode-path rule and the brief rules of the workers adapter are merged in,
  and the worker's report gains Concerns and Deviations.
- Statechart ships upstream's Mermaid parent-state border arrows and SANY line
  and column errors verbatim, with the new `drawn.ts` test helper. Its suite
  needs TLC and Java and was not run.
- Arena's cross-judge keeps upstream's other-vendor rule, and where the host
  offers no other vendor's model it falls back to one that differs from the
  parent, so the judge is not silently skipped on Claude Code.
- Changed and added rows carry the release target `unreleased-pstack-0.15.43`
  until a release ships them. The 24 removed rows are retired as ignored, with
  their earlier decisions kept as `previous_decision`.

## pstack 0.15.36 merge

The pin moves from 0.15.32 to 0.15.36 at upstream `main` (`4dd1d058`), whose
pstack tree equals the 0.15.36 bump commit `c742dd6`. Upstream changed 25
files, added 406 and removed 33. Three files whose hStack bytes still equalled
the 0.15.32 upstream bytes took the new bytes, among them the Orchestrate
playbook. The rest took upstream's intent by a three-way merge against the
hStack body, and every hStack adaptation that still had text to attach to
stayed.

- Orchestrate is agentic: the coordinator keeps program state with its own
  tools and runs no script. The `orch` helper and its tests are deleted, and the
  workflow-tools adapter maps the Project store and its `notes.md` tracker onto
  the agent store.
- `interrogate` follows upstream's redesign. Adversaries try to break the
  change, and only a finding a run proves survives. Its four reference files are
  deleted. hStack keeps its host contract, its `.hstack/models.md` line and the
  Swift and Kotlin baseline paths in every adversary brief.
- `statechart` replaces its Node scripts with upstream's TypeScript compiler
  behind a `scripts/statechart` wrapper, ported verbatim with its test corpus.
- The router takes upstream's first-message rule and the new
  "autopilot, don't merge" trigger for Autopilot-stack. Upstream's longer
  model-rejection fallback lives in the workers adapter, translated to the
  `inherit-parent` end of hStack's ` or ` rule.
- Changed and added rows carry the release target `unreleased-pstack-0.15.36`
  until a release ships them. Removed rows are retired at the new revision.

## pstack 0.15.32 merge

The pin moves from 0.15.25 to 0.15.32 at upstream `main`
(`e73df471`), eight fix commits past the 0.15.32 version bump, so the
watch-pr, orch, worktree-audit, swarm and reflect fixes come with it. Upstream
changed 43 files and added 31. Ten files whose hStack bytes still equalled the
0.15.25 upstream bytes took the new bytes. The rest took upstream's intent by a
three-way merge against the hStack body, and every hStack adaptation stayed.
Four skills are new and user-only: `create-formal-verification-skill`,
`maintain-formal-verification-skill`, `statechart` (with its Node scripts and
tests, ported verbatim) and `ketchup-video`. `setup-hstack` gains upstream's
one-time offer to generate a formal verification skill. `sharpen` follows
upstream back to its original prompt: it rewrites the prompt and does not do the
task. `reflect`'s new rule against editing a skill inside the plugin cache names
the Claude Code and Codex cache and skill folders instead of Cursor's. Upstream's
new `docs/harness/claude-code.md`, the adapter that installs Cursor-first pstack
in Claude Code, stays in provenance only, since hStack is native there; adopting
its generator pattern is separate multi-host work. Changed and added rows carry
the release target `unreleased-pstack-0.15.32` until a release ships them.

## pstack 0.15.25 merge

The pin moves from 0.15.9 to 0.15.25. Upstream changed 94 files and added 8.
Each adapted body took upstream's intent by a manual merge, and every
hStack adaptation stayed. `setup-hstack` is unchanged: its upstream
hunks only move Cursor model defaults and budget semantics. Verbatim files took the new upstream bytes.
Four skills are new: `ketchup`, `sharpen`, `in-your-own-words` and
`hugues-help` (upstream `poteto-help`, the third alias). All four are user-only,
so the per-turn skill list does not grow. Upstream's model defaults (Opus,
Grok, Sol) do not apply; hStack keeps its own defaults and takes only the
rule that moves effort to fit the job. Upstream's Agent Plugins root manifest
stays in provenance. One upstream change is a known gap: the audit helper
still defaults its MERGED base to `origin/main` (pass `--base` otherwise),
where upstream's script now detects the default branch.
Changed and added rows carry the release target
`unreleased-pstack-0.15.25` until a release ships them.

# Upstream sync

The current pin is [cursor/plugins pstack 0.15.51](https://github.com/cursor/plugins/tree/aa9d1dfec8a1e0a24e6cd71fb4f85d8ce66e75cb/pstack)
at `aa9d1dfec8a1e0a24e6cd71fb4f85d8ce66e75cb`, committed
4 December 2026 at 02:00:21 UTC. [pin.json](pin.json) binds the version, date,
643-file inventory and pstack tree hash to the checked-in snapshot bytes.
The previous pin, 0.15.48, is now the [baseline pin](baseline-pin.json) and
accounts for 554 files. A local Git snapshot of upstream reproduced
**89 added / 13 changed / 0 removed** paths in [the delta](delta-9e278fe4-aa9d1dfe.md).
The 0.15.43 to 0.15.48 sync stays in [its delta](delta-2f87c854-9e278fe4.md),
the 0.15.36 to 0.15.43 sync in [its delta](delta-4dd1d058-2f87c854.md),
the 0.15.32 to 0.15.36 sync in [its delta](delta-e73df471-4dd1d058.md),
the 0.15.25 to 0.15.32 sync in [its delta](delta-6ce45c59-e73df471.md),
the 0.15.9 to 0.15.25 sync in [its delta](delta-e43c7ee2-6ce45c59.md),
and WP5's first sync, 0.15.5 to 0.15.9, in [its delta](delta-2eb7ed46-e43c7ee2.md).
Their 551-file, 573-file, 200-file, 169-file, 161-file and 158-file pins and ledgers are in [history](history/).

[The current ledger](hstack-dispositions.json), also available as
[CSV](hstack-dispositions.csv), has one active row per upstream file.
The 554 responsibilities at 0.15.48 remain in
[baseline-dispositions.json](baseline-dispositions.json); the current ledger
retains their `earlier_proposal` fields and the previous decisions for the
13 changed files. Current decisions follow [the revised plan](../PLAN.md).
The inaccessible prototype ZIP contributes no rows or implementation claims.

Each row distinguishes its decision (`port verbatim`, `port with adaptation`,
`ignore with reason`) from its release target and implementation state.
`present` means the named file exists in this repository; it does not claim
observed host or app behavior. Planned destinations may not exist yet.
`external` means reference an installed skill, subject to availability.
Previous deferral decisions remain visible as historical fields. The current
restoration activates benchmark wiring, feature-map contracts and top-level
automatic workflow definitions; their runtime prerequisites and authority remain
separate gates. Layer 2 service execution remains outside this restoration.

## Historical retained 0.1.0 tools

The owner approved eight retained families on 6 October 2026. All eight are now
authored and static-tested: `how`, `why`, `architect`, `arena`, `tdd`,
`blast-radius`, `maintain-verification-skill` and `correct`. Their source and
destination fingerprints remain in the research, design and verification receipts
linked from [retained integration](../retained-integration.md). The current ledger
marked their 25 files present. At that release, `swarm`, `show-me-your-work` and
`setup-hstack` (then `setup-huguesstack`) remained deferred to 0.2. The subsequent approved core
restoration registers those definitions too. The pin, historical snapshots and
private owner originals remain unchanged. Static accounting proves no native
host execution of the eight workflows.

## Reproduce offline

Python 3.9+ and Git are sufficient. No dependency install or upstream code
execution is needed. From the repository root:

```sh
python3 scripts/upstream-diff.py check
python3 scripts/upstream-diff.py diff \
  --from-snapshot docs/upstream/snapshots/pstack-0.15.48.json \
  --to-snapshot docs/upstream/snapshots/pstack-0.15.51.json \
  --ledger docs/upstream/hstack-dispositions.json \
  --output docs/upstream/delta-9e278fe4-aa9d1dfe.md --check
python3 -m unittest discover -s tests -v
./scripts/check-plugin.sh
```

Snapshots retain the raw Git commit, root tree and manifest, plus sorted
pstack blob fingerprints (mode, SHA-1, byte SHA-256 and size). Capture reads
every blob and verifies its Git object hash. Offline validation reconstructs
the complete pstack tree and binds it through the root tree to the commit;
it also verifies manifest bytes, version and commit date. The pin's snapshot
SHA-256 anchors the recorded byte fingerprints. Offline validation cannot
rehash unretained blob bodies; a fresh capture verifies those bodies again.
Unsupported symlinks, submodules, incomplete trees, duplicate paths/JSON keys,
stale ledger fingerprints and missing reasons fail closed.

To recapture from public Git, use a separate bare clone outside the plugin:

```sh
git clone --bare https://github.com/cursor/plugins.git /tmp/pstack-upstream.git
python3 scripts/upstream-diff.py snapshot --repo /tmp/pstack-upstream.git \
  --revision aa9d1dfec8a1e0a24e6cd71fb4f85d8ce66e75cb \
  --output docs/upstream/snapshots/pstack-0.15.51.json --check
```

Capture resolves a ref once and records its full commit SHA. Git replacement
objects are disabled. No checkout, filter, upstream script or consumer app runs.

## Weekly triage

Triage at most once a week. This is a manual maintenance procedure, with no
scheduler or unattended publishing. Compare the current pin with public main:

```sh
python3 scripts/upstream-diff.py diff
```

This fetches main into temporary bare Git storage, validates complete evidence
and writes `docs/upstream/delta-<from>-<to>.md`. Paths are sorted; blob changes
and executable-mode changes are reported. Every newly discovered row is
`pending`. Equal input produces equal bytes; existing output is accepted only
when identical. Different existing content is never overwritten, including
human triage notes. Supply a new `--output` path to preserve an earlier report.
Network/fetch failures stop before report generation.

For a candidate re-pin, capture the candidate snapshot as above at its full SHA
and generate a separate ledger proposal:

```sh
python3 scripts/upstream-diff.py reconcile \
  --from-snapshot docs/upstream/snapshots/pstack-0.15.51.json \
  --to-snapshot /tmp/pstack-candidate.json \
  --ledger docs/upstream/hstack-dispositions.json \
  --output /tmp/pstack-ledger-proposal.json
```

Unchanged rows keep their decisions. Added and changed rows become pending,
with prior decisions preserved. Removed rows move into `retired_items`, retaining
their fingerprints and decisions; a revived path requires fresh triage.
Review every delta row and supply a disposition, concrete reason, release target,
implementation state and intended destinations. Port principles verbatim.
Read playbook and mode diffs before adapting them; never replace the fork with
upstream files. The tool writes only reports or separate evidence/proposals;
it never updates the pin, ledger or plugin automatically.

Commit the reviewed snapshot, ledger, CSV, pin digest and corresponding delta
in a separately reviewed change. The current `check` command validates the
maintained baseline-to-current report and rejects pending active rows. Export
CSV to a new output path with the validated command below, then include it in
the reviewed update. Existing human edits are never overwritten. Until triage and
checks finish, list the candidate delta as pending in [support](../support.md).
```sh
python3 scripts/upstream-diff.py csv \
  --ledger /tmp/pstack-ledger-proposal.json \
  --snapshot /tmp/pstack-candidate.json \
  --output /tmp/pstack-ledger-candidate.csv
```

A changed pin requires matching WP2 receipts and WP3 generator source
fingerprints, or a reviewed update to those receipts. The generator changed at
0.15.25 (readiness now means the app is usable), so its WP3 receipt was
reviewed and now records the 0.15.25 input; its blob and byte SHA-256 must
match the current ledger. A future changed generator requires source review
before re-pinning; stale provenance is rejected rather than silently accepted.

## Attribution

Keep [UPSTREAM-LICENSE](../../UPSTREAM-LICENSE) and the fork's
[LICENSE](../../LICENSE). [WP2 provenance](wp2-provenance.json) names the
source and destination of imported plugin files. Adapted skills/playbooks
retain `source:` annotations. The 24 principles
remain byte-for-byte upstream copies, with attribution in the receipts instead
of altered frontmatter. The checker binds all WP2 receipts and the present WP3
generator's source fingerprints, adaptation disposition and ledger destinations
to the complete inventory. It verifies bytes at every present verbatim ledger destination.
The sync tool itself adds no skills or mobile app code.

## Bundled skills from cursor-team-kit

`deslop`, `control-cli` and `control-ui` are not pstack skills. No row of the
pstack archive or ledger names them. pstack calls them in its workflows, and
hStack bundles them so those steps have local procedures to read. All three
come from `cursor-team-kit/skills/<name>/SKILL.md` in
[cursor/plugins at `ccb5507`](https://github.com/cursor/plugins/tree/ccb5507cec1546dc88135c1139c811e6c59115ba/cursor-team-kit),
under the MIT license, Copyright (c) 2026 Cursor.

- Exact source bytes and Cursor's license remain in
  [provenance/upstream/cursor-team-kit-ccb5507](../../provenance/upstream/cursor-team-kit-ccb5507/),
  outside runtime discovery.
- Each installed skill ships the notice with its procedure. See
  [deslop](../../plugin/skills/deslop/SKILL.md),
  [control-cli](../../plugin/skills/control-cli/SKILL.md) and
  [control-ui](../../plugin/skills/control-ui/SKILL.md).
- The installed bodies are hStack-maintained and may be edited. The provenance
  copy records where each started.
- The `external_skills` receipt in [consolidation.json](consolidation.json) and
  `EXTERNAL_SKILLS` in `scripts/check_core.py` pin the repository, commit, blob
  and SHA-256 of each skill and license. The checker holds the provenance copy
  and the license, and requires each skill to be user-only and to carry the
  shared host invocation contract. It does not compare the installed body to
  the source.
- A newer Cursor pin needs manual review, new provenance bytes, both table
  updates and a reseal.
