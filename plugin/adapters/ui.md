# UI adapter

Read this inside the selected core playbook when the task builds, reviews,
removes or tunes UI motion, gestures, variants or worst-case states, on the web,
SwiftUI or Compose. It adds guidance only. The playbook keeps its steps,
gates and proof, and this page adds no phase, gate or authority.

## Applicability

Apply this page only when the change or the review touches how UI moves, how it
answers touch, pointer or keyboard input, or how it looks outside its happy
path. For all other work, do not load it. Native mobile work still follows
[mobile applicability](mobile.md#applicability). This page adds references to
that route and replaces nothing in it.

It also applies when a Prototype run compares directions for one piece of UI,
and when the user makes corrections to UI work or asks to capture UI taste.
Taste capture is never an automatic end-of-run step. The taste reference stops
for the user's approval before it writes a rule, as reflect does, because every
later session reads that rule. No playbook gains a gate.

The web guidance here does not claim that hStack supports web work. That claim
still needs observed proof on both hosts.

## Which reference

Read [UI motion](../skills/hugues-mode/references/ui-motion.md) first for any
motion or gesture need. Then read only the rows the platform and the phase need.
Load a Swift or Kotlin reference after its baseline, through
[mobile language scope](host-mobile-languages.md).

| Need | Read |
| --- | --- |
| Whether to animate, easing, duration, interruption, choreography, gestures, reduced motion, removal, jank, review rubric | [UI motion](../skills/hugues-mode/references/ui-motion.md) |
| Web syntax: CSS, WAAPI, Motion, per-frame writes, web jank | [Web motion](../skills/hugues-mode/references/ui-motion-web.md) |
| SwiftUI springs, drag release, Reduce Motion | [SwiftUI](../skills/swift-best-practices/references/swiftui.md) |
| Compose springs, drag release, animation scale | [Android Compose](../skills/kotlin-best-practices/references/android-compose.md) |
| Native review of motion, touch and keyboard | [Mobile review lens](../skills/hugues-mode/references/mobile-review.md), its Motion, touch and keyboard row |
| Long, short, missing and hostile values, the empty, one and huge states, text size, right-to-left, pseudo-locales, and content that moves | [Worst-case data](../skills/hugues-mode/references/ui-worst-case.md) |
| A Prototype run comparing directions for one piece of UI: the variants, the switcher, the hand-off table, the pick | [UI variants](../skills/hugues-mode/references/ui-variants.md) |
| The user corrects UI work or asks to capture UI taste: corrections, silent edits, reverts or a variant pick, proposed as rules for the consumer's `DESIGN.md` that wait for approval. Never an automatic end-of-run step | [UI taste](../skills/hugues-mode/references/ui-taste.md) |

## Evidence

Feel is observed, never asserted. Record each feel check as observed evidence or
as a named gap. Observed evidence is a recording or trace of the changed
interaction on its target, stating the device class and refresh rate, that a
reviewer can step through frame by frame. Slow it down to look: the browser's
animation inspector, the iOS Simulator's slow animations, or Android's animator
duration scale, which current Compose reads (see the Compose reference). A code read, a build, a passing test or a still screenshot does
not establish feel. A check you could not run is a gap that names the missing
observation and its reason. Carry both into the selected playbook's existing
proof and final report.

## Notice

The UI adapter's references adapt rules from emilkowalski/skills at `f2a50de`,
under MIT. The notice and the list of adapted files are in [ui-LICENSE](ui-LICENSE).
