# Mobile lanes

source: hStack first-release requirements; conceptual reference to hstack-alpha (retired predecessor; GitHub osxsystem/hstack, deleted 2026-10-16; bytes retained in `provenance/upstream/hstack-alpha-99cc612/`) at `99cc6129aea3f702ee6cd3b448e4f67700b4353c`, `packs/mobile/skills/mobile-proof/SKILL.md`, `packs/mobile/references/platforms.md`, `packs/mobile/references/evidence.md` and `packs/mobile/references/kmp-compose-pilot.md`. No consumer code or managed-worker runtime is imported.

Read this file before a mobile build, bug fix, feature, refactor, prototype or proof. The selected lane binds the target and observations, not just a command name.

## Authority and discovery

Establish the consumer repo, revision, worktree, permitted files and execution authority from the owner's instruction. A generic mode request or a plan naming an app grants no consumer edit, copy, build, install or runtime authority. Keep consumer apps and copied fixtures outside the plugin; preserve tracked fixture baselines. If authority is missing, perform the authorized read-only investigation and report the required scope.

Read the consumer's AGENTS.md and build configuration before selecting argv. Identify Xcode project/workspace, schemes, test plans and destinations; Gradle wrapper, modules, flavors, targets and source sets; native entry points; and existing verification scripts. Invoke the applicable project `verify-<app>` through supported native invocation; unavailable, disabled, denied or unknown invocation holds the dependent lane. Never substitute a body read. A user handoff is conditional on the host requiring explicit invocation. Use its recorded commands, selectors and readiness signals only after checking current authority and repository facts. Use repository-supported commands and explicit target/device identities rather than cached versions or guessed tasks. Resolve the current authorized consumer and its actual scheme/variant from the task; a historical plan selection is not the current target.

Keep SDK/JDK selection process-local when authorized. Missing tools, licenses, signing, credentials or system changes are blockers to name, not implied repair authority. Serialize simulator and emulator runs when local resource contention would mix evidence. Allocate, boot, install or stop a runtime only within the owner's scope; retained artifacts must survive cleanup.

## Proof-tool preflight

Before planning lanes, run the first step of [mobile-proof](../playbooks/mobile-proof.md). Record the Bash sandbox as on or off, host/version, OS and tool versions. Reconcile prospective tools with the authorized project's native verification recipe and current configuration. Use one real, harmless operation per required tool under the active settings. A version or help listing alone does not establish a device operation. Examples, only where the prospective lane needs them:

- Run the Gradle wrapper's `help` task.
- Run `adb devices`.
- Run `xcrun simctl list devices available` plus one read-only command on the selected booted device.
- Run the program's own emulator boot helper when an Android runtime is needed, within the owner's runtime authority.
- Make one XcodeBuildMCP CLI call when an iOS measurement needs it.
- Run `gh api user`.

Retain argv, exit code, output and a `works` or `blocked` verdict for each tool. An unavailable executable is blocked; an unrun operation has no exit code. For MCP calls, retain structured arguments and response status instead of inventing argv or an exit code. A blocked tool drops or replaces its lane up front and remains a named gap. Use the host baseline before changing settings after a blocked result.

## Host baseline

After a blocked proof-tool check, run the same operation outside the agent before changing agent settings. Keep the same target and working directory. With the Bash sandbox off, the agent's shell counts as the baseline and must be labelled as such. With it on, print the exact command for the owner to run in a plain terminal outside the agent and retain the returned output. A missing owner result leaves the baseline blocked.

Record tool versions, time and the last good run from earlier evidence, or `unknown` when none is available. If the baseline fails too, report a host blocker to the owner and stop iterating on agent settings. If it passes, route the agent-environment defect to [build-doctor](../playbooks/build-doctor.md). Preserve both results. A baseline alone does not prove the consumer build, tests or user journey.

## Lane evidence

Before selecting a lane, record each dimension separately. Use `unresolved` for missing evidence. Cite an explicit phrase in the current request or a path and relevant declaration from source actually read. A filename, historical app selection or routing example is discovery context, not a source observation.

| Dimension | Record and evidence |
| --- | --- |
| Platform | Android, iOS or every affected platform, with the request phrase or repository target declaration. |
| Implementation language | The language of the affected app or shared code, with its explicit request phrase or source declaration. Keep build-script language separate. |
| Framework or shared ownership | The affected UI framework, native bridge, common source set or native-only ownership, with scoped source and configuration evidence. Keep this unresolved when only platform or language is known. |
| Affected target | The actual module/source set, scheme/variant and requested proof destination. Record each unknown component; a device family does not identify a scheme, variant or device instance. |

For a read-only preview, an explicit language in the request supports a **request-derived** language and provisional lane. Verify it against the affected repository source **before execution**. Scoped source evidence takes precedence over generic examples or an unverified request assumption; report any conflict. Inspect the affected source sets and callers before asserting shared ownership. A Kotlin file alone does not establish KMP or CMP, and a Swift file alone does not establish SwiftUI.

Android, Gradle or Pixel establish platform/toolchain context only; keep implementation language unresolved until supported. iOS or Xcode likewise supply no Swift evidence. `build.gradle.kts` establishes the **build-script DSL**; a Java app can use that file. Read the affected app or shared source to establish its language. For example, an Android/Gradle-only preview records Android with unresolved language and ownership. If the request names a Pixel emulator, record that requested destination with its request phrase, while module, source set, scheme, variant and device instance remain unresolved. A source pathname is useful discovery context; it does not establish the configured target identity. A read Java declaration supports Java even when the build file uses Kotlin DSL; do not relabel it Kotlin to fit this package's native lane table.

Select an action route from intent even while evidence is missing: a toolchain diagnosis still goes to `build-doctor`. Keep generic obligations, including repository discovery, authorized build/test evidence, actual target and changed-path proof. An unresolved implementation language selects no language-specific lane or test runner. A known language outside the lane table records that support gap and uses repository-supported proof after discovery; it gains no Kotlin/Android or Swift/iOS support claim. Record these prerequisites in the preview and resolve them before consumer implementation or checks; authorized read-only diagnosis can continue.

## Required lanes

| Domain | Build and tests | Behavior proof | Bundled guidance |
| --- | --- | --- | --- |
| Swift/iOS | Repository-selected Xcode build and relevant XCTest slice on the explicit simulator destination. Preserve xcodebuild logs and xcresult. | Drive the changed user path on that iOS simulator and retain screenshots/verdict. For a bug, preserve the failing path before the fix. | [Swift baseline](../../swift-best-practices/SKILL.md) and applicable SwiftUI or UIKit reference |
| Kotlin/Android | Wrapper-selected unit tests, relevant instrumentation tests for affected platform behavior, and selected APK variant. Preserve Gradle/JUnit reports and APK identity for the repository-selected variant. | Install that APK and drive the changed path on the explicit Android emulator. For a bug, preserve the failing path before the fix. | [Kotlin baseline](../../kotlin-best-practices/SKILL.md) and Android Compose reference |
| KMP shared logic | Execute common tests on each Android and iOS target, plus affected platform tests and native builds. Preserve each target's result and exported API identity. | Exercise at least one Android native caller and one iOS native caller of the changed shared contract. Check affected export, threading, cancellation, lifecycle and error behavior. | [Kotlin baseline](../../kotlin-best-practices/SKILL.md), KMP and applicable native interop reference |
| CMP shared UI | Build/test affected targets and native hosts; retain separate Android and iOS results. | Drive the changed shared UI on an Android emulator and an iOS simulator. Preserve screenshots and one explicit semantics or text-scaling observation, accounting for both runtimes and affected interop. | [Kotlin baseline](../../kotlin-best-practices/SKILL.md), CMP and affected native references |

Apply [the host contract's language rows](../../../adapters/host.md#read-before-you-act) before source reads and load only the references the affected behavior requires. These baselines ship with hStack. Personal expert skills such as `ios-tdd-practitioner`, `kmp-*`, `compose-multiplatform-ui` and `tdd-kmp` are optional supplements, reached through native invocation controls. Their absence does not block bundled guidance. The consumer's required verification recipe stays required.

## Size the live lanes to the change

A mobile PR's live box, from step 4 of the [multi-phase plan](../playbooks/multi-phase-plan.md),
holds one lane at the PR head for each risk row of the [mobile review lens](mobile-review.md)
that applies to the change. No lane count is fixed.

- One lane can cover several related risks. Each lane names the risks it covers and why they apply, its action, its expected state and its identified target.
- Give a reason for each risk that plausibly touches the change but does not apply. A risk that applies but was not run stays a named gap.
- A change that reaches the app has at least one lane on each affected platform. If no risk row applies, that lane drives the changed path. A result on one platform never covers the other, so a risk on both needs a lane or a named gap on each.
- A change that cannot reach the built app, such as a docs edit, runs no device lane. Mark its live box `n/a: <reason>`.
- The speed lane takes the perf box's measurement. Run it only when startup, a list or a query changes, once on each affected platform, and state the time limit for each run in the plan. A platform that was not measured, or not finished at the limit, is a named gap. For any other change, mark the perf box `n/a: <reason>`.
- Step 4 wants the unit, live and perf boxes checked. In the two cases above, `n/a: <reason>` settles the box, but never report it as a pass that ran. A missing device or tool is a gap, not `n/a`.

This sizing changes no other gate. For a change that reaches the app, the required lanes above and the regression, target-identity and interop rules still apply.

For changes spanning domains, select every affected lane. A linked framework is build proof; it does not prove a native caller ran. JVM tests do not establish iOS behavior. A simulator screenshot does not establish physical-device performance.

## Evidence and outcomes

Read the [durable evidence guide](evidence-guide.md) for recording commands and tools, dirty work, result-file provenance and post-teardown checks. Use its [Markdown template](evidence-template.md). Store each authorized run outside the repository in a task-specific evidence folder, for example `~/hstack-evidence/<date>-<task>/`. Preserve raw logs, xcresult bundles, JUnit XML, UI reports and screenshots next to evidence.md. Record:

- Plugin SHA, host name/version, consumer repo and SHA, and any dirty consumer diff that changes the tested artifact.
- Domain, scheme/variant, target and explicit simulator UDID or emulator serial/API identity.
- Every command as an argv array, its exit code, run outcome and artifact paths. Include failed attempts and retries.
- Tested app/APK/framework identity where applicable, using an artifact hash and the path that ties build, install and observation together.
- The original failing observation for a bug, final observation, independent review type, and every missing prerequisite or excluded target.

Inspect reports as well as exit codes. An exit code of zero with zero relevant assertions is incomplete. A skipped assertion is skipped, never passed; a retried or flaky assertion is flaky, never a clean pass; a wrong-target result is invalid for the requested target. Keep artifact provenance separate when several result files exist. A later pass does not erase a failed attempt.

Report run outcomes (pass, fail, flaky, skipped, incomplete) separately from support states (authored, static-tested, observed-pass, observed-fail, blocked, deferred). A completed playbook with a blocker still lacks that observed proof. The personal-workflow bar permits disclosed gaps; it never permits invented passes.

## Missing capabilities

Read [jev Drive](jev-drive.md) before choosing screen tooling. Repository instructions govern every fallback; missing required MCP access does not authorize a prohibited raw CLI. Use the available jev-ios-bridge mobile skills for judged screen proof after confirming their prerequisites and scoped execution authority. If the bridge or its required tools are unavailable, use authorized XCTest UI tests and simulator/device tooling for iOS, or instrumentation/UI tooling and adb screenshots for Android. Label this fallback **no judged verdict**, record what it actually observed and list the missing bridge proof. Screenshots alone do not show that the interaction passed.

If the runtime, host, device or execution authority is absent, mark the check blocked with that prerequisite. Keep the required check in the todo list. Finish the available checks and report the gap; do not replace runtime or native-caller evidence with compilation.

Consumer-app feature maps and the new CLI-first token-saving strategy remain deferred until after the first release. Continue the existing required build/test commands and native/UI checks; these playbooks add neither deferred feature to release acceptance.
