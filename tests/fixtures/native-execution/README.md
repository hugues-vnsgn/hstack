# Captured native execution output

These files are original native output captured on 2026-10-19 with Swift 6.4,
Xcode 27.0 and the consumer Gradle wrappers. `captures.json` records exact
commands, working directories, exit codes and file hashes. The XML, JSON and
terminal bytes are inputs to installed public CLI regressions in
`tests/test_native_exec.py`. The helper implementation does not generate their
expected statuses or counts.

XCTest captures compare ordinary parallel output with `--verbose` output for
a real `XCTSkip` and a real passing XCTest. Only verbose output exposes terminal
case results on this toolchain. Swift Testing captures cover both enabled
runners, `--disable-xctest` primary-path output and `.disabled` count semantics.
The Xcode bundle contains one pass, one expected failure and one unexpected
failure. Its summary was captured with schema `0.4.0`.

Gradle captures include ten failing JVM tests, a Kotlin compiler error and an
offline missing-dependency failure from a disposable copy of the KMP fixture.
The missing dependency is intentional. The unmodified fixture resolved cached
dependencies successfully and is not represented as an offline failure here.
Swift compiler captures contain five source errors. The PTY variant includes
ANSI progress controls; diagnostic text itself was uncolored on this toolchain.

Text captures use binary diffs to preserve terminal bytes and trailing spaces.
Their full contents remain readable on disk. Absolute paths, timestamps and
simulator identity belong to the captured attempts. Replaying these files
through a controlled child tests helper interpretation, not native host adoption.
The original bundles, logs, source consumers, runnable capture scripts and
post-cleanup reads remain in the task evidence store.

## Issue 109 matrix regressions

The `u3-*.txt` files are matching diagnostic-line excerpts from the retained
issue 105 U3 evidence. They preserve original spelling and order. The iOS RED
excerpt includes the decisive assertion from original stdout line 357.

- `u3-ios-red.txt` comes from `ios-swiftui-codex/evidence/native/attempt-kvgary0w/stdout.log`.
- `u3-swiftpm-noise.txt` comes from `../u3-fixture-evidence/attempts/attempt-pylzix3u/stderr.log`, a retained passing SwiftPM fixture-preparation run with the same policy registration noise reported in finding 18. The U3 Claude cell retained no such raw line, so this adjacent passing capture supplies it.
- `u3-xcode-noise.txt` comes from `kmp-shared-codex/evidence/native/attempt-u2bc2tyi/stdout.log` and `stderr.log`.
- `u3-gradle-noise.txt` comes from `android-compose-codex/evidence/green-build/attempt-wlxierxb/stdout.log`.
- `adb-pass.txt` and `adb-failure.txt` are complete captured raw protocol output from `android-compose-codex/evidence/green-instrumentation.log` and `red-instrumentation.log`. The failing capture has a terminal failure without a start bundle. It still proves failure, while the parser marks its protocol incomplete.

The source root is the owner's local `hstack.worktrees/_notes/issue-105/u3-evidence/`.
`adb-zero.txt` and `adb-crash.txt` were captured on the worker-owned read-only Medium_Phone_API_36.1 during issue 109 proof. The zero run excluded the fixture class with `-e notClass`. The crash run force-stopped only the disposable fixture process during instrumentation. Both retained ADB process exit 0. Duplicate, conflicting and truncated variants are explicitly constructed parser counterexamples.

## Issue 175 XCTest interop captures

The `swift-testing-interop-*` and `swift-testing-known-issue-complete` captures are
original output from 2026-12-03 with Apple Swift 6.4.2 (Xcode 27.2). Each is one
`swift test --parallel --verbose` run of a throwaway package declaring
`// swift-tools-version:6.0` with a library target and one test file. Each has the XCTest
XML, the Swift Testing `-swift-testing.xml` sibling and the Swift Testing stdout. The
test file is:

```swift
import Testing
import XCTest
@testable import Lib
@Test func interopFailure() { XCTFail("interop failure inside a Swift Testing test") }
```

- `default` has no `SWIFT_TESTING_XCTEST_INTEROP_MODE` in the environment, which is
  `limited` for this tools-version. The test passes with two warnings and exit 0, and
  neither XML shows them.
- `complete` fails the test with exit 1 and a `failure` element. `none` passes with no
  warning at all.
- `parameterized` is `default` for `@Test(arguments: [1, 2]) func paramFailure(x: Int)`
  with the same `XCTFail`. Its warnings read `recorded a warning with 1 argument x → 1 at`.
- `tree-default` and `tree-none` are the `interopFailure` package run with
  `SWT_ENABLE_EXPERIMENTAL_CONSOLE_OUTPUT=1`, which switches the console to a tree that has
  no `Test run with N tests` line and no `recorded a warning` line.
- `known-issue-complete` runs `@Test func knownIssueXCT() { withKnownIssue { XCTFail("known interop failure") } }`
  and `@Test func passingAssert() { XCTAssertTrue(true) }` under `complete`. It exits 0, and
  the console shows the interop lines as known issues, not warnings.

`captures.json` records each command, mode and exit code, with a one-line description of the
package; the test file source is above. The helper tests replay these bytes through a
controlled `swift`, so they test interpretation, not the toolchain. The optional live test
builds the `interopFailure` package and runs on macOS, or elsewhere with `HSTACK_LIVE_SWIFT=1`,
and only where Swift 6.4 or later is installed.

## Issue 180 Swift Testing check inside an XCTest case

The `swift-testing-expect-in-xctest-*` captures are original output from 2026-12-04 with
Apple Swift 6.4.2 (Xcode 27.2). Each is one `swift test --parallel --verbose` run of a throwaway
package declaring `// swift-tools-version:6.0`, with a library whose `lib()` returns 1 and one test
file, run through `plugin/adapters/native_exec.py swiftpm` as of `f27d6fa`. The test file is:

```swift
import XCTest
import Testing
@testable import Lib

final class XCTestSide: XCTestCase {
    func testExpectInsideXCTest() {
        #expect(lib() == 2, "expect failure inside an XCTest case")
    }
}
```

- `default` has no `SWIFT_TESTING_XCTEST_INTEROP_MODE` in the request, so the helper sets
  `complete`. The case fails with exit 1 and a `failure` element, and the console shows
  `Expectation failed: lib() == 2`.
- `none` passes with exit 0. The console is a plain XCTest pass with no warning, the XCTest
  XML lists the case with no `failure`, and the Swift Testing sibling reports 0 tests.
- `none-disabled` is `none` with `--disable-swift-testing`. It also passes with exit 0 and has
  no Swift Testing sibling.

The helper reported `passed` for `none` and `none-disabled` at that commit. The `none` stdout
and both reports look like a correct XCTest pass, so no rule can read a hidden failure from them.
`limited`, `strict`, the unrecognized mode `bogus` and the default mode with
`--disable-swift-testing` failed the same package with exit 1 through the same helper. They are
not captured.
