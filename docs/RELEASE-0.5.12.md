# hStack 0.5.12

## What's new

Version 0.5.12 adds a UI adapter and a Swift concurrency reference, and fixes two
defects: the SwiftPM test lane could report a hidden `XCTFail` as passed, and
Claude Code's session marker files broke the installed-payload check. The pin
stays at upstream 0.15.48 (`9e278fe4`) with 554 ledger rows. The 64 skills, the
22 generic playbooks, the four mobile playbooks and the two agents are unchanged
in number. The router gains one routing line.

- **UI adapter.** A new page, [`plugin/adapters/ui.md`](../plugin/adapters/ui.md),
  that the router reaches for UI motion, gestures, variants or worst-case states
  on the web, SwiftUI or Compose. It adds guidance only: no playbook, phase or
  gate. [ADR 0008](adr/0008-ui-craft-adapter-from-emilkowalski-skills.md) records
  it as a stack adapter. Its references load only when a task needs them:
  - `ui-motion.md`: whether to animate, easing and duration, interruption,
    choreography, gestures and release velocity, reduced motion, removing
    motion, jank, and a review rubric. `ui-motion-web.md` holds the CSS, WAAPI
    and Motion syntax. The SwiftUI and Compose references each gain a motion
    paragraph, and the mobile review lens gains a Motion, touch and keyboard row.
  - `ui-worst-case.md`: a catalog of hostile data, a truncation policy, findings
    graded Broken, Ugly or Fragile, content that moves, and a SwiftUI and Compose
    fixture table whose switches stay out of release builds. The mobile review
    lens gains a Worst-case data row.
  - `ui-variants.md`: a Prototype run that compares directions builds 3 to 5
    full-size variants behind one switcher, then hands off a neutral table and a
    separate recommendation.
  - `ui-taste.md`: when the user corrects UI work or asks, it proposes rules for
    the consumer's `DESIGN.md`. It stops for approval before writing, never
    commits or pushes, writes nothing in an unattended run, and never runs as an
    automatic end-of-run step.

  The rules are adapted from emilkowalski/skills at `f2a50de` under MIT; the
  notice is [`ui-LICENSE`](../plugin/adapters/ui-LICENSE). Source errors were
  corrected rather than copied. A Motion `{type: "spring", duration}` spring
  ignores gesture velocity, so the web reference uses `visualDuration` with
  `bounce`. Motion reports velocity in px/s while Vaul's dismiss threshold is
  0.4 px/ms. Vaul v1.1.2 dismisses at 25% of the drawer, not 40-50%. The web
  guidance does not claim that hStack supports web work; that still needs
  observed proof on both hosts.
- **Swift concurrency reference.** `swift-best-practices/references/concurrency.md`
  covers isolation, `Sendable`, actors and Swift 6 migration, and loads only for
  that work. It changes isolation or concurrency build settings only when the
  project already uses them or the owner asks. The Swift baseline gains an
  availability rule: guard a use with `#available` and a declaration with
  `@available`, tied to the deployment target.
- **SwiftPM false pass fixed (#175).** On Swift 6.4.2 a package with
  `swift-tools-version:6.0` turns an `XCTFail` inside a Swift Testing `@Test`
  into a warning, so `swift test` exits 0. The helper now sets
  `SWIFT_TESTING_XCTEST_INTEROP_MODE=complete` for `swift test` unless the
  request sets a mode, records it as `helper_env`, records the package's
  `swift_tools_version`, reads the Swift Testing total from its own report, and
  scans the output in every mode for the interop warning. A hit is `failed`, or
  `incomplete` under `none` or `limited`. `withKnownIssue` stays exempt. This is
  the first native helper change since 0.5.2.
- **Claude Code session markers accepted (#156).** Claude Code 2.1.317 writes
  `.in_use/<pid>` and `.orphaned_at` into the plugin's install folder. The
  installed-payload check treated them as unexpected, so `bind` and every helper
  that needs a binding failed in Claude Code sessions. The inventory now skips
  exactly those shapes, and look-alikes still fail.
- **Orca bot proof lanes on 1.4.281 (#174).** The Orca bot page, kit, ADR 0007,
  README and user guide record lanes 5, 6 and 8 and the #172 wording as observed
  on Orca 1.4.281. Documentation only.

## Upgrade

Update or reinstall the plugin on each host, as in the
[0.5.8 upgrade](RELEASE-0.5.8.md#upgrade), then restart the Claude Code process
and start fresh sessions. Check that the resolved payload reports 0.5.12.

```sh
claude plugin marketplace update hstack
claude plugin update hstack@hstack
```

```sh
codex plugin marketplace upgrade hstack
codex plugin add hstack@hstack
```

`setup-hstack` is unchanged, so a project that already ran setup keeps its
`.hstack/models.md` as it is.

The Bun install key is unchanged from 0.5.11: neither `package.json` nor
`bun.lock` in `hugues-mode/scripts/` changed.

A consumer whose `swift test` runs through the helper now gets
`SWIFT_TESTING_XCTEST_INTEROP_MODE=complete` unless its request sets a mode. A
suite that passed only because an `XCTFail` was downgraded to a warning now
reports `failed`. That is the fix, not a regression.

## Validation

Static checks establish source and wiring contracts only. They ran at the
release head on macOS with Python 3.15.2 and Node 22.23.4.

| Static release check | Result | Scope |
|---|---|---|
| `python3 -m unittest discover -s tests -v` | PASS, 647 cases | Current source, installed adapters, helper contracts and historical restoration driver. |
| `./scripts/check-plugin.sh` | PASS, 64 skills | Plugin layout, manifests, installed payload and the upstream-name guard. |
| `python3 scripts/check_core.py` | PASS, 554 archive files, 22 core playbooks | Canonical source and core workflow contracts. |
| `python3 scripts/upstream-diff.py check` | PASS, 554 ledger rows | Pinned upstream source and responsibility accounting. |
| `python3 scripts/check_whitespace.py` | PASS | Repository whitespace. |

The SwiftPM fix was observed end to end on macOS with Swift 6.4.2. The same
package, `swift-tools-version:6.0` with one `@Test` that calls `XCTFail`, ran
through the helper with the mode unset. On 0.5.11's helper it gave
`outcome: passed` with 0 failed and exit 0. On this release's helper it gave
`outcome: failed` with 1 failed and exit 1. Captured Swift 6.4.2 outputs back
the unit cases for the default, `complete`, `none`, tree console output,
parameterized and known-issue runs.

Each of #181 to #185 was reviewed once on a different Claude model during
development, then reviewed again before merge by Gemini 4 Neon (High) through
the Antigravity CLI. That review approved #181, #182, #183 and #185, and found
one defect in #184: a negative-control test that searched a file path instead
of its pattern and so could never fail. The fix was re-reviewed and approved.

The `hugues-mode` helper and its Bun suite are unchanged since 0.5.11 and were
not rerun.

## Known gaps

- No agent run has followed the UI adapter on real UI. No feel check has been
  recorded on a device or in a browser. Whether a run reaches the adapter from
  the router line is unobserved.
- The Motion and Vaul values were checked against their documentation and
  changelogs, not by running them.
- The concurrency reference has not been used on a real Swift project.
- The SwiftPM fix was observed on macOS with Swift 6.4.2 only. Linux, older
  toolchains and Xcode projects with their own interop settings are unobserved.
- The reverse interop case stays open as
  [#180](https://github.com/hugues-vnsgn/hstack/issues/180): a failing `#expect`
  inside an XCTest case passes when the request sets the mode to `none`.
- The fixed session-marker check against a live installed cache was not
  observed.
- No Codex or Cursor session ran for this release.
- The update from 0.5.11 to 0.5.12 is unobserved on every host.
- The gaps listed in the [0.5.11 notes](RELEASE-0.5.11.md#known-gaps) carry over
  unless this page says otherwise.
