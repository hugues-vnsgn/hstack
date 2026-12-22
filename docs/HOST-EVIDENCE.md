# Host evidence

What was observed on a real host or tool, and what was not. Each passage moved
word for word from the plugin page its heading names. No agent loads this page,
and nothing here is an instruction.

## native-execution.md

Now at `plugin/skills/hugues-mode/references/native-execution.md`.

### SwiftPM

- XCTest needs `--parallel` to write xunit and `--verbose` to expose terminal
  case results for skip accounting on the observed Swift 6.4 toolchain.
- For `swift test` the helper sets `SWIFT_TESTING_XCTEST_INTEROP_MODE=complete`
  unless `env` names a mode, because on Swift 6.4.2 (observed 2026-12-03) an
  `XCTFail` inside a Swift Testing `@Test` in a package below
  `swift-tools-version` 6.4 otherwise passes with warnings and exit 0.
- On Swift 6.4.2 (Xcode 27.2), observed 2026-12-03, `complete` fails the test
  and `strict` stops the process with a fatal error. `limited`, the default for
  a package below `swift-tools-version` 6.4, turns the failure into warnings,
  passes the test and exits 0. `none` records nothing. Neither report shows the
  downgrade: the Swift Testing sibling lists the case with no `failure`.
- On Swift 6.4.2 (Xcode 27.2), observed 2026-12-04, a failing Swift Testing
  `#expect` inside an XCTest case under `none` left that case passed in the
  XCTest report, printed no warning and exited 0. It did so with and without
  `--disable-swift-testing`. The same package failed under the default,
  `limited`, `strict` and an unrecognized mode.

### Xcode

- The observed Xcode 27 schema requires `expectedFailures`.
- An `xcodebuild test` run of the same package failed with exit 65 and one
  failed test in its result bundle, so the Xcode lane was not affected there; an
  Xcode project with its own settings is unobserved.

### Gradle and ADB

- Gradle connected tests such as `connectedDebugAndroidTest` remain an
  unobserved gap on this machine. The UTP host component
  `android-test-plugin-host-additional-test-output` is missing. The direct ADB
  instrumentation observation does not establish that the Gradle connected path
  works.
- Ignored `-3` and assumption-failure `-4` bundles are covered by constructed
  parser tests. An on-device `@Ignore` run remains unobserved.
