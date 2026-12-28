# Allowed differences

The Rust factory may differ from the Python factory 0.3.1 in eight places. Anything else is a fault.

1. **The wording of `--help` and of usage errors.** The commands, the flags and the exit codes stay the same.
2. **The version line.** `hstack --version` names the Rust release.
3. **`doctor` away from macOS.** It reports a skipped sandbox check as failed.
4. **The wording of a library's error,** such as the TOML reader's. The same file is refused, and the text before the library's part is equal. The answers mark that part as `library`.
5. **`NaN`, `Infinity` and a number that is too large, such as `1e400`, in JSON.** Rust refuses them. The run treats such an answer of a worker as broken, and the Diff Gate treats such a `package.json` as invalid, which fails the change.
6. **Two corners of TOML.** Rust refuses a whole number outside 64 bits, which Python takes. It refuses a decimal number that is too large, such as `1e400`, as broken TOML, where Python names the key. Rust may accept the newer TOML 1.1 syntax, which Python refuses. The case `edge-budget-max-worker-timeout-s-6` shows the first.
7. **An empty `HOME`.** Rust takes the home folder that the system knows for the user. Python takes `/`, which leaves the user's own folder without protection.
8. **A leftover program that nobody can judge.** If `ps` fails, or if a killed group still runs after two seconds, Rust says that it still runs. Python says that it is gone.
