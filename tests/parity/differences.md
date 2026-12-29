# Allowed differences

The Rust factory may differ from the Python factory 0.3.1 in thirty-two places. Anything else is a fault.

1. **The wording of `--help` and of usage errors.** The commands, the flags and the exit codes stay the same. `hstack help` and `hstack -V` work too.
2. **The version line.** `hstack --version` names the Rust release.
3. **`doctor` away from macOS.** It reports a skipped sandbox check as failed.
4. **The wording of a library's error,** such as the TOML reader's. The same file is refused, and the text before the library's part is equal. The answers mark that part as `library`.
5. **`NaN`, `Infinity` and a number that is too large, such as `1e400`, in JSON.** Rust refuses them. The run treats such an answer of a worker as broken, and the Diff Gate treats such a `package.json` as invalid, which fails the change.
6. **Two corners of TOML.** Rust refuses a whole number outside 64 bits, which Python takes. It refuses a decimal number that is too large, such as `1e400`, as broken TOML, where Python names the key. Rust may accept the newer TOML 1.1 syntax, which Python refuses. The case `edge-budget-max-worker-timeout-s-6` shows the first.
7. **An empty `HOME`.** Rust takes the home folder that the system knows for the user. Python takes `/`, which leaves the user's own folder without protection.
8. **A leftover program that nobody can judge.** If `ps` fails, or if a killed group still runs after two seconds, Rust says that it may still run, keeps its record and refuses the command, so that no second worker starts in the same folder. The next command tries to stop it again. Python takes it for gone and goes on. If the first program of a group is about to end, or is dead but still listed as in some containers, Rust stops the rest of the group. Python takes the group for gone.
9. **A file name that is not UTF-8 in a violation of the Diff Gate.** Rust shows U+FFFD for each bad byte. The rules see the real name in both, and so does the list of changed files.
10. **A Gradle report that is not UTF-8.** Rust counts it as failed. Python reads the encoding that the report names.
11. **A whole number outside 64 bits in the answer of a tool.** Rust leaves out such a `num_turns`, and it refuses a finding with such a `line` as malformed. Python keeps both. The case `edge-builder-num-turns-7` shows the first.
12. **Three corners of `package.json` in the Diff Gate.** Two whole numbers outside 64 bits count as equal if they are the same as decimal numbers. Two JSON escapes for half of an emoji count as equal too. `npm` cannot tell them apart either. Python can, and fails the change. A file in UTF-16 or UTF-32 without a byte order mark fails the change in Rust. Python reads it, Node does not.
13. **A Gradle report that costs too much to read.** Rust counts a report that is too big, or that has a document type, as failed. Python reads the first and refuses only some of the second. The case `edge-gradle-report-5` shows a harmless document type.
14. **A file name in test output that the system finds too long.** Rust ignores it. Python stops with an error.
15. **Odd messages to `hstack mcp`.** Rust answers with an error where Python goes on: a line that begins with a byte order mark, a line with bytes that are no UTF-8, and an `id` outside 64 bits. It shows U+FFFD for the JSON escape of half an emoji.
16. **How the Diff Gate starts Git.** Rust uses the repo's toolchain and none of the owner's Git settings, as for every other call. Python uses the `git` on hStack's own `PATH` with the owner's settings. A changed `package.json` in a folder whose name is not UTF-8 fails the change in Rust.
17. **A program file that is no program,** such as a text file without a `#!` line. The system runs it as a shell script for Rust. Python stops with an error. Only a broken toolchain folder has one.
18. **Half of an emoji in an issue or a pull request.** Python refuses such an issue, Rust shows U+FFFD in its place.
19. **A run whose branch is its base branch.** Rust refuses it before pushing or opening a pull request. Python does not check it.
20. **An `origin` whose host has `ı` or `İ` for the `i` of `github.com`.** Rust refuses it. Python takes it for `github.com`.
21. **A verifier whose login was refused and that also changed its folder.** Rust blocks the run. Python renews the login and asks again. The cage makes that folder read-only, so it should never happen.
22. **A worker or a stop that fails together with the ledger.** Rust tells the first cause, and after a stop it exits with the code of the signal. Python tells the error of the ledger.
23. **An empty path on the command line,** such as `--home ""`. Rust refuses it with exit code 2. Python takes the current folder.
24. **A `claude` or `agy` that answers `doctor` and leaves a program behind that holds its output open.** Rust takes the answer. Python waits 15 seconds and fails the check.
25. **No folder for temporary files.** If neither `TMPDIR`, `TEMP` or `TMP` nor a folder of the system takes a file, Rust stops. Python tries the current folder last.
26. **The base branch of a pull request.** Rust asks `gh` for it, and refuses an answer without one. `hstack merge` and `hstack resume` refuse an open pull request that goes into another branch than the run was checked against. One that was merged there ends the run in `BLOCKED_PR_DRIFTED`. Python does not look at the base, merges the first and writes `MERGED` for both.
27. **A pull request from a fork.** Rust asks `gh` where the branch is, and refuses an answer that does not say it. A resume that looks for the pull request of a branch asks for up to 1,000 instead of the 30 newest and ignores those of forks. An open one from a fork is never merged. Python takes it as the one of the run.
28. **A merge that GitHub accepted and has not done.** Rust reads the pull request again after `gh pr merge`, up to five times. It writes `MERGED` only when GitHub says so, and else `hstack merge` exits with 1. Python writes `MERGED` when `gh pr merge` worked.
29. **The repository of a pull request.** Rust asks for the pull request by its recorded address and compares the repository in the answer with `origin` in the owner's checkout. If they differ, `hstack merge` and `hstack resume` refuse and the run stays as it is. Python looks up the number in the repository that the mirror comes from. The case `edge-view-pr-url-value-2` shows the message.
30. **A merge that ends at the first look at the pull request.** Rust notes the failure in the ledger with the action `pr_view`, as it does for the checks with `pr_checks`. Python notes only the second.
31. **The three new keys of 0.12.0.** Rust accepts `playbook` in a spec, `test_paths` in `[verification]` and `skills` at the top level of a repo config. Python 0.3.1 refuses them as unknown keys. The keys do not change a run yet.
32. **The version of the ledger.** Rust writes version 5, which holds the playbook and the step of a run and the rules of an attempt. It upgrades a ledger of 0.3.1 and keeps a copy, but refuses while a run in it is not finished. Python reads version 4 only and refuses version 5.
