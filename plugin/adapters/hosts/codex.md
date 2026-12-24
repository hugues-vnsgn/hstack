# Codex

You are running in Codex. Read this page before any other command.

**Reading.** Codex cuts the middle out of command output above 10,000 tokens, about 40 KB. Read one file per command, and a longer file in ranges. If you see `truncated output`, read the missing range before you go on.

**Sandbox.** Start Codex with `codex --add-dir <evidence store> --add-dir <worktree root>`, so that it can write there with the sandbox on. Otherwise ask to escalate each command that the sandbox blocks. Known ones are `adb`, `xcrun simctl`, the Gradle wrapper, `swift build`, `swift test`, and `git` index writes in a linked worktree.

- Run commands directly, never through a wrapper script that runs arbitrary arguments.
- Keep the evidence store you resolved. Use `/tmp` instead only when your final message names it.
