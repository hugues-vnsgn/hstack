---
status: accepted
---

# A UI craft adapter from emilkowalski/skills

hStack adds a UI stack adapter: guidance for building, reviewing, removing and tuning UI motion and gestures on the web, SwiftUI and Compose. It is the second kind in [ADR 0006](0006-follow-upstream-and-record-what-hstack-adds.md), a stack adapter. It adapts rules from [emilkowalski/skills](https://github.com/emilkowalski/skills), pinned at `f2a50de`, under MIT. The owner approved it on 2026-12-03. Upstream has no UI guidance, so the adapter's own files have no ledger row, and their reason lives here.

## What it adds

- [The adapter page](../../plugin/adapters/ui.md). It says when the adapter applies, which reference to read for which need, and how a feel check is recorded.
- [UI motion](../../plugin/skills/hugues-mode/references/ui-motion.md), the platform-neutral rules, and [web motion](../../plugin/skills/hugues-mode/references/ui-motion-web.md), the web syntax.
- One motion paragraph each in the [SwiftUI](../../plugin/skills/swift-best-practices/references/swiftui.md) and [Android Compose](../../plugin/skills/kotlin-best-practices/references/android-compose.md) references. The source is web only, so these native equivalents are hStack's own, checked against Apple's and Android's documentation.
- A Motion, touch and keyboard row in the [mobile review lens](../../plugin/skills/hugues-mode/references/mobile-review.md).
- [UI variants](../../plugin/skills/hugues-mode/references/ui-variants.md), for a Prototype run that compares directions for one piece of UI, from the source's prototype skill and picker spec. The adapter's table reaches it, and the Prototype playbook does not change. It keeps that playbook's recommendation, given on its own line after a neutral table, where the source never pre-picks a favorite.
- [UI taste](../../plugin/skills/hugues-mode/references/ui-taste.md), read when the user corrects UI work or asks to capture taste and never as an automatic end-of-run step. It proposes rules for the consumer's `DESIGN.md` from those corrections and variant picks, from the source's learn-taste skill. It waits for the user's approval, as reflect does, and finds an earlier transcript where recall looks, where the source reads one host's folder. Reflect and recall do not change.
- [The notice](../../plugin/adapters/ui-LICENSE), with the source's MIT text and the files adapted from it.
- One routing line in the router, beside the mobile routes. It is the only edit to a file mapped to upstream. The router's ledger row names it as kind-two work.
- [Worst-case data](../../plugin/skills/hugues-mode/references/ui-worst-case.md), from the source's break-ui and the principles of its fix-layout-shift, with a Worst-case data row in the mobile review lens. Its native table is hStack's own, and the source's layout-shift script is left out.

## The line

- It adds no gate, phase, verdict or authority. A playbook keeps its steps, and the adapter is read inside them.
- The evidence contract stays prove-it-works. A feel check is recorded as an observed recording or trace, or as a named gap, and is never asserted from code.
- It adds no skill. A reference costs nothing until it is read, and a skill would add inventory, checks and a routing line for the same reach ([ADR 0003](0003-hugues-mode-is-user-only.md)).
- No playbook changes.

## Web

The owner chose on 2026-12-03 to include web guidance. That narrows the 2026-10-19 decision that web adds zero overlay files, for guidance only. Claiming that hStack supports web work still needs observed proof on both hosts, and nothing here claims it.

## What the source gets wrong, and hStack does not copy

- **Motion springs set by `duration`.** The animate, gestures (line 69) and apple-design skills write a Motion spring with `type: "spring"`, `duration` and `bounce` and say it keeps velocity when interrupted. Motion documents that a spring set with `duration` lasts exactly that long and ignores velocity. From 12.34.3 a spring with `bounce` was time-defined too and started from rest, until 14.12.0 let a `visualDuration` and `bounce` spring take velocity again. A `visualDuration` without `bounce` is skipped for the default physics. hStack uses `visualDuration` and `bounce` on 14.12.0 or later and stiffness, damping and mass below it, and a test rejects a `duration` spring, or a `visualDuration` spring with no `bounce`, anywhere under `plugin/`.
- **A drag dismiss at about 40 to 50 percent of travel.** Vaul, a drawer by the source's own author, dismisses at a quarter of the drawer's size or a drag averaging faster than 0.4 px/ms (v1.1.2). hStack cites Vaul's values with their source and units.
- **A 300 ms tap delay as a standing cost.** A browser delays a click only while it waits for a possible double-tap zoom, and `touch-action: manipulation` removes that wait (MDN). hStack leaves the claim out.
- **Copied tables.** The frequency and duration tables sit in three or four skills and have already drifted apart. hStack keeps one copy of each value, and a test holds each to one file.
- **A canned first reply that then waits for a question.** It spends a turn and conflicts with the router's Never Block on the Human.
- **Report, then stop.** break-ui reports its findings and waits for the user to pick which to fix. In hStack the selected playbook decides whether a break is fixed now or reported, and a break with more than one right answer goes under Decisions with a recommendation, so a run never waits on the user (Never Block on the Human).

## Considered options

- **A user-only `ui-craft` skill.** It costs an inventory entry, checks and a routing line, while the knowledge is read by path either way.
- **Web recipes under the TypeScript baseline.** That baseline loads for TypeScript files, and a CSS-only change would never reach it. Keeping all UI references behind one adapter page also gives later UI references one table to join.
- **Pointer lines in the Prototype, Feature and Perf issue playbooks.** Those files are mapped to upstream, so each edit is a merge cost, and the router line reaches the same steps.
- **Copying the source skills as they are.** The core skill loads about 4,000 words for a tooltip question, its tables repeat across files, and it carries the errors above.

## Consequences

- This is source and static checks only. Whether a run reaches the adapter from the router line, and whether a feel check is recorded as the page says, is unobserved.
- Library values carry their source and the version or date they were read. Vaul's values are pinned to v1.1.2. Current Compose reads the device's animator duration scale (androidx-main `WindowRecomposer.android.kt`), and an older version may not, so the Compose reference says to check the version and observe it on the target.
- A later UI reference adds a row to the adapter's table and its adapted files to the notice.
- The taste reference stops for the user's approval before it writes a rule, following reflect's approval gate, because every later session reads that rule. That stop belongs to the reference, not to a playbook: no playbook gains a gate or a phase.
- Mining earlier sessions for taste is effectively Cursor-only until #34, because recall documents only Cursor's transcript layout. On Claude Code and Codex the taste reference works from the current conversation and says so.
