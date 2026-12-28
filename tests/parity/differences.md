# Allowed differences

The Rust factory may differ from the Python factory 0.3.1 in three places. Anything else is a fault.

1. **The wording of `--help` and of usage errors.** The commands, the flags and the exit codes stay the same.
2. **The version line.** `hstack --version` names the Rust release.
3. **`doctor` away from macOS.** It reports a skipped sandbox check as failed.
