# Control-adapter contract

Benny does not know how to start or drive every app. The project's own `verify-<app>` skill does. It is the adapter, and its `features/` folder is the feature map. No setting names either one.

If the skill, the feature file, or a required capability is absent, ambiguous, or incomplete, the outcome is `blocked`.

**The project has no `verify-<app>` skill.** Tell the user that [create-verification-skill](../../create-verification-skill/SKILL.md) writes one, and how to start it: `/hstack:create-verification-skill` in Claude Code, `/create-verification-skill` in Antigravity, or `/skill:create-verification-skill` in omp. Do not write one inside a reproduce run.

**A skill or a feature file lacks something.** Name the missing part. The user can add it, or run `maintain-verification-skill` in the same way.

## Required capabilities

| Capability | Where the project's skill says it | What drives it if the skill names no tool |
|---|---|---|
| Bring up | Launch, Doctor | None. Without a launch command, the run is blocked. |
| Drive UI | Drive | [control-ui](../../control-ui/SKILL.md) for web and Electron, [control-cli](../../control-cli/SKILL.md) for a CLI or TUI, the repository's simulator skill for iOS and Android |
| Drive mapped features and states | `features/` | None. Without a matching feature file, the run is blocked. |
| Inspect state | Evidence, and the feature file | The same control skill, read-only |
| Screenshot | Evidence | The same control skill. control-cli saves the terminal's text instead. |
| Recording | Evidence | The [recording commands](#recording) |
| Cleanup | Cleanup | None. Stop only what this run started. |

### Bring up

Start the requested app revision in the requested test environment. The adapter must distinguish the target app from a similar window, shell, or production instance.

### Drive UI

Perform real user actions: click, type, press keys, scroll, drag, resize, and navigate through app controls. Prefer roles, labels, and stable selectors. Use coordinates only after a fresh screenshot. Note each action and the state change that you observed.

Do not set internal state, call hidden app methods, write directly to storage, or inject DOM changes to create the symptom.

### Drive mapped features and states

Read the relevant feature file before driving the app. When it lists states to exercise, use that list to find the one in the report.

You may arrange a state through safe fixture data, permissions, flags, service responses, or supported test controls. Arranging a precondition is not permission to inject the reported symptom. The repro itself must still come from real user interaction.

Between two attempts, use the reset that the skill or the feature file names. If neither names one, clean up and launch again.

### Inspect state

Read state to confirm what the UI shows: the accessibility tree, the DOM or view hierarchy, process state, local logs, network request status, or debug state that the app exposes. Inspection is read-only. If a query changes state, it belongs in "Drive UI" and must represent a real user action.

### Screenshot

The screenshot must show enough of the app to prove that the correct app is under test.

### Recording

Use what the project's skill says. Otherwise, use these commands. They are the same on every host.

| App | Command | Good to know |
|---|---|---|
| Web | Playwright: `browser.newContext({ recordVideo: { dir: "<folder>" } })` | The file exists only after `await context.close()`. It needs Playwright's own ffmpeg. `npx playwright install ffmpeg` is an install, so ask the user first. Without it, `page.screencast.start({ onFrame })` in newer versions still delivers each frame as a JPEG. |
| iOS simulator | `xcrun simctl io <udid> recordVideo --codec=h264 <file>.mov` | Wait for `Recording started` on stderr. Send SIGINT to that process to stop, then wait until it exits. Use the UDID of the simulator that this run started, not `booted`. |
| Android | `adb -s <serial> shell screenrecord --time-limit <seconds> /sdcard/<file>.mp4`, then `adb -s <serial> pull /sdcard/<file>.mp4 <folder>` | It stops at the limit, which is at most 180 seconds. Delete the copy on the device. |
| macOS | `screencapture -x -V <seconds> <file>.mov` | It records the whole main screen, so ask the user to close private windows. macOS wants the Screen Recording permission for the terminal, which only the user can grant. |
| CLI or TUI on macOS | `script -q -r <file> <command>` | `script -p <file>` plays it back. |
| CLI or TUI on Linux | `script -q -c 'sh "<run.sh>"' <file>` | Write the command into `run.sh` with your file tool, because `-c` gives its text to one more shell. This is util-linux `script`. The file is the terminal's text, so `cat` shows it. |

hStack has seen only the frame-by-frame way of the web row and the `script` row for macOS work. The others are not yet seen.

The recording must show the discriminating final state, not only setup or a loading screen. Open it after you stop it. Keep passwords, tokens and other people's data out of it.

### Cleanup

Stop processes and sessions that this run created. Remove its disposable browser or app profiles, temporary workspaces, fixtures, debug ports and tunnels. Say what was stopped, removed, retained, or left for a person.

Cleanup must not delete user work or the evidence.

## Adapter behavior

- Use the same environment inputs for baseline and patched builds.
- Surface startup failures as failures.
- Bound retries.
- Keep secrets out of logs and artifacts.
- Keep captures outside the repository.
- Avoid production changes. A safe test action needs the user's yes.

## Environment translation

Before declaring an environment block, restate the defect without platform-specific nouns and ask whether the same behavior can be tested safely in the available environment.

Examples:

- A named browser may mean any external browser.
- A named key may mean the configured shortcut.
- A named remote host may mean a delayed or disconnected remote target.

Use a translated attempt only when it tests the same underlying behavior. Label it as translated evidence in `reason`. Do not call it an exact repro when the missing environment is part of the defect.

Hardware prompts, operating-system permission dialogs, device-only APIs, and unavailable account states may be real blocks.
