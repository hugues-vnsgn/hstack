# Python test roots and evidence limits

The current candidate collects **779 top-level unittest cases**. One is a driver that
separately executes **50 frozen 0.2.0 restoration cases**. Do not add the driver
and its children as independent coverage, or describe historical passes as current
native workflow proof. Subtests are not added to case totals.

| Group | Collected cases | Evidence |
|---|---:|---|
| Historical 0.1.0 contracts | 131 | Unchanged SHA256-bound release archive |
| Current checker, historical 0.1.0 fixtures | 56 | Explicit historical validation mode, package mutations, the Cursor manifest rules and the Google Antigravity manifest, Marketplace listing, hooks and agents rules, each with its own negative case, and the upstream-name guard |
| Historical 0.2.0 restoration driver | 1 | Executes 50 cases inside a separate hash-bound archive |
| Current source/provenance checks | 48 | test_upstream_sync (37), test_retained_provenance (11) |
| Current installed adapters and regressions | 169 | test_host_adapters (144), test_review_regressions (12), test_rereview_regressions (13) |
| Current native-layout contracts | 64 | test_native_layout; canonical source, permissions, host invocation table, seal acceptance, helper receipt, the three bundled Cursor skills from outside upstream (their pinned sources and notices, the user-only and host-contract requirements, one body edit that resealing approves, and 18 drift mutations that resealing cannot approve), budgets (including the explicit list of skills added after 0.2.0 that have no historical context counterpart) and the native-reach lint (a corpus of 49 reviewed contradictions in five line shapes each, 17 correct sentences, the package wiring and a one-entry allowlist), plus the router rewrite: router section pointers and the Principles index, the four dead Cursor frontmatter fields through the plugin check, and five read-only cases on the router and the files it points at (title, host tool names and description, mobile routes, single-source model defaults, the registered `hugues-agent` name and question tool per host, worker definition), and three source-wording cases for issue #48 (the agent finds its own mode file, the Skill-tool rule, the playbook headers), and the models file a linked worktree reads |
| Current progressive-disclosure contracts | 16 | test_context_disclosure; retained rules, mandatory phase reads, complete declared source inventories, the skill-list budget (including its pinned pre-PR `a67df90` point), YAML-description quoting, the router's initial read set against `main`'s pinned read set and bound resources |
| Current installed-tolerance regressions | 48 | test_installed_tolerance; bootstrap dependencies, host metadata, Claude Code session markers (the accepted `.in_use/<pid>` and `.orphaned_at` shapes, twelve look-alikes that still hold, and symlinked marker names), unreadable folders, umask modes, every spelling of a raw skill read, normalized paths (`.`, `..`, letter case, repeated slashes), open quotes and split code spans, every revision/syntax a skill-body guard must still check, a helper command's operand, and a rejection matrix of 2,330 cases (401 `read-workflow`, 1,862 `translate-plan` and 67 in-plan cases) over all 67 bundled skills, the legacy aliases of the 60 that have one, consumer and external paths, with symlink and traversal cases and positive controls |
| Current setup-to-proof contracts | 19 | test_setup_proof; the optional verification offer and its mobile recipe requirement, native holds, host handoffs, model tiers, Fable's two panel seats with no hardest-tasks role, a Gemini 4 model beside Claude in every default with no Codex model, setup's `agy` detection and its model sections naming no Codex model, Gemini 4 Carbon's detection, its `high` cap and its place as the Fable seat's first panel seat only, in Orca the hook at the end of step 1 and the Orca agents reference's detection, routes, display, same-vendor rules, step 6 text and observed and unobserved lists, the budget migration and setup's host-only header, and installed mobile-proof reads from an external consumer with a decoy path. Includes rejection of absent, failed or text-only screenshot reads in native evidence. These nineteen cases check source/commands and evidence parsing, not host or device execution. |
| Current bundled mobile guidance | 8 | test_mobile_guidance; installed ten-context selection contract, the concurrency reference's settings rule, the Swift baseline's availability row, scoped skill controls, reference resolution, review and native-forensics hooks, ten-lane preservation and authored inventory mutations. These are delivered-source contracts, not device journeys. |
| Current helper and language rules | 5 | test_helper_language_rules; command routing and resolved helper link, per-command exceptions and Gaps, reviewer baseline template, both-host worker briefs and portable lens links. Delivered-source contracts only. |
| Current native execution helpers | 98 | test_native_exec and test_native_exec_review; 94 controlled installed CLI cases, one live toolchain case that runs a real `swift test` and skips unless Swift 6.4 or later is installed on macOS (or `HSTACK_LIVE_SWIFT=1` is set), two installed workflow/evidence contracts and one collection/accounting guard. Native project observations run separately. |
| Current UI adapter contracts | 7 | test_ui_motion; the router's UI route beside the mobile routes, every reference the adapter names shipping and leading back to the neutral rules, the motion, touch and keyboard review row, the shipped MIT notice and its adapted-file list, the Motion spring guard (a `duration` spring, or a `visualDuration` one without `bounce`) with the source's bad line as a positive control, the neutral and web references keeping their platform, one home per copied threshold, and no playbook routing to the adapter. Delivered-source contracts, not feel observations. |
| Current UI worst-case contracts | 12 | test_ui_worst_case; the adapter's row naming the worst-case reference, the neutral rules, catalog, truncation policy and Broken, Ugly and Fragile report, content that moves with its Mis-tap, Jump and Jitter report and recording evidence, a SwiftUI and a Compose answer for each native need, each platform's syntax kept in its own section, the web block's list of what layout-shift measurement misses, one cause per web row, the switch and fixtures kept out of release builds, one home per copied value, no playbook or control-ui file naming the reference, the review lens's Worst-case data row, and the notice and ADR listing what was adapted and the source's report-then-stop rule left out. Delivered-source contracts, not layout or shift observations. |
| Current UI variants and taste contracts | 8 | test_ui_variants_taste; the adapter's rows and applicability lines sending a Prototype run that compares UI directions to the variants reference and the user's UI corrections to the taste reference, never as an automatic end-of-run step, with the taste stop tied to reflect's gate and no playbook gaining one; the variants reference's direction count, one-variant display, fixed bottom-center switcher, keys and `?v=N` parameter, scratch-target native analog marked unobserved, neutral hand-off table and separate recommendation, cleanup limited to what the run created, and a reasonless pick becoming a question; the taste reference's five signals, user-made diffs only, the data rule, *inferred* reasons, class-level rules, a dated `<YYYY-MM-DD>` comment, the `AGENTS.md` or `CLAUDE.md` pointer, `prune`, an Approval section that links reflect, lists instruction-file edits, writes nothing unapproved, never commits or pushes, and writes nothing in an unattended run, recall's transcript lookup with no host folder hardcoded, and the structural-encoding link; both references named in the notice, ADR 0008, the installed inventory and the payload; the Prototype playbook at its pinned upstream bytes; reflect at its sealed receipt; and no playbook, reflect or recall naming either reference. Delivered-source contracts, not observed runs. |
| Current headless worker runner | 43 | test_worker_runner; the runner's command table for Claude Code and Antigravity at each access level (Antigravity never gets `--add-dir` or `--mode auto`, and an allow list becomes one `--settings` object), model ids with and without an effort suffix, the denied, failed, done and blocked classification order, an `agy` `SUCCESS` that denied a tool, a Claude error reported with subtype `success`, the last of several result events, stdout that is not JSON, the three files a run writes, a failed rename that leaves no status file, a timeout that kills the harness's process group, a missing CLI and a rejected job, plus seven quota cases over the recorded `agy` 1.5.28 `agy usage` JSON: each model's pool, an empty five-hour or weekly bucket with its reset or `no reset shown`, an unknown model and unreadable usage that never block, a missing pool group that reads unreadable and names the group, an Antigravity job blocked before it runs, a skipped check, and the `--check-quota` flag, plus two startup-trim cases: a Claude Code job's default `--setting-sources project --strict-mcp-config --mcp-config` with an inline empty server list and the plugin dir kept, and `trim_claude: false` and Antigravity keeping the full setup, plus nine hardening cases: a non-zero exit that fails a `done` result, a status file without the internal harness error, a refused group kill that stays a timeout, a detached descendant holding stdout that does not hold the timeout, a CLI that exits with a result while a descendant holds stdout read as `done`, `SIGTERM` and `SIGHUP` that kill the CLI while no MCP file exists, a Claude Code brief that starts with `---` sent on stdin while Antigravity keeps it in argv, a brief over 256 KiB that reaches a CLI that starts reading after the first poll, and job defaults with a null `allow`, beside the rejected-job case now covering field types, plus ten runner-hardening cases: a bad job field, a missing brief or schema and an unknown harness that end `failed` in the status file, a job file with no readable `id` or `out_dir` that exits 2 with no status file, a parser `AttributeError` that ends `failed` and keeps the raw output, an unwritable `out_dir` that exits 2, `HINDSIGHT_DISABLE_HOOKS=1` in the environment of each CLI and of `agy usage`, an Antigravity brief over the size limit that fails before any CLI runs, a Windows start in a new process group, a Windows stop through `taskkill /T /F` with three fallbacks to `kill`, and three `files_changed` cases for edit, owner-approved, read and blocked jobs. Stub `claude` and `agy` executables, not live runs. |
| Current Rust guidance | 5 | test_rust_guidance; the host contract's Rust row and its scope page reaching the baseline, the baseline's read of the crate configuration, the seven ordered gates and the missing-tool rule, every shipped reference linked once under a load condition, and the baseline's 60-line cap. Delivered-source contracts only. |
| Current SQL guidance | 5 | test_sql_guidance; the installed host row and SQL scope page reaching the body before SQL, migration or schema files, app queries and table plans, the user-only controls on every host, the safety line and the three gates in the body, its 80-line cap, and every shipped reference linked from the body and resolving, with each engine reference naming its plan tool and throwaway database. Delivered-source contracts only. |
| Current setup detection script | 22 | test_setup_detect; `plugin/skills/setup-hstack/scripts/detect.py` with stub `agy`, `orca` and `codex` executables on `PATH` and the recorded `agy` 1.5.25 and 1.5.29 model lists, `agy` 1.5.28 usage and Orca 1.4.306 agent and model lists: each source's models and the exact commands run, none of them a prompt, Orca asked only in a pane or a bot with the bot token never printed, including by the command line with the token in its own environment and stubs that echo it, Orca's aliases, `[1m]` ids, models with no efforts and cross-family ids left out, a missing or failing CLI that detects nothing and says why, an alias that counts for its ID unless `ANTHROPIC_DEFAULT_<FAMILY>_MODEL` or Bedrock says otherwise, other CLIs found but never run, the step 1 command in the skill, the step 3c line per role or seat with each fallback's route or reason, a pane that cannot start an Orca-only model and a bot that cannot start an `agy`-only one, a bot that gives a `gemini-4-*` alternative no route when `agy models` reads without error and does not list it, so with Orca 1.4.306 and `agy` 1.5.29 no Neon or Carbon seat runs, every pair is flagged and each offer names Hydrogen, and a bot that keeps Orca's list and marks the line unverified when `agy models` is unreadable, the step 5 shape as the default table, the same-vendor flags per review line with the one-vendor note, the move offer and its Gemini Models quota, and the missing `--parent` note, a host where only Gemini runs flagging every pair, a pool with no seat on another vendor flagging only `arena cross-judge pool`, `inherit-parent` seats and builders, a missing line left unchecked, step 6's review and second-vendor seats with the Gemini Models quota read once and an Orca seat's quota marked unobserved, and the command line's four sections, its `--json` form and no bytecode written into `plugin/`. Stub executables, not live runs. |
| Current repository tooling | 14 | test_repo_tooling; `scripts/worktree.sh` placing a new branch beside the repository on a freshly fetched `origin/main` with no upstream, printing a held branch's worktree, attaching an existing local branch where it stands, tracking a branch that exists only on origin, making a hand-deleted worktree again, basing a parallel writer on its owner and refusing other branch names; the plugin check naming a worktree inside the repository; and `scripts/check_docs.py` rejecting a quoted fact that drifts from its source, rewriting every test count from collection, reporting a table that counts a module twice without rewriting it, rejecting an instruction that names a missing path or untracked skill, and holding each ADR file to its own number |
| Total collected | 779 | Current, mixed and historical scopes remain distinct |

The [native setup-to-proof check](../tests/setup-proof.md) runs separately on an
authorized Mac. Its real iOS UI tests and Claude sessions are not included in the
779 Python cases. The opt-in CI workflow requires a provisioned native runner.
The source maintenance workflow runs `scripts/check-all.sh` on pull requests
and pushes to main; it does not run native host or device probes.

The 131 historical modules are test_wp2_contract (45), test_wp3_contract (15),
test_retained_design (7), test_retained_research (8), test_retained_verification (6),
test_retained_integration (26) and test_lane_evidence (24). Their root is
`release_root()`. No frozen archive was modified to make a current test pass.
The newly retained 0.2.0 archive is the original `509cbec` Git tree, not the
0.3.0 layout. Its 50 restored-contract cases remain historical evidence.
Main collected 349 cases. Moving those 50 behind one driver and adding 29
native-layout plus eight disclosure cases gives 337, without dropping the frozen
50 executions or counting them twice. The preceding native candidate had 329.
The review-fix pass adds five native-layout and nine installed-tolerance cases,
giving 351. The historical driver now also fails when any nested case is skipped.
Restoring upstream's router design adds one skill-list budget disclosure case,
giving 352. PR 1 fix round 1 adds one native-layout case (an unknown skill body
still refuses translation), one disclosure case (YAML-description quoting) and
two installed-tolerance cases (a bundled skill's exact SKILL.md path now
translates and reads; round 3 reversed both), giving 356. PR 1 fix round 2 adds two native-layout
cases (the native-reach lint rejects a reintroduced contradiction, and passes
the reviewed auto-load-disabled sentence), one disclosure case (the pinned
`a67df90` pre-PR skill-list point recomputes to 46 skills and the Issue's
cited character count) and four installed-tolerance cases (a skill-body guard
still fires at every Git revision and unsupported shell form, and
`hugues-mode`/`setup-hstack` stay native-only for both `read-workflow`
and `translate-plan`), giving 363. PR 1 fix round 3 takes the helper relaxation
back out: the cases that translated and read a bundled SKILL.md become
refusals, and seven installed-tolerance cases are added (the six-case
rejection matrix over every bundled skill, alias, consumer and external path
and plan form, and a consumer-symlink case) with two native-layout cases (the
reworked native-reach lint now has a reviewed-contradiction corpus, a
package-wiring case, a correct-sentence case and an allowlist case, replacing
two), giving 372. PR 1 fix round 4 adds no case: it adds ten contradictions
and four correct sentences to the lint corpus (the mobile-workflows sentence,
the fresh-worker read of "any bundled skill", and host-loading spellings), widens
the lint to catch them and records its limits in the corpus file, and extends
the adapter-partition case to the mobile adapter's recorded replacement, so the
total stays 372. The router rewrite (issue #22) adds seven native-layout cases
(the router-section and Principles-index check with its mutations, the four dead
frontmatter fields run through the plugin check, and five read-only cases on the
rewritten router and the files it points at) and two disclosure cases (the
router's initial read set recomputes smaller than `main`'s, and drift in the
pinned `a67df90` read-set fixture is rejected), giving 381. Its fix round adds two
more read-only router cases (the scope words that positive rewrites had dropped, and
the per-host registered `hugues-agent` name and question tool), giving 383.
The skill-path normalization fix adds two installed-tolerance cases (normalized
paths, and open quotes or split code spans), giving 385. The 0.3.0 release adds
no case, so the total stays 385. Issue #26 adds seventeen installed-tolerance cases:
seven shell-expansion bypasses, the skill-directory allow-list, quote and helper
operand checks, backtick-comment bypasses, unrelated-shell controls, explicit
Markdown prose, safe and rejected fenced/indented-code, malformed spans, emitted helpers
under skill-directory installation paths, and translation of all three
bundled Markdown plan templates with both execution-playbook choices, plus
every inline fragment translated separately as command input, giving 402.
The PR #41 review adds four installed-tolerance cases for expansions immediately
after a skill-directory name, shell backticks around a skill-name token, rejected
Markdown container code blocks, and nested checklist translation with indented-code
controls. That brought the total to 406. The existing 1,840-case rejection matrix remains intact.

The approved-proof candidate adds 42 installed-command cases.
MacOS write tests observe actual process/child/alias denial; other platforms skip
those cases and do not acquire observed support. Proof cases validate protected
record consistency and readable artifact bytes, not authenticated approval,
independent process identity or semantic truth of images. Native worker journeys
and mobile observations remain separate gaps.

Current adapter cases execute the public installed Python entrypoint in disposable
external consumer directories, including Node plan validation when available.
Bindings cover canonical files, metadata, adapters, runtime code and permission
modes. Tests reject missing/extra files, symlinks, world-writable files,
changed executable bits, bootstrap execution before verification, poisoned
bytecode caches, consumer path ownership errors and unsupported shell shapes.
No SKILL.md is returned by `read-workflow` or translated by `translate-plan`:
every spelling (a bundled skill's exact path or legacy alias, a wrong prefix,
an absolute path, a consumer, external or model-invocable skill, at any Git
revision or shell form) is rejected, so no helper read can stand in for a
native invocation or for the agent's own file read of a user-only skill.
Tests do not simulate a successful host permission decision.

The unchanged activity parser is exercised with synthetic Claude/Codex records,
relative contexts, malformed/unsupported inputs, empty sources, duplicate/deep
JSON and unknown PR metadata. Candidate-specific holds and exit 2 remain required.
The active/pinned-chat gate stays separate. No real transcript was read and no
real worktree was deleted.

Native-layout cases compare all 67 public names (60 from upstream, three from Cursor's `cursor-team-kit` and four hStack-authored language baselines) and modes, archive/source identity,
canonical mapping, workflow phase/cardinality/fallback constraints, the
reviewed host invocation table, consumer boundaries and a measured source-context budget.
Hash resealing cannot approve a lost phase gate or changed invocation policy.
Invocation metadata checks use effective fields, rejecting duplicate fields and
comment decoys. Plans containing only bound workflow reads pass the plan gate
without an incidental consumer Git read; missing binding markers still fail.
The budget uses bytes and characters/4; it is not measured host context.

Complete persisted-transcript compatibility, completed worker dispatch, Codex
invocation, mobile device journeys and forge/cloud/loop execution remain
unverified. Claude Code discovery and the router's firing were observed in the
[skill-list host validation](skill-list-host-validation.md), the
[router eval](hugues-mode-router-eval.md) and the
[router interactive check](router-interactive-check.md), each bound to its own
commit. Earlier native observations are bound to their original revisions.
Historical Bun/TypeScript helper results remain separate from any new
run recorded in the implementation evidence.
The required-context change adapts the watch-pr sources and adds nine Bun
cases. On October 20, 2026, `bun test ./watch-pr` passed all 65 watch-pr cases
with Bun 1.3.14. These cases are separate from the Python totals above. The
dependency inputs remain unchanged. The Node plan checker also changed and
has current Python/Node integration coverage. The disclosure-pass
Bun/TypeScript run was blocked before execution by sandbox preflight `EPERM`. The
review-fix pass ran it on a scratch install of the candidate: Bun 1.4.2,
`bun install --frozen-lockfile` through the session proxy, 52 of 52 `bun test orch
watch-pr` cases and strict `tsc --noEmit` for watch-pr passed. That run is outside
the Python suite and is not counted above. See the
[helper input receipt](HELPER-INPUTS.json) and context report.

Issue #37 adds nineteen installed verification-contract cases, bringing the then-current
total to 425. Eight review regressions cover whole-plan changes, receipt labels,
rejected rulings, sibling worktrees, fetched-main identity, divergent main, and the
real plan template through both installed helpers, plus attaching and removing
receipts without triggering approval. Ruling authentication and owner write isolation remain workflow
requirements; these synthetic Git fixtures do not prove either in a live host.

Issue #36 and its review fixes add eight payload-policy and evidence-parser cases, bringing the total
to 439. Its [opt-in native regression](https://github.com/hugues-vnsgn/hstack/blob/v0.4.0/tests/payload-boundary.md) runs separately;
the [observed receipt](https://github.com/hugues-vnsgn/hstack/blob/v0.4.0/docs/payload-protection-proof.md) distinguishes native probe
results from unobserved writers and full-program execution.

The PR 54 retrospective adds two runner CLI cases, bringing the current total to
441. Their 30 subtests include six valid holds and 24 forbidden helper attempts.
Before the fix, all six orch-attempt subtests incorrectly passed the runner's
hold validation. The other helper attempts were already rejected.

The upstream 0.15.25 merge adds one native-layout case, bringing the current total
to 442: the context inventory lists the four skills added after the 0.2.0
release (`hugues-help`, `in-your-own-words`, `ketchup`, `sharpen`) by name, and an
unlisted new skill or a missing listed one still fails the measurement. It also
rebinds existing cases to the new pin: the upstream-sync and retained-provenance
fixtures follow the 0.15.9 to 0.15.25 delta, while the 0.15.5 snapshot and
ledger (`docs/upstream/history/`) still back the Appendix A path list and the
regenerated historical delta, and the
installed-tolerance rejection matrix grows with the four new bundled skills and
their legacy upstream-path aliases from 1,840 to 1,980 cases.

The hStack rename (0.4.0) adds two native-layout cases, bringing the current total
to 444: every plugin file that names `.hstack/models.md` must also say to read a
legacy `.huguesstack/models.md` when the new file is absent, and setup writes only
`.hstack/`. It also moves the existing assertions to the new names (`setup-hstack`,
`.hstack/`, `hstack-native-v1`, `hstack-program`, `hstack-dispositions`). The seven
historical modules keep the old names where they read the frozen 0.1.0 tree, and the
context measurement renames the setup skill's path in the frozen 0.2.0 and baseline
archives without editing them.

The same release adds four source/provenance cases, bringing the current total to 448.
They bind the retained bytes of hstack-alpha (retired predecessor, a different project whose
GitHub repository was deleted on 2026-10-16): the receipt note names the deletion and the
retained location, each cited input hashes to its retained copy, every `source:` line in
`hugues-mode` cites a file that is retained with the receipted hash, and the thirteen
files those retained Markdown files link to match their recorded hashes. The copied
KMP/CMP practice app under `tests/fixtures/kmp-compose-ios-pilot/` is data for later
mobile work and is not run by any case.

The PR 47 review-fix check ran all 439 cases on Python 3.14.7 successfully.
On macOS's Python 3.9.6, the eight payload-policy cases pass and the full run has
438 passing top-level cases plus one failing historical 0.2.0 driver. Its frozen
nested loader requires tar extraction-filter behavior absent from that stdlib;
its older extraction modes also fail frozen integrity checks. The current outer
loaders support hash-verified extraction on 3.9, but the frozen archive and its
assertions remain unchanged. This is a historical compatibility gap, not a
Python 3.9 full-suite pass.

Issue #53 adds three public-interface cases, bringing the current total to 451:
the optional Claude macOS mobile recipe preserves the payload denial, preparation
proves the disposable copy writable without claiming enforcement, and mobile
preparation copies the fixture and records exact gate argv. The unsafe-request
matrix also covers unsupported hosts, absent opt-in, invalid JDKs, payload write
roots and malformed domains. PR #55 review adds three more cases, bringing the
current total to 454 with 14 payload-policy cases: broad explicit tool roots and aliases, inward JDK links,
and Claude permission-mode ambiguity. The invalid-domain matrix also rejects
wildcards, ports, malformed labels and non-ASCII names. Legacy consumer/evidence
behavior remains covered. These remain source/CLI checks.
Native mobile observations and remaining gaps are recorded in the
[issue 53 receipt](https://github.com/hugues-vnsgn/hstack/blob/262397d513bc69545fb1cc27535860aa8202e516/docs/mobile-payload-proof.md).

The issue-28 candidate adds 38 installed-command cases. These observe
local process groups, kernel locks and blocking command waits with synthetic
consumer records. Native dispatch enforcement, complete host usage delivery,
mobile restoration and real fresh-session pickup remain deferred trial gaps.

Issue #30 adds nineteen installed mobile-coverage cases and three plan/proof
integration cases. Matrix
subtests are not added to this total. Real host/mobile trials remain deferred.

On 2026-10-17, issue #77 withdraws payload protection. The fourteen
policy-fragment and helper-readiness cases go with the two host-tool verbs they
covered, and one installed-command case checks that the bound CLI now rejects
both as unknown verbs. The two runner CLI cases go with the native
payload-boundary regression script they checked, bringing the current total to
541. The `worker-run` overlap case now accepts a writable scope over the
installed plugin root and still rejects one over the owner control directory,
and the approved-roots case no longer lists the plugin file or the binding as
protected. The binding, guarded-read and drift cases are unchanged.

On 2026-10-17, issue #80 removes approved proof, the `worker-run` sandbox and
program control. The 46 approved-proof cases, including issue #30's three
plan/proof integration cases, and the 38 program scheduling/recovery cases go
with the `program-check`, `artifact-hash`, `decode-design`, `worker-run`,
`run-control` and `run-wait` verbs they covered. Issue #77's case that rejects the
withdrawn payload-protection verbs moves to test_host_adapters and now also
checks that the bound CLI rejects the six removed verbs as unknown, bringing the
current total to 458. Remaining runtime drift, bytecode and binding cases still
cover the four runtime modules that stay.

On 2026-10-17, issue #81 removes risk-based mobile coverage and returns plan
validation to upstream's fixed rule of ten live lanes. The nineteen risk-coverage
cases go with the validator, risk catalog and selection guide they covered. One
new installed-command case in test_host_adapters checks that the bound
`plan-check` accepts a ten-lane plan, with or without frontmatter, and rejects an
eleventh lane or a risk-based live heading, bringing the current total to 440.

On 2026-10-17, issue #82 removes the verification-contract gate. The nineteen
verification-contract cases go with the `plan-compare` verb, its comparison
helper and the contract reference they covered. The test_host_adapters case that
rejects withdrawn verbs now also checks that the bound CLI rejects `plan-compare`
as unknown. One new installed-command case checks that the bound `plan-check`
accepts a plan whose Verdict and merge section holds upstream's own boxes and no
verification-contract box, bringing the current total to 422.

On 2026-10-17, issue #83 removes the Claude stack-permission preflight and the
Astra High PR review policy, and puts upstream 0.15.25's wording back in the
router. The two router cases that pinned the rewrite's own wording, autonomy
placement and the scope of restated obligations, go with it, bringing the
current total to 420. The Principles index case now checks upstream's naming
rule, a bold title in kebab case or a given name. The installed-binding drift
cases no longer list the deleted policy file.

The bundled `deslop` skill is a copy of Cursor's `cursor-team-kit` skill, not an
upstream skill, and adds two native-layout cases. One binds the installed skill to
its pinned Cursor source, the license notice and the two allowed additions. The
other changes the installed body, the retained source copy, the shipped notice,
the user-only metadata and the receipt in turn, reseals after each change and
expects the core check to reject it. The existing cases now expect 55 public
skills, list `deslop` among the skills added after 0.2.0 and compare the
startup-metadata budget with `native_before` over the 50 skills both declare.
The installed-tolerance rejection matrix grows from 1,980 to 2,000 subtests with
the new skill, which has no legacy upstream path. These are source
checks of files and wiring. They do not show that a host lists, loads or runs
`/deslop`.

Issue #48 adds three native-layout cases.
One checks that `hugues-agent` keeps its preload and finds `hugues-mode/SKILL.md`
in order: the parent's path, the base directory Claude Code shows, then a search
of the installed plugins. One checks that `host.md` and the agent header both say a
bundled user-only skill is never a Skill-tool call and that `/<name>` means reading
`../<name>/SKILL.md`. One checks that the three playbook headers lose the clause
that held a step on denied invocation while keeping `read-workflow` and
`plan-check`. The native-reach corpus gains two contradictions (a Skill-tool call on
`no-comments`, and on each bundled skill) and two correct sentences (the rule as
`host.md` and the agent header word it). These are source checks of wording. They
do not show how Claude Code behaves with it.

Merging `main` into the #78 branch brings in the deslop cases and the three #48 cases
above, so the total at that merge was 425.

Issue #44 adds two installed plan-check cases. They verify checker identity from a
Gitless install with a consumer decoy and a real consumer commit, and from a tracked
plugin checkout on validation failure. The collected total is 427.

Issue #75 adds three installed procedure-contract cases, bringing the collected
total to 430 after the #44 merge. They read the bound mobile workflows and references through the
public helper and check preflight ordering and records, both host-baseline
branches, tool examples and reached-step evidence. These check installed
instructions, not host or device behavior.

Issue #34 decisions 2 and 3 add two installed phase-guidance contracts, bringing
the collected total to 432. They check native skill-default and existing-target
placement across the named workflows, plus durable store precedence and retained
helper arguments. These validate delivered instructions, not native skill discovery
or coordinator recovery behavior.

The control-skill bundling keeps the 432 collected cases. The two existing
Cursor integrity cases now cover `control-cli`, `control-ui` and `deslop`,
including six mutations per skill. The current installed-tolerance matrix has
2,040 subtests. Both control skills enter the declared metadata inventory; the
CLI scenarios also count the complete `control-cli` body as a candidate-only
input, with historical columns unchanged.

The release 0.5.0 pretest fix adds one native-layout source-contract case for Codex catalog selection and complete skill-file reads while preserving native-only holds and worker-role boundaries. The collected total is 434. This checks delivered instructions, not fresh-host behavior.

The release 0.5.0 pretest fix adds one native-layout source-contract case for the required local PR title and body under a publication hold or absent remote or forge. The collected total is 434. This checks delivered instructions, not fresh-host behavior.

The F3 helper-setup source contract adds one installed-adapter case. Collection on the rebased branch gives 435 top-level cases, with 78 in test_host_adapters and 56 in test_native_layout. The setup case also retains gap reporting, operation and gate holds, permitted native local substitution for cloud, and real race execution. These are source checks, not fresh-host proof.

The F4 no-todo-tool translation adds one native-layout source-contract case. Collection on the rebased branch gives 436 top-level cases, with 57 in test_native_layout and 78 in test_host_adapters. It checks the conditional Markdown checklist, agent-store rule, verbatim steps before step one, ongoing done or skip records, and the filename in the reply. These are delivered-instruction checks. Fresh-host adoption remains unobserved.

Issue #105 adds six installed mobile-guidance and inventory cases. Collection
gives 442 top-level cases. The nine selection contexts are instruction contracts
through an installed plugin in an external consumer, not observations of native
host loading. Reseal mutations reject missing authored inventory, model-invocable
metadata, changed path scopes and implicit invocation. The current tolerance
matrix covers 59 skills and 2,080 subtests. Frozen archives remain unchanged.
The disclosure test keeps initial routing and the CLI bug fix strictly below
their historical source inventories. The TypeScript feature is bounded by its
historical inventory plus the measured host selection row, at most 128 bytes.
Installed contracts also check that mobile plans load lane scenarios and the
review lens before step 4 writes live lanes, and that bug-fix step 6 supplies the
lens to Opening a PR's interrogate review, including top-level PR authors. Historical measurements and test
counts remain unchanged.

Issue #105's native execution helpers add 35 cases. Collection on this branch
reports 477 top-level cases before round 2. The public installed CLI cases pin exact argv,
cwd and environment overrides, raw output bytes, process states, literal test
counts, failure diagnostics, zero/all-skipped results, report gaps and target
mismatches, independent retry attempts, bounded output, native inspection and
post-cleanup retention. Two installed resource contracts check workflow wiring,
artifact identity and the impractical-test exception. These contracts do not
observe a host following those instructions.

Separate local observations exercised SwiftPM with one passing test, Xcode with
one passing iOS UI test and the KMP fixture's Gradle task with three passing
native tests. The owned simulator was deleted and retained reports reopened
after scratch cleanup. These are helper observations, not fresh Claude Code or
Codex consumer journeys. The host/domain matrix and an observed consumer
impractical-test journey remain gaps for the later #105 phase.

Issue #105 round 2 adds 25 installed public CLI cases. Collection on main's
merged language-guidance base reports 502 top-level cases, including 60 native
helper cases. Captured native XML, JSON and logs pin XCTest skip visibility,
Swift Testing primary/disabled/multiple-issue counts, expected xcresult failures,
compiler and Gradle causes, explicit omission flags and report manifests. Other
cases cover argument ownership, Xcode actions and metadata modes, XML aggregate
limits, interrupted builds and Unicode output-budget convergence. These are helper-boundary tests. Fresh native
host/domain workflow evidence remains deferred.

Issue #109 adds five installed wording contracts for helper routing and portable
language-baseline handoffs. Collection gives 507 top-level cases. The context
bounds account separately for the command routing row and scope sentence, capped
at 240 bytes, and the worker-baseline brief paragraph, capped at 560 bytes. The
existing budgets still bind all other source. These contracts do not establish
Claude Code or Codex compliance with the revised text.

Issue #110 adds six native-layout wording cases and one installed sandbox-guidance
case. Collection gives 514 top-level cases, including 63 native-layout and 16
progressive-disclosure cases. Existing checklist assertions now require complete
continuation text and evidence at each reached step. The new cases cover narrow
regression reads, coordinator exclusion and stall replacement, fork isolation,
every host translation row, both agent model headers, worker disclosure and
Codex sandbox guidance. Scoped source allowances count the changed #110 guidance
while preserving the bounds on unrelated text. These check delivered instructions.
Claude Code inheritance and post-merge U3 behavior remain unobserved here.

Chief review of #113 extends the existing narrow-reading-list case to require
the native execution adapter at its absolute installed path and helper use for
regression-worker build/test commands. Recollection remains 514 top-level cases.

Issue #109's helper PR contributes 26 cases, including 14 chief-review regression
and accounting cases. Collection after the PR #113 rebase gives 540 total cases
and 86 native execution cases. Current totals above are checked against discovery;
the earlier 507-case wording-contract paragraph remains historical. Verbose native
failure previews, ERROR/skip states, device errors, shell-sensitive target input,
failed-run noise filtering, pass silence and Git status failure/timeout behavior
are verified at the helper boundary. A device `@Ignore` observation remains a gap.

Issue #124 stops comparing the installed `control-cli`, `control-ui` and `deslop`
bodies to their Cursor source. The two Cursor integrity cases are renamed and keep
540 top-level cases. The mutation case now has seven subtests per skill: a body
edit that a reseal approves, and six that it cannot, including a removed host
contract. The paragraphs above describing the two allowed additions and six
mutations are historical.

The upstream 0.15.32 merge adds no case and keeps 540 top-level cases. It rebinds
existing cases to the new pin: the upstream-sync fixtures follow the 0.15.25 to
0.15.32 delta, and the 0.15.9 and 0.15.5 snapshots and ledgers still back the
two historical deltas, which regenerate byte for byte. The skill counts move
from 59 to 63, and the list of skills added after 0.2.0 names the four new
skills. The rejection matrix grows from 2,080 to 2,220 subtests with them and
their legacy upstream-path aliases. Three principle bodies that were still
byte-identical to the pre-restoration baseline took upstream's rewrites, so 7
remain identical. The all-frontmatter upper bound moves from 16,000 to 18,000
bytes for the four user-only skills; the per-turn skill-list budget is
unchanged. The bug-fix context bound now allows growth in files that are
byte-identical to their pinned upstream source between the baseline pin and
the current pin, which covers the two principles upstream rewrote.

The host.md harness-shape change (issue #136, multi-host P2) adds two cases. `test_upstream_harness_rows_are_mapped` reads
upstream's `docs/harness/claude-code.md` from the archive the pin names and checks that each
first-column cell of each upstream table is a cell of the same-named table in `host.md` or
`host-workers.md`, a key of that table's entry in the test's `DROPPED` map with its reason,
or a key of its entry in `GAPS`, the rows hStack leaves open. Subtests build an archive with
one extra row and expect the case to name it, add `Task` to upstream's Cursor-only features
table, which `DROPPED` lists only under Tools, and add the transcripts row, which `GAPS`
lists only under Paths. Further subtests pin the five coordinator rulings in the
`host-workers.md` cells: the `readonly` precedence, the one model rule, `resume` with the
result's text, the drop rule and the cloud row. Fix round 3 adds subtests for the model
precedence (setup-hstack's ` or ` rule first, a skill's fallback only for a rejected value), the
blocked-seat definition, the Claude Models row as the alias-while-alias-only starting value,
the removed `generalPurpose` mapping and the coordinator creating the worktree. Fix round 4
adds subtests that every `generalPurpose` call in the skills, with `readonly: true`, `false`
or no `readonly`, reaches a `general-purpose` row, and that the Claude Models row maps a role
value such as `claude-opus-5-5 xhigh`.
`test_host_pages_follow_the_page_shape_and_the_index_lists_them` checks each page under
`plugin/adapters/hosts/` for the ten rows in order and a skip line, and checks that the
index lists exactly the pages that exist. `orca.md` is the first page. The test's
`HOST_PAGES` table gives each page its index list and the words only its skip line may use,
and the index stays at most 1,750 bytes, a cap the owner raised from 1,500 on 2026-10-28.
Synthetic pages prove each page and index check can fail. A subtest checks that the shared ADE rule is stated once, in the README, and that the
README repeats the three tests the door names and points back to `host-workers.md`. Another checks that the README names the
door's unobserved limits and that ADR 0004 lets a session outside every listed ADE and agent
read at most the index. Both cases are source checks of wiring and
observe no session. Four existing cases moved a pinned phrase with its
rule: the `AskQuestion`, `poteto-agent` and worker-pointer assertions, the todo-checklist
section name and phrases, the translation-table rows and skip-line sentences, and the
guidance-byte accounting in `test_context_disclosure`. The accounting computes each issue
110 exemption from `ae7cec3` with `git show` and exempts exactly those bytes. The `Cursor-only
features` section that replaced issue 110's `host.md` text is 1,372 bytes against 1,185 at
`ae7cec3`. Its 187-byte growth is pinned and counts against every bound, so no exemption rose
and the host.md cap stays 1,300. The worker allowance stays 500 bytes and the new `Subagent
fields and models` tables are not exempt. Since fix round 4 the door is one sentence at the top of
`host-workers.md`, and `check_core.py` reports a missing door. A subtest checks that it is
the only line in a `plugin/` Markdown file outside the index that names `hosts/`, and that no
measured scenario reads a file there. The same case asserts that the `host.md` opener links
mobile applicability. The
Git-translation subtest is keyed to the hash-pinned baseline sentence, not to a reason's
wording. The todo-checklist case checks that the checklist rule sits under the Tools
table, not in one host's column, and resolves its Playbooks link to the router. The
`poteto-agent` mapping sentence in `hugues-agent` by host went, with its assertion in
`test_native_layout`, because the rename list and the per-host line state the mapping. The
checklist's three step-fidelity sentences went from `host.md` to the router's Playbooks
section, which already carries them and is already asserted.

The P2 fix round 5 host-detection hook adds eleven cases. The Cursor host work adds
seven more in `test_host_adapters`, and the review-1 fix round adds seven more
there and seventeen in `test_check_plugin`. A later merge of two near-identical
Cursor path tests removes one, so the Cursor work nets thirteen in
`test_host_adapters` (91 to 104) and seventeen in `test_check_plugin` (27 to 44).
This release's fix round adds the shared matcher regression, so 105 sit in
`test_host_adapters` and 584 top-level cases collect.
The `test_host_adapters` additions cover the Cursor activity reader's honest
coverage: a Cursor operation that names no absolute path holds, the observed
tools that touch no file are inert, the observed Shell argument keys are
accepted, an unknown provider is an error rather than a silent skip, the
turn marker accepts only the observed shape, and two fixtures built from the
owner's real chats, with every value replaced, read as reviewed records.
The `test_check_plugin` additions give each Cursor manifest rule its own
negative case, so a rule nothing exercised cannot rot unnoticed.
`test_host_adapters.HostDetectionHook` reads the hook's manifest and script: one
`SessionStart` command hook that resolves `${CLAUDE_PLUGIN_ROOT}` and runs the script
directly, so the executable bit is load-bearing, the three Orca variables the script tests
(`ORCA_TERMINAL_HANDLE`, `ORCA_PANE_KEY` and `ORCA_TAB_ID`, all observed set in a real
Orca 1.4.241 pane), the index the message names, no page, and no gate or authority in the
message. It runs the script: a plain session gets no output and no bytes, each Orca
variable alone produces the `SessionStart` context naming the loaded plugin's index, a
plugin path holding a quote and a backslash still yields valid JSON, and a session with
no plugin root gets no message rather than a path guessed from the working directory. It
checks the script is sealed executable and the manifest sealed read-only, that the written
check in `host-workers.md` stays for the hosts that load no plugin hook, and that the
written check and the hook test the same set of variables, so a session that meets one
meets the other. `scripts/check_core.py` holds the same wiring, the two modes and the
emitted output, run through both encoders the script has, so a reseal cannot approve a
broken, non-executable or wrongly-escaping hook. These are source and wiring checks. The
hook firing in a live Claude Code session was observed on 2026-10-28 with Claude Code
2.1.311, and the Orca variables were observed in a live Orca 1.4.241 pane. A session
reading the index because of the hook was not observed.

The upstream 0.15.36 merge adds no case and keeps 584 top-level cases. The upstream-sync
fixtures move one pin forward: the maintained delta is 0.15.32 to 0.15.36, and the
0.15.25 to 0.15.32 delta now regenerates byte for byte from the 0.15.32 ledger beside the
two older ones. The proposal case checks that a path upstream removed is retired at the new
revision and never becomes a pending row; this is the first delta with removals. The
interrogate cases follow upstream's redesign: the language-baseline case reads the adversary
brief in `interrogate/SKILL.md` instead of the deleted reviewer prompt, and the phase-order
contract and its mutation name the Frame, Fan out, Verify and Output sections. The mobile
bug-fix case drops the two assertions that said Opening a PR runs `interrogate`, which
upstream removed. The verbatim-file allowance in the context bounds is anchored at the
fixed 0.15.25 pin instead of the previous pin, so this re-pin does not drop the allowance
0.15.32 granted. The text this re-pin carried into adapted files (576 bytes in the router,
392 in arena, 558 in the workers adapter) is credited at its measured size, capped by each
file's real growth since the re-pin's base. The router read set keeps its 73 bytes of
headroom. The Cursor adapter allowance is now measured at the Cursor commit, so later
adapter edits are not billed to Cursor.

The setup refinement adds one setup-to-proof case, giving 585. It pins the Frontier tier's
model, the three alternatives on the `hardest tasks` line in tier order, that no other role
names the Frontier model, and that setup's header reads the host contract alone. Two existing
setup-to-proof cases now assert the optional verification offer in place of the mobile
requirement that step 7 used to open with.

The name sweep adds one checker case, giving 586. `check_plugin.py` now rejects the upstream
project's name in product text: every Markdown and HTML file and everything under `plugin/`,
except the upstream records, dated history, the legacy path map with its readers, the verbatim
statechart corpus output, and the repository's own scripts and tests. The case appends the name
to five product surfaces and expects each to be rejected, then to five allowed files and
expects a pass, with `upstack` accepted as a different word. The guide moved from the
upstream-named folder to `docs/guide/` and the upstream notice to `UPSTREAM-LICENSE`; the
ledgers, the checker and the receipts follow those paths.


Issue #151 adds seven cases to `test_host_adapters`, so 112 sit there and 593
top-level cases collect. The table above gave 104 for that module while the text
counted 105, so its total was one short; this count is taken from collection. The
cases build a Claude Code 2.1.31x session from key names with placeholder values,
and cover three behaviors. A session with every current row type, extra top-level
and message keys, nested usage and a tool-call `caller` reads as complete, through
`scan` and through the installed `worktree-audit` command. An unknown key still
shows its absolute mention and its tool calls, and holds when it carries a relative
path, a non-string path field or an unsupported tool. Content blocks, unknown row
types and malformed file-history rows still hold. A manifest that lists `omp`
beside a complete Claude source is no longer complete. Two existing cases changed:
the unusable-usage fixture now carries a relative path, because usage may hold
unknown counters, and the old assertion that an `omp` source leaves the audit
complete now asserts a hold. These are source checks on synthetic rows. Scanning
real Claude Code 2.1.317 transcripts was a manual observation and no test asserts it.

The review of that change adds six cases to `test_host_adapters`, so 118 sit there and
599 top-level cases collect, counted from collection. Each case holds or sees a path
the first reader missed. A path used as a dictionary key is now searched. A relative or
unnormalised path in `filename`, `filePath` or `workingDirectory`, and a `displayPath`
with no absolute path beside it, is seen or holds. A `system` subtype or `attachment`
type outside the ones seen in Claude Code 2.1.308 through 2.1.317 holds. A metadata
row's non-string path field holds again, except in a tool schema or a cache marker.
A block whose type ends in `tool_use` without being one holds, and so does a call
encoded in an `api-request` blob list. A file-history entry resolves from the real parent
directory it records and holds without one, including after the session changed
directory. One case runs the installed `worktree-audit` command on a path used as a key
and a relative `filename`, and asserts that neither reports `no-recent-evidence`. The
Claude Code 2.1.31x fixture now uses the value types real rows carry. Two existing
cases changed: the file-history case moved to the recorded parent directory, and the
row-type case names an observed `system` subtype. These are source checks on synthetic
rows. The real-transcript scan stays a manual observation.

The upstream 0.15.43 merge removes five cases and keeps 594 top-level cases. Upstream deleted
its plan checker, so the six `test_host_adapters` cases that ran the `plan-check` verb are
deleted (the verb's missing-helper, ten-lane, verdict-box, missing-Node, Git-less install and
tracked-plugin cases). One case is added: a draft that still runs the plan checker is refused
by `translate-plan`, nothing emitted. The withdrawn-verbs case now lists `plan-check`. The
installed-tolerance and re-review cases use the bootstrap helper as the sample helper operand
and keep refusing a skill body behind it, and the plan fixture keeps only the program header and
the arming reads that `translate-plan` still rewrites. The upstream-sync fixtures move one pin
forward: the maintained delta is 0.15.36 to 0.15.43 (2 added, 80 changed, 24 removed), and the
0.15.32 ledger joins the history chain so the 0.15.25 to 0.15.32 delta regenerates from it. The
setup case that pinned the Frontier tier and the `hardest tasks` line now pins the Primary,
Light and Fable-seat tiers, Fable's two panel seats, the absence of a `hardest tasks` line, no
`max` effort and the `unlimited` to `large` migration. The architect case reads the single-file
body. The retained-provenance fixture uses `how` and `architect`, whose references upstream
deleted, and its duplicate-entry case repeats a whole entry because no family has a second
file. The mobile cases attach the ten-lane rule to step 4 of the five-step plan. Three adapter
disclosure receipts follow the edited adapter text, and the context scenarios drop the deleted
how, why and architect references and workers. The retained 0.1.0 and 0.2.0 families are
frozen, so their receipts and tests did not move. The statechart TypeScript suite needs TLC
and Java and was not run.

The host-detection fix adds one case to `test_host_adapters`, so 114 sit there and 595
top-level cases collect. On Windows, `python3` can resolve to the Microsoft Store stub,
which `command -v` finds and which exits 49 when run, so the hook failed at session start
in Orca. The hook now runs `python3` before trusting it. The case puts a `python3` that
prints to stderr and exits 49 first on `PATH`, and expects the hook to exit 0 with the
index named through the shell encoder. This is a source check with a synthetic stub. The
failure was observed in a Claude Code session in an Orca pane on Windows 11; the fixed hook
in that pane is not yet observed.

The Orca bot page and kit (#168) add six cases to `test_host_adapters`, so 120 sit there and 601
top-level cases collect. `orca-bot.md` joins `HOST_PAGES`, so the page-shape case reads its ten
rows in order and its skip line, and the index case lists it before `orca.md` under ADEs. Six
cases are new, four in `HostAdapterShape` and two in `HostDetectionHook`. One reads the bot page
for an Orca version or `unobserved` in every row but the skip line, for the guide or help text a
row quotes, for the Detect row's set-only test, and for each rule the page carries. One holds that
`orca.md` gains exactly one clause, for a worker a bot dispatched, and keeps its stamps. One scans
the adapter pages, the hook, the ADR and the kit for a command that would print `ORCA_BOT_TOOLS_TOKEN`.
One reads `docs/orca-bots.md`: its one SOUL block carries each rule and no version, its one JSON block is
the four-prefix deny file, its settings table lists the four app settings, and its links resolve.
The hook cases run the script with a made-up token: it alone triggers the door, the message names
the index and then the mode file, a pane's message names the index alone, and the value never
appears on stdout or stderr under either encoder or a path holding a quote and a backslash.
Existing hook cases now loop over a pane and a bot chat for the no-authority words and the
missing plugin root. `check_core.py` runs the same bot case and reads the door sentence for the
token. These are source checks with synthetic values. A bot chat reading the page is not observed.

Fix round 1 for the Orca bot page adds two cases to `test_host_adapters`, so 122 sit there and 603
top-level cases collect. A bot chat is now the token set with `ORCA_TERMINAL_HANDLE`, `ORCA_PANE_KEY` and
`ORCA_TAB_ID` all unset, so the hook case that put the token beside a pane variable now expects the
pane message with no mode file. The two new cases remove every Orca variable from the hook's
environment instead of emptying it: one runs the hook with no variable, with a pane variable and no
token key, and with the token and no pane key. The other runs a copy of the script that reads the
token bare under `set -u` and expects it to fail on those environments, which proves the first case
can fail. The token-leak case also holds that a line which names the token as a detection test, in
the index, the written door and the bot page, carries the safe test and the ban, and a synthetic
copy of the earlier index line fails it. `check_core.py` removes the variables the same way and runs
the token beside a pane variable. The index is back under its 1,750-byte cap. These are source checks
on synthetic values.

The upstream 0.15.48 merge adds no case and keeps 603 top-level cases. It rebinds existing cases to the
new pin: the upstream-sync fixtures follow the 0.15.43 to 0.15.48 delta (3 added, 15 changed, 0 removed),
the 0.15.36 ledger joins the history chain so the 0.15.32 to 0.15.36 delta regenerates from it, and the
0.15.36 to 0.15.43 delta is now checked against the baseline ledger. The new user-only `reframe` skill moves
the public count from 63 to 64 and the upstream archive from 551 to 554 files. The list of skills added after
0.2.0 names `reframe`, and the installed-tolerance rejection matrix grows from 2,220 to 2,255 subtests with
it and its legacy upstream-path alias (six `read-workflow`, 28 `translate-plan` and one in-plan case, counted
by patching `subTest`). The statechart TypeScript suite needs TLC and Java and was not run as a whole. Its
CLI and message tests replay committed TLC output through a fake Java, and they were run once in a scratch
copy outside the repository with Node 22.23.4: 166 of 167 passed, and the one failure, the launcher reached
through a relative symlink, fails the same way on the 0.15.43 upstream bytes on this macOS temporary folder. These are source checks. No host ran `reframe`, and no
Windows run was observed.

The Orca bot page correction after the Orca 1.4.277 proof adds two cases to `test_host_adapters`, so 124 sit there
and 605 top-level cases collect. One reads the bot page, the pane page, the ADR and the kit for the corrected rules: the
Start row records both receipt modes, `terminal` on 1.4.271 and `structured` on 1.4.277, names the gap as a worker that
shows no ADE message or sends no `worker_done`, and no longer says that a worker must be a pane or that any mode but
`terminal` is a gap. The Wait row names the send to the same dispatch, without `--item`, before `--retry-of`, which it marks
unobserved on 1.4.277. The Detect row records the door and the unset `CLAUDE_PLUGIN_ROOT`, the pane page records the
structured worker seen with one pane variable, and no file still calls the 1.4.277 proof a later step. The other reads
the kit's step order: the SOUL text and the deny file come before the first message, the first task stays out of the chat
Orca opened, the SOUL check comes after the first run, the SOUL's Never list carries the no-rewrite line, and the guide's
section 22 lists the same steps in the same order. Existing cases change their pins: the bot page's intro and stamps, the
Detect, Sessions and Start rows, the one-clause case for `orca.md`, which now also allows its one Detect sentence, and the
kit's SOUL phrases. These are source checks. The observed claims come from the proof run's transcripts of 2026-11-27, kept
outside the repository, and no check here reads them. A first task sent to a new chat leaving the SOUL alone is unobserved.

Fix round 1 for that correction adds no case and keeps 605. It extends the two cases. The page case now holds that the gap
test is one a bot can apply: the brief asks the worker to list the files it read, the bot reports a report that lacks them,
and the page, the kit and the ADR each say the list is the worker's own statement and not proof, that `worker_done` does not
show hStack loaded, and that the independent reviewer is what the page relies on. It holds that the Read and Wait rows credit
`worker-show` with `state`, `stage` and `liveness` and `worker-read` with the `projection` outcome, that the Wait row lists the
two kill subjects apart from "Worker stopped without reporting", and that the Allowed tools row records the prompted refusal, the
offered override and the finished owner-typed run. No file may still call that run a gap. The kit case holds that step 8 records
Orca's push of the restored SOUL into the open chat and the new chat that held it from its start, and that no file claims an open chat keeps
the SOUL it started with. The SOUL-text case also pins the second new Never line, that the bot never offers to break one of its own
Never lines, in the kit, the guide and the ADR. That rule is defined, not yet observed. These are source checks. The lane 2 run, the SOUL push and the worker transcripts are in the
proof run's evidence, outside the repository.

The Claude Code session-marker fix adds four cases and takes the tree from 605 to 609
top-level cases. Three sit in `test_installed_tolerance`. One writes a top-level
`.orphaned_at` and a numeric `.in_use/<pid>` file after the binding was saved and checks
that `read-workflow` still works and `bind` returns the saved binding byte for byte.
One writes twelve look-alikes, each of which still holds with `inventory differs`: a
non-numeric, dotted, nested or Unicode-digit name under `.in_use`, a trailing newline,
the same marker names under `skills/`, `.orphaned_at` as a folder or with a suffix, and
`.in_use` as a file. One puts a symlink in either marker position, or in place of the
`.in_use` folder, and checks it still holds as an unsafe entry. The fourth case sits in
`test_host_adapters` and pins the workers adapter's sentence that a Claude Code
subagent's report-file Write is rejected. These are source and CLI cases on a copied
payload. Claude Code writing the markers was observed on 2026-11-03 with Claude Code
2.1.317. The fixed helper running against an installed cache was not observed.

Issue #175 adds six cases to `test_native_exec` and takes the tree from 609 to 615 top-level
cases. Four cover the interop false pass at the installed helper. One replays the output
recorded on Swift 6.4.2 for a tools-version 6.0 package under `limited`, `COMPLETE` and an
empty mode and requires `incomplete`, not `passed`, with the counts kept. One checks that a
`swift test` run gets `complete` when `env` names no mode, replacing an inherited value, that
an explicit `strict`, `limited` or `none` is kept, that the invocation record lists
`helper_env`, and that the recorded `complete` output now ends `failed`. One checks that
`swift build`, Gradle and Xcode builds get no such value. One checks that `none`, which prints
nothing, is incomplete only when Swift Testing ran tests. A fifth case checks that the
package's tools-version is recorded for six manifest shapes. The sixth case builds the same
package with the installed `swift` and requires a failed run. It skips unless Swift 6.4 or later is
installed, so it counts as collected here and as skipped on a host without the toolchain. The
replayed bytes come from three captures indexed in `captures.json`. Toolchains older than 6.4
and Xcode projects with their own settings are unobserved.

The review of #175 adds three cases and takes the tree from 615 to 618. One shows that the
Swift Testing total comes from the sibling report, not the console: tree-format output
(`SWT_ENABLE_EXPERIMENTAL_CONSOLE_OUTPUT=1`) has no `Test run with N tests` line, and under
`none` it is still incomplete, as is the tree output under `limited` and the default. One shows
that a parameterized test's warning (`recorded a warning with 1 argument ... at`) is recognised
with or without its `Replace XCTest API` line, and without its `recorded a warning` line. One
shows that an interop warning with no counted failure is incomplete under `complete` and
`strict` as well, while a recorded `withKnownIssue` run under `complete` still passes. The
tools-version case gains a leading blank line and a byte-order mark, and the live case now runs
on macOS only unless `HSTACK_LIVE_SWIFT=1` is set, with a 60-second version probe and a 700-second
helper limit. Four more captures back these cases: parameterized, tree default, tree `none`
and known-issue `complete`. A known issue in the tree format is not told apart from a warning,
and the Linux behaviour is unobserved.

The Swift concurrency reference (issue #177) adds two cases to `test_mobile_guidance`
and takes the tree from 618 to 620 top-level cases. One reads the installed
`swift-best-practices/references/concurrency.md` and holds that it changes isolation
or concurrency build settings only when the project already uses them or the owner
asks, and that it never tells the agent to turn them on in every project or
everywhere. The other holds that the Swift baseline's Availability row ties newer
APIs to the deployment target, guards a use with `#available` and a declaration
with `@available`, and quotes no OS version. Two cases change: the selection
contract now has ten rows, the fourth, after UIKit, loading the concurrency
reference, and the reference-resolution case reaches the new file and counts
twelve mobile guidance files in the budget. These are source checks. The reference's two Swift blocks were
typechecked by hand with Swift 6.4.2 in Swift 6 mode for an iOS 17 simulator target;
no case runs a Swift compiler.

The UI adapter (issue #176) adds seven cases in a new module, `test_ui_motion`, and
takes the tree from 620 to 627 top-level cases. One holds the router's UI route as the
line right after the mobile routes, linking the adapter page. One reads the adapter's
reference table, checks that every file it names ships inside the plugin, that the web,
SwiftUI, Compose and review references link back to the neutral rules, and that the
review lens has the Motion, touch and keyboard row with its scenarios. One holds the
notice: the source and pin, the MIT text, the adapted files existing, and the notice in
the installed inventory, the payload manifest, the adapter page and the README. One
rejects any Motion spring object under `plugin/` that sets `type: "spring"` with a
bare `duration`, or with a `visualDuration` and no `bounce`. Line 69 of
emilkowalski/skills' gestures skill and a `visualDuration`-only spring are its
positive controls, a `visualDuration` spring with `bounce: 0` its negative one, and
it holds the web reference's version-qualified `visualDuration` rule and its
always-set-`bounce` rule. One keeps web syntax out of the neutral rules and native code out
of the web reference. One holds each copied threshold to exactly one file under
`plugin/`. One holds that no playbook names the adapter or its references. The
existing reference-reach case in `test_mobile_guidance` now expects the SwiftUI and
Compose references to reach `ui-motion.md` and keeps that file out of the mobile
inventory; it adds no case. These are source checks. No feel check, recording or
host run is implied.

The UI adapter's worst-case data reference (issue #178) adds twelve cases in a new module,
`test_ui_worst_case`, and takes the tree from 627 to 639 top-level cases. One reads the
adapter's reference table and holds a single row naming the worst-case reference, with
the needs it covers, and the file shipping where the row points. One holds the neutral
half: the map, schema-backed values, data changed at its boundary, failures spread across
rows, the Empty, One and Huge states and the kept regression fixture, the nine catalog
categories with the environment conditions, the per-field truncation policy, and the
Broken, Ugly and Fragile report with Decisions, What held up and observed or inferred
findings; it also holds middle truncation to values whose start and end both carry
meaning, with no email example, and numbers kept whole with a wrap or compact-form
fallback. One holds content that moves: its scope against the motion rules, fix the
cause, never hide, fade or delay, the asked-for and late-result rule, no insertion above
the reader unless the scroll position is held, measure then watch, the after-interaction
checks, its own report table, the Mis-tap, Jump and Jitter severities, control-ui on the
web and a recording on native, and its link to the motion rules' masked-jump hazard. One
reads the native table: a line saying no recipe has run on a target, a SwiftUI and a
Compose cell on every row, the checked API names in the right column, including the
pseudolanguages, Android's developer-options step and the number fallbacks,
`TextOverflow.MiddleEllipsis` limited to a single line, and the squeezed-image row kept
apart from the row that gives text first claim on the room. One keeps web
syntax and web words out of the neutral half and the native table, and native API and
platform names out of the neutral half and the web block. One holds the web block's list
of what layout-shift measurement leaves out, worded so that flipping the `transform` line
fails: the 500 ms window leaves an entry out of the CLS score but still reports it,
scrolls, drags and pinch-zoom are not recent input, Chromium alone reports shifts, and
control-ui captures a trace rather than video. One holds that no web row mixes the bold
and border causes or the `dvh` and `100vw` causes. One holds that the worst-case switch
and its fixtures stay out of release builds: a build-time flag and a release-build check
in the rules, `#if DEBUG` and the `debug` source set in the native table, and a production
bundle search on the web. One holds each copied value (1,000+, 320 px,
200%, the 500 ms input window and font scale 2.0) to the one file under `plugin/`, with
the motion page's 200–500 ms band as a negative control. One holds that no playbook and
no control-ui file names the reference. One holds the review lens's Worst-case data row
and its scenarios. One holds the notice's two adapted-file lines, the ADR's What it
adds line and its Report, then stop line. The value, platform-split, playbook, `transform`,
web-row and middle-truncation guards were each seen red under a mutation. These are source checks. No layout, shift or host observation is implied.

The UI variants and taste references (issue #179) add eight cases in a new module,
`test_ui_variants_taste`, and take the tree from 639 to 647 top-level cases. Two read
the UI adapter's reference table. One holds a row that sends a Prototype run comparing
directions for one piece of UI to `ui-variants.md`, the adapter's applicability naming
that run, and the reference linking the Prototype playbook. The other holds a row that
sends the user's UI corrections to `ui-taste.md` and says it is never an automatic
end-of-run step, an applicability line that ties the taste reference's approval stop to
reflect and says no playbook gains a gate, and the variants reference's After the pick
section linking the taste reference. One holds the variants contract: 3 to 5 variants,
one variant at a time at full size with no thumbnails, a fixed bottom-center switcher,
the `1`–`N`, arrow, `R` and `?v=N` keys, native variants in a scratch target with the
segmented-control analog marked unobserved, a hand-off table with "When it's right" and
"Its cost" columns, a recommendation on its own line, deleting only what the run created,
a pick with no reason becoming a question and never a rule, and no "Done when" lines. One
holds the taste contract: the five signals, a silent edit counted only when the user made
it, the data rule, *inferred* reasons, rules for a class of components, stricter
rewrites, a `<YYYY-MM-DD>` comment with the user's words, quotes kept free of `-->`,
`DESIGN.md`, a pointer in `AGENTS.md` or `CLAUDE.md` and never a second instruction
file, project skill paths, `prune`, and an Approval section that links reflect, lists
edits to instruction files, writes nothing outside approved items, never commits, pushes
or opens a PR, and has an unattended run write nothing. It also holds a transcript
paragraph that links recall and the scoped-history rule and names no host's transcript
folder, and a lint paragraph that links the encode-lessons principle. Two hold each
reference in the notice's adapted-file list, ADR 0008's list, the installed inventory and
the payload manifest. One holds the Prototype playbook at its pinned upstream bytes and
keeps every playbook from naming `ui-variants`. One holds reflect at its sealed receipt
row, so changing it takes a reseal with an explicit `--accept`. It also keeps every
playbook, reflect and recall from naming `ui-variants.md` or `ui-taste.md`. Neither guard
pins a hash of its own, so an upstream re-pin passes both. Each guard was
mutation-checked red: an edited playbook, an edited reflect, a playbook naming the taste
reference, a hardcoded host transcript folder, a removed approval stop, a dropped
instruction-file item, any diff counted as a silent edit, and a dropped unattended-run
line. These are source checks. No Prototype run, switcher, native analog or taste session
is implied.

Gemini 4 Neon replaces the Codex models as the second vendor in the defaults, and
it runs only through `agy`. Three cases join `test_setup_proof`, so 13 sit there,
and two join `test_host_adapters`, so 127 sit there and 652 top-level cases
collect. One setup case reads every step 5 role entry and requires a Claude
alternative, a `gemini-4-neon` alternative and one effort per entry, then scans
the setup skill outside step 2, the workers adapter, arena, the five code
playbooks, `hugues-help`, the Cursor model roles and both guides for a Codex
slug. One holds setup's `agy models` detection and its unverified listing, and
one holds the step 2 rule that turns `gpt-6-astra` and `gpt-6.1-sol` into
`gemini-4-neon` at the same effort. The tier case now reads the Gemini column.
One adapter case reads `host-agy.md` against `tests/fixtures/agy/agy-1.5.25.txt`,
the recorded `agy --version`, `agy --help` and `agy models` output: every flag
the page passes is one `agy --help` prints, the four Neon ids are the ones
`agy models` lists, and the page keeps the no-`--effort` command, the
no-prompt detection, the fall-through to the next alternative and the
no-permission-flag rule. The other holds the Orca bot's `antigravity` start.
The workers adapter's Models row and ` or ` sentence move with them in the
existing case. These are source checks. One `agy` prompt ran by hand, and no
worker run through `agy` is implied.

The review of that change adds one case to `test_host_adapters`, so 128 sit there
and 653 top-level cases collect. The new case requires arena's runner step,
interrogate's fan-out and arena's cross-judge to send a `gemini-4-neon`
alternative to the `agy` page. Four existing cases grow. The setup step 2 case
now requires the Codex migration only in a file without `# defaults: 4`, a kept
Codex alternative in a file with it, and `# defaults: 4` as the only marker
step 5 writes and the workers adapter reads. The setup detection case requires
step 6 to name the Neon seats that spend Gemini quota and how to keep them on
Claude. The `agy` case requires `--mode plan` for read-only roles and
`--mode accept-edits` for roles that edit or run commands, each from the modes
the recorded `agy --help` lists, no `--mode auto`, a quota check through
`agy usage`, and any `agy` error, a quota error included, counted as a rejected
alternative rather than a failed worker. Each new assertion failed before the
change. These are source checks, and no worker run through `agy` is implied.

Issue #180 adds three cases to `test_native_exec` and takes the tree from 653 to 656
top-level cases. One replays output recorded on Swift 6.4.2 (Xcode 27.2) for a package
whose XCTest case runs a failing Swift Testing `#expect`. It runs under
`SWIFT_TESTING_XCTEST_INTEROP_MODE=none`, once with Swift Testing enabled and once with
`--disable-swift-testing`. It requires `incomplete` with the counts kept and the mode named
in the diagnostics, not `passed`. One replays the default run and the same run under
`none` with a counted failure, and requires `failed` in both. One replays a skipped XCTest
case under `none` and requires the diagnostics to leave the interop mode out. Two earlier
cases change. The explicit `none` row of the mode pass-through case now expects
`incomplete`. The Swift Testing silent-mode case loses its two assertions that an XCTest-only
run under `none` passed. Three captures indexed in `captures.json` back the new cases. The
new cases were seen red against the helper at the base commit, except the `failed` and
skipped-case guards, which pass there by design. A live run of the fixed helper over the
recorded package returned `incomplete` under `none` with and without
`--disable-swift-testing`. Toolchains older than 6.4 and Xcode projects with their own
settings are unobserved.

The Orca bot's independent check now runs on another vendor than the builder. One case
joins `test_host_adapters`, so 129 sit there and 657 top-level cases collect. It requires
the Start row to pick the first `interrogate reviewers` seat whose first runnable
alternative is from the other vendor, to keep the first named-model seat when no seat
differs, to record both vendors in the evidence folder, and to leave the 1.4.277
observation of a repo with no `interrogate reviewers` line true. It also reads setup's
default line and requires the seats' first alternatives to run Claude, Claude and Gemini
in that order, so a Claude builder and a Gemini builder each have a seat from the other
vendor. These are source checks, and no bot run of the new pick is implied.

A lead bot's transcripts showed the Orca `antigravity` start. The existing Orca start case
now requires the Start row to carry the dated receipts of those 14 starts, their flags and
the reviewers' reads, to say the Orca build was not recorded, and to stop calling the start
unobserved. It also requires the release notes (`docs/RELEASE-next.md` until the release,
`docs/RELEASE-0.5.13.md` in 0.5.13, `docs/RELEASE-0.5.14.md` in 0.5.14,
`docs/RELEASE-0.5.15.md` in 0.5.15, `docs/RELEASE-0.5.16.md` in 0.5.16 and
`docs/RELEASE-0.5.17.md` since) and `host-agy.md` to list no `antigravity` start among their unobserved items. No case joins, so 657 top-level cases
still collect. These are source checks of the page text, and no Orca run is implied.

Gemini 4 Carbon runs like Neon, through `agy`, and a role value can name it. One case
joins `test_setup_proof`, so 14 sit there, and one joins `test_host_adapters`, so 130 sit
there and 659 top-level cases collect. The `test_host_adapters` case reads
`tests/fixtures/agy/agy-1.5.25.txt` and requires the recorded `agy models` output to list
Carbon at `low`, `medium` and `high` and not at `xhigh`, `host-agy.md` to keep its title and
its five sections, to name Carbon beside Neon with its own id and no `--effort`, to say an
`xhigh` Carbon alternative cannot run, and to date the 2026-12-07 observation. The setup
case requires the role-value rule, step 1's detection, step 4's unverified listing and the
cap of an `xhigh` target at the highest effort the record lists, and it requires no tier
and no step 5 role line to name Carbon. Three existing cases move with it: the workers
adapter's Models row now names both ids, the Orca start case requires the Carbon start and
marks it unobserved, and the setup detection case requires step 4's wording. These are source checks. One
`agy` prompt ran by hand on Carbon, and no worker run through `agy` is implied.

Gemini 4 Hydrogen runs like Neon, through `agy`, and a role value can name it. One case
joins `test_host_adapters`, so 131 sit there and 660 top-level cases collect. It reads
`tests/fixtures/agy/agy-1.5.25.txt` and requires the recorded `agy models` output to list
Hydrogen at the same four efforts as Neon. It requires `host-agy.md` to run Hydrogen only
through `agy` with its own id, no `--effort` and an `xhigh`, to date the 2026-12-08
observation with its commands, its 10,795-token prompt and the Gemini Models quota lines it
moved, and to leave Hydrogen out of the unobserved list while Carbon's quota line stays on
it. It also requires setup's step 1 to detect each Hydrogen id and step 4 to keep an
undetected one as unverified. Six existing cases move with it. The workers adapter's Models
row case requires all three ids. The arena and interrogate routing case and the Orca start
case require Hydrogen in their sentences. The Carbon adapter case requires the page's
three-model intro, and the setup detection and Carbon setup cases require the three-model
wording. These are source checks. One `agy` prompt ran by hand on Hydrogen, and no worker
run through `agy` and no Orca start of Hydrogen is implied.

Each model tier now has its own Gemini model: Neon for Primary, Hydrogen for Light and
Carbon for the Fable seat. No case joins, so 660 top-level cases still collect, 14 in
`test_setup_proof` and 131 in `test_host_adapters`. The tier case now reads the table as a
map and requires each panel's three seats to hold the Fable seat, Light and Primary
models in that order, with the Gemini-first seat at the Light effort. The default-seats case
requires a `gemini-4-` model beside a Claude one in every entry, Neon at `xhigh` in the five
code and judgment roles and Hydrogen at `high` in `swarm workers`. The Carbon case now
requires Carbon only as the first seat of `arena runners` and `interrogate reviewers`, and
the table row for the Fable seat. The Codex migration case becomes a no-Codex case. It requires
setup's model sections, everything before step 7, to name no Codex or `gpt` slug and no
`ultra` effort, step 2 to keep the retired-role and `unlimited` rules with no model
migration, step 5 to keep `# defaults: 4`, the workers adapter to keep its older-file
sentence and the setup guide to say a rerun does not replace an old default.
The Hydrogen case gains a subtest that reads the Light tier row, its effort in the recorded
`agy models` output and the workers adapter's defaults. The workers adapter's defaults
assertion in `test_native_layout` follows the Light role. These are source checks. No
worker ran on Hydrogen or Carbon through a role line, and no setup run was observed writing
the new defaults.

A linked worktree now reads the main checkout's models file. One case joins
`test_native_layout`, so 64 sit there and 661 top-level cases collect. It requires the
workers adapter's read order (the worktree's `.hstack/models.md`, then the main
checkout's, then the legacy files, then the defaults), setup's write rule and the path on
the Workers line and in a worker's brief. It then runs the adapter's own two commands in
throwaway repositories: they find the main checkout from the checkout and from its linked
worktree, and find none in a submodule or in a bare repository's worktree. The commands
ran; no worker was observed reading the main checkout's file.

In Orca, setup now finds the agents and models Orca can start. Six cases join
`test_setup_proof`, so 20 sit there, and one joins `test_host_adapters`, so 132 sit there
and 668 top-level cases collect. The first setup case requires the hook as the last line of
step 1 to name the four Orca variables, to point at `references/orca-agents.md` once, the
file's presence, the old `harnesses.md` name gone from the skill and the disk, and the
skill's description unchanged. The second requires the reference to state its own pane and
bot tests with `[ -n "${VAR-}" ]` and never print the token, to run `orca agent installed
--json` and `orca agent models --agent <id> --json` for `claude` and `antigravity`, to say
a query sends no task prompt, to give Orca's help as the only source for an agent turned off
in Settings and call it unobserved, to count a model with an effort for that effort on the
`orca --agent <id>` route, to union the result with step 1's sets, to leave an unlisted agent
out as a route, and to show but never route `codex`, `omp`, `gemini` and
`claude-agent-teams`. The third reads the route table as rows, requires the bot flags to
match the Orca bot page's start, the pane and bot difference, and that a vendor runs here
only through a route that runs here. The fourth requires step 3c's display and a check that
reads `interrogate reviewers` and `arena cross-judge pool` one line at a time by step 5's
role labels, counts an `inherit-parent` seat for no vendor and gives an `inherit-parent`
builder the parent's, bases each branch on the vendors that run here, keeps the one-vendor
sentence, writes a move at the effort step 3b gives it, and names each review seat's vendor
and route in step 6 with the `agy` quota and the unobserved Orca `antigravity` quota. The
fifth runs that rule over setup's shipped default lines: with Claude and Gemini running here,
every builder role has a seat on another vendor on each line, with one vendor running here no
builder role does, a
seat on another vendor in one line does not stand in for the other, and the two
`inherit-parent` cases hold. The sixth requires the dated observation, scoped to the
`orca agent` commands for the bot chat, with every Claude effort and the default, and the
list of gaps, which now holds Orca's help text on a turned-off agent and the Orca starts of
Carbon, Hydrogen and Neon at an effort other than `high`. The `test_host_adapters` case
requires the Orca bot Start row to check `orca agent installed --json` and `orca agent
models --agent <id> --json` before a start, to take the next alternative when either fails,
to fall back to the first reviewer seat that `worker-start` can run by that check, to record
the 1.4.297 catalog as a pane observation with the fused id as the observed start, and the
intro to stamp 1.4.297. The earlier antigravity observation must stay. These are source
checks. No bot chat ran an Orca command, and no setup run applied the new rules.

Native Google Antigravity support adds seven cases to `test_check_plugin`, so 52 sit in the
checker group, and six to `test_host_adapters`, so 138 sit there and 681 top-level cases
collect. The `test_check_plugin` cases give each new checker rule its own negative case:
the Antigravity manifest's identity against the Claude manifest, its refused `$schema`,
`skills` and `agents` fields, a competing root or `.gemini-plugin` manifest, the root
`hooks.json` command and timeout, Claude Code's hook shape in that file, an Antigravity
agent whose body, description or tools drift from its Claude Code agent, a missing agent
copy, and a `tools` line in a Claude Code agent. One case shows the current files pass. The
`test_host_adapters.HostDetectionHook` cases run `sh ./hooks/host-detect.sh antigravity`
from the plugin root with `PLUGIN_ROOT` set: the root `hooks.json` names that command, every
Antigravity session gets the index, an Orca pane adds "in an ADE", the bot chat branch stays
Claude Code's, the message grants no authority, no plugin root gives no output, a Windows
path with a quote survives both encoders, and the Claude Code call ignores `PLUGIN_ROOT`.
The host page test now lists `antigravity.md` under Agents, and the hosts index cap moved
from 1750 to 1900 bytes. These are source checks. The `agy` 1.5.27 observations on Windows
on 2026-12-10 are recorded on the Google Antigravity page.

Antigravity Marketplace readiness adds four cases to `test_check_plugin`, so 56 sit in the
checker group and 685 top-level cases collect. Each case gives one listing rule its own
negative case. A `displayName` fails when it has no text, starts with Antigravity, Gemini,
Claude or Cursor, or ends with Plugin or MCP. A `logo` fails when it is missing, absolute,
outside `plugin/` or not an `.svg`, `.png`, `.jpg`, `.jpeg` or `.webp` file. The
`suggestedPrompts` fail when they are not a list of one to three prompts with text. A missing
`plugin/README.md` fails. The case that shows the current files pass now covers the three
fields, the owner's logo and the plugin README. These are source checks. On 2026-12-10,
`agy plugin validate` 1.5.27 on Windows reported no error and no logo note for this folder.

The headless worker runner adds `test_worker_runner` with 15 cases, so 700 top-level cases
collect. It drives `plugin/adapters/worker.py` through stub `claude` and `agy`
executables on `PATH` and reads the files the runner writes. The two Antigravity hook cases in
`test_host_adapters.HostDetectionHook` now expect the hook to name the Antigravity page, and the
Orca page as well in an Orca pane, instead of the hosts index, and the Windows path case reads
the page path; the count there stays 138. These are source checks. The live pane runs on Orca
1.4.300 with Claude Code 2.1.337 and `agy` 1.5.28 on macOS on 2026-12-11 are recorded outside
the repository.

The quota check adds six cases to `test_worker_runner`, so 21 sit there and 706 top-level
cases collect. They read `tests/fixtures/agy/agy-1.5.28-usage.json`, the `agy usage --json`
output recorded on macOS on 2026-12-11, and edit one bucket's `remaining_fraction` per case.
A bucket at 0 has not been seen live, so its exact JSON is assumed, and a bucket with no
`remaining_fraction` counts as unreadable rather than empty.

Claude Code startup trimming adds three cases to `test_worker_runner`, so 24 sit there and
709 top-level cases collect. The stub `claude` records the MCP file it was given, so the cases
read the flags, the file's content and that the file is gone afterwards. The token, cost and
timing figures on the Orca page come from live pane runs recorded outside the repository.

The `SubagentStart` hook (ADR 0009) adds `test_host_adapters.SubagentStartHook` with four
cases, so 142 sit there and 713 top-level cases collect. They read the manifest entry and the
sealed executable mode, run `plugin/hooks/subagent-start.sh` with a `SubagentStart` event on
stdin and check the exact JSON for `hstack:hugues-agent` and `hugues-agent`, a plugin root
holding a quote and a backslash, no output for other agents or without a plugin root, and that
hugues-mode keeps its written kickoff rule. These are source checks. The live run on Claude
Code 2.1.337 is recorded in ADR 0009.

Review fixes move the runner to `plugin/adapters/worker.py`, beside `native_exec.py`, so
`host_tools.py` loads only its four read-only runtime modules again. `test_worker_runner`
loads the file without writing bytecode into `plugin/`. Six cases join it, so 30 sit there: a
non-zero exit fails even a `done` result, the status file holds only the documented fields, a
refused group kill at the timeout stays a timeout, a detached descendant that holds stdout
for 5 s does not hold a 0.5 s timeout past 4 s, `SIGTERM` and `SIGHUP` to the runner kill the
CLI and remove the MCP file, and a job file gets its defaults with `allow: null` read as no
rules. The rejected-job case adds subtests for null, empty and wrongly typed fields, an
unknown effort and a model at another effort, and the failed-rename case also checks that no
temporary file is left. `test_host_adapters` gains two `SubagentStartHook` cases, empty or
non-object stdin exiting quietly and one `python3` call, so 144 sit there, and the
Antigravity hook case adds a bot chat, which names the Orca bot page and the mode file. 721
top-level cases collect. These are source checks.

The Orca bot orchestrator rule adds no case and keeps 721. The bot page case and the kit's
SOUL-text case now pin that a lead bot merges or releases only on the owner's go-ahead typed in
its own chat and after the independent check passed that exact head SHA, that a handoff,
schedule, event or webhook run never pushes, opens a PR, merges or releases, and that the bot
edits no repo file. A new subtest holds that no active bot text keeps the old ban on a bot
merge or release. These are source checks. A merge or a release by a bot is unobserved.

The upstream 0.15.51 merge adds no case and keeps 721 top-level cases. It rebinds existing cases to the
new pin: the upstream-sync fixtures follow the 0.15.48 to 0.15.51 delta (89 added, 13 changed, 0 removed),
the 0.15.43 ledger joins the history chain so the 0.15.36 to 0.15.43 delta regenerates from it, and the
0.15.43 to 0.15.48 delta is now checked against the baseline ledger. The new user-only `no-prose` skill moves
the public count from 64 to 65 and the upstream archive from 554 to 643 files. The list of skills added after
0.2.0 names `no-prose`, and the installed-tolerance rejection matrix grows from 2,255 to 2,290 subtests with
it and its legacy upstream-path alias (six `read-workflow`, 28 `translate-plan` and one in-plan case, counted
by patching `subTest`). The statechart Lean 4 compiler ships with its own TypeScript tests. In a scratch copy
outside the repository with Node 22.23.4, the pipeline and Lean test files ran 127 tests: 109 passed, none
failed, and the 18 live Lean tests were skipped because Lean v4.34.1 is not installed. The CLI and message
replay tests passed 166 of 167; the relative-symlink launcher case fails the same way on the 0.15.48 bytes.
These are source checks. No host ran `no-prose`, and no live Lean run was observed.

The runner review notes add one case to `test_worker_runner`, so 31 sit there and 722
top-level cases collect. The runner passes the empty MCP server list inline, so the case that
checked the temporary MCP file's removal is gone, and the signal case now fails when the file
exists while the CLI runs. Two cases join: a CLI that exits 0 with a result while a detached
descendant holds stdout reads as `done` in under 6 s instead of a timeout, and a Claude Code
brief that starts with `---` goes on stdin and stays out of argv, while Antigravity keeps it
as the `-p` argument. These are stub checks. The live Claude Code run is in the PR.

The runner follow-ups add two cases to `test_worker_runner`, so 33 sit there and 724
top-level cases collect. A stub `claude` that sleeps before it reads stdin gets a brief over
256 KiB. The case times out on Python 3.9 and 3.12 and passes on 3.15 without the writer
thread, and passes on all three with it. A usage report that lists no `Claude and GPT models`
group reads `unreadable` and names the group, while an empty `gemini-weekly` still blocks.
The 0.5.16 note that a bucket at 0 has not been seen live no longer holds for `gemini-weekly`.
These are stub checks, and the `agy` 1.5.29 shape comes from a capture outside the repository.

Setup detection for #193 moves step 1's checks, the step 3c display, the same-vendor check and
step 6's seat list into `plugin/skills/setup-hstack/scripts/detect.py`. `test_setup_detect`
drives it with stub executables on `PATH` in 22 cases, two of them for the bot rule that
`agy models` must also list a `gemini-4-*` alternative. The `test_setup_proof` case that
re-implemented the same-vendor rule in the test is removed, because the new cases run the
script's own rule, so 19 sit there. Two of its assertions now read step 6's new text. 745
top-level cases collect. These are source checks. One run of the script in an Orca pane on
2026-12-12 is recorded in the Orca agents reference. A setup run in an Orca bot chat is
unobserved.

The runner hardening adds ten cases to `test_worker_runner`, so 43 sit there and 755
top-level cases collect. The case that checked a rejected job wrote no status file now checks
that the same jobs end `failed` with the reason, and a new case keeps exit 2 for a job file
with no readable `id` or `out_dir`. The Windows cases replace `os` and `subprocess` calls on
macOS and check the arguments the runner would pass. These are stub checks. The live runs and
the Windows probe script sit outside the repository.

The authored `rust-best-practices` skill adds `test_rust_guidance` with five cases, so 760
top-level cases collect. The skill count in `test_installed_tolerance`, `test_native_layout`
and `test_mobile_guidance` moves from 65 to 66, and the context inventory lists the new
`SKILL.md`. The Rust row in `host.md` adds 79 bytes to the always-loaded adapters, so the
budget in `test_context_disclosure` moves from 6,100 to 6,200 bytes. These are source checks. The with-skill and without-skill runs sit outside the
repository.

The authored `sql-best-practices` skill adds `test_sql_guidance` with five cases, so 765
top-level cases collect. The skill count in `test_installed_tolerance`, `test_native_layout`
and `test_mobile_guidance` moves from 66 to 67, and the context inventory lists the new
`SKILL.md`. The SQL row in `host.md` adds 102 bytes to the always-loaded adapters, which
measure 6,255 bytes, so the budget in `test_context_disclosure` moves from 6,200 to 6,300
bytes. With the Rust and SQL skills, the installed-tolerance rejection matrix grows from
2,290 to 2,330 subtests, counted by patching `subTest`. These are source checks. The
with-skill and without-skill runs sit outside the repository.
