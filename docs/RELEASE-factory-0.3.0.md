# hStack AI Software Factory `v0.3.0`

Release `factory-v0.3.0` (`hstack-factory` version `0.3.0`) shows you what the factory is doing, and can run on Claude alone. The new Factory Board lists every run that can still move and whether a worker is alive on it. A run spends less time on checks that cannot change its result, and a killed run cleans up after itself.

**This release upgrades the ledger, and `0.2.0` cannot read the new one.** hStack keeps a copy of the old ledger. Read [Upgrade notes](#upgrade-notes) first.

Observed means that it ran on the maintainer's Mac on the date given. Unobserved means that only tests cover it. [docs/FACTORY.md](https://github.com/hugues-vnsgn/hstack/blob/factory-v0.3.0/docs/FACTORY.md) has the details of each point.

## See what a run is doing

- **Factory Board** ([#253](https://github.com/hugues-vnsgn/hstack/pull/253)). `hstack status --watch` redraws the active runs every 2 seconds. `hstack status --json` prints them once. `hstack mcp` serves the board to a chat. The board only reads, so it cannot start, publish, merge or close a run.
- **Live workers** ([#252](https://github.com/hugues-vnsgn/hstack/pull/252)). While a worker runs, the engine saves a beat every 10 seconds and the worker's newest tool call, such as `Edit src/cli.ts`. It never saves model text, tool output or command text.
- **`hstack close <run_id> --reason "<text>"`** ([#254](https://github.com/hugues-vnsgn/hstack/pull/254)) ends a run that you will not publish. It keeps the clone, the attempts and the history, and changes nothing on GitHub.

Observed on 2026-12-22 with Claude Code 2.1.354. A chat and `--watch` showed a live builder, and showed it as `stale` 30 seconds after the engine was killed. `close` ended three runs. Unobserved: `hstack mcp` in Codex or Antigravity.

## Run it on Claude alone

- **Claude as reviewer** ([#296](https://github.com/hugues-vnsgn/hstack/pull/296)). `verifier_driver = "claude"` reviews in a checkout that it cannot write to. If Claude also built the change, set `allow_same_vendor_verifier = true`.
- **A `PASS` from the builder's own vendor is advice only.** `hstack status` and the pull request text say so. In an exam, this reviewer caught 13 of 19 bad changes. Let somebody else review a change that matters.
- **The login is renewed** ([#316](https://github.com/hugues-vnsgn/hstack/pull/316)). When a `claude` worker is refused, hStack renews the login once with a short `claude` call outside the sandbox, and starts that worker again. The refused worker's edits are lost.
- **The ledger holds what a Claude review costs** ([#309](https://github.com/hugues-vnsgn/hstack/pull/309)).

Observed from 2026-12-23 to 2026-12-25. 24 runs with a live Claude builder and a live Claude reviewer were published and merged in a private Rust repo, and 3 in this repository. A login ran out during one run. hStack renewed it in 4 seconds, and the run reached `VERIFIED` without help. Unobserved: the renewal for a `claude` reviewer.

## Rules that the reviewer cannot check

- **The run stops** ([#328](https://github.com/hugues-vnsgn/hstack/pull/328)) when the reviewer could not check a rule about secrets, permissions, money or personal data. The blocker names the rule.
- **`read_only_dirs`** ([#329](https://github.com/hugues-vnsgn/hstack/pull/329)) lets `claude` workers read folders outside the repo, such as the source of your dependencies.

Observed on 2026-12-23 on a private Rust repo. A change leaked a token through a log line of its web framework. Before, the Claude reviewer passed it 3 of 3 times. With #328 the run stopped 3 of 3 times. With the framework's source to read, the reviewer refused it 3 of 3 times and named the lines. Unobserved: the `agy` reviewer with this rule. It sees only the diff, so it may stop more runs.

## Fewer wasted minutes and fix rounds

- **The base is checked only when the head is red** ([#302](https://github.com/hugues-vnsgn/hstack/pull/302)), and then only up to the last command that failed ([#356](https://github.com/hugues-vnsgn/hstack/pull/356)). The old base check took 5 of 12 minutes on average over 10 runs. The time saved on a real repo is not measured. A spec with `allowed_failing_base_commands` still checks the base first.
- **A fix round hears about every red command** ([#301](https://github.com/hugues-vnsgn/hstack/pull/301)), not only the first.
- **`format_commands`** ([#310](https://github.com/hugues-vnsgn/hstack/pull/310)) formats the builder's change before Tier 1, for example with `cargo fmt --all`.
- **One retry after a refused tool call** ([#281](https://github.com/hugues-vnsgn/hstack/pull/281)). The builder hears which tool was refused.
- **A flaky test cannot hide a real failure** ([#278](https://github.com/hugues-vnsgn/hstack/pull/278)). The rerun uses the full command.
- **The builder is told that later work items cannot change its tests** ([#351](https://github.com/hugues-vnsgn/hstack/pull/351)), so that it compares single fields and not whole answers.
- **`sandbox_allow = ["localhost", "sysv_ipc"]`** lets a Tier 1 command start PostgreSQL. `sysv_ipc` is the new entry, and PostgreSQL needs both ([#296](https://github.com/hugues-vnsgn/hstack/pull/296)).

Unobserved: a live builder that repairs several failures in one fix round, `format_commands` in a run with a live builder or with a formatter other than `cargo fmt`, the base check after a red head in a run with a live builder, and a full run on a repo whose tests start PostgreSQL.

## Hidden test sets

- **A set is proven before the builder starts** ([#347](https://github.com/hugues-vnsgn/hstack/pull/347), [#352](https://github.com/hugues-vnsgn/hstack/pull/352)). Put a reference patch beside it, and `hstack run` stops if the set passes on the base or fails with the patch. `hstack check-holdout <repo_id> <name>` does the same by hand.
- **The builder does not learn which set failed** ([#289](https://github.com/hugues-vnsgn/hstack/pull/289)). You still see the name.

Observed on 2026-12-24 in this repository: the check of a set, by hand and in a full run with live workers.

## Nothing left behind

- **A stopped run cleans up** ([#340](https://github.com/hugues-vnsgn/hstack/pull/340), [#344](https://github.com/hugues-vnsgn/hstack/pull/344)). Ctrl-C, `kill` and a closed terminal stop the running command and remove its folders. After `kill -9`, the next `resume`, `publish`, `override-verifier`, `merge` or `close` of that run does it.
- **The copy of the `agy` login** in the folder of a killed attempt is removed too ([#339](https://github.com/hugues-vnsgn/hstack/pull/339)).
- **A leftover that hStack cannot identify** gets a warning with its number and the command that stops it.

Tests use a real `hstack` process and real signals, with stand-ins for the workers. Unobserved: a cleanup after a kill in a live run.

## Secrets, private paths and odd text

- **Private paths stay out of public pull requests** ([#283](https://github.com/hugues-vnsgn/hstack/pull/283), [#294](https://github.com/hugues-vnsgn/hstack/pull/294)). hStack refuses a spec whose title or first paragraph holds one, and shows `[path]` in text that comes from the run.
- **More secrets are hidden** in recorded commands ([#357](https://github.com/hugues-vnsgn/hstack/pull/357)) and around odd characters ([#319](https://github.com/hugues-vnsgn/hstack/pull/319)).
- **Odd text no longer crashes a run,** such as a NUL byte, half an emoji ([#298](https://github.com/hugues-vnsgn/hstack/pull/298)) or very deep JSON ([#286](https://github.com/hugues-vnsgn/hstack/pull/286)).

## Upgrade notes

- **The ledger moves to version 4** the first time a command opens it for writing. `hstack status` is one. The command prints where it put the copy, such as `~/.hstack/ledger.db.v2-backup` ([#304](https://github.com/hugues-vnsgn/hstack/pull/304)). Stop every `hstack` command and chat that uses the ledger before you install. Then run plain `hstack status` once, because the board does not upgrade a ledger.
- **To go back to `0.2.0`,** follow [Way back after an upgrade](https://github.com/hugues-vnsgn/hstack/blob/factory-v0.3.0/docs/FACTORY.md#isolation-and-safety-properties). Runs that you made after the upgrade are not in the copy. Also take the settings that are new in `0.3.0` out of `~/.hstack/repos/*.toml`, such as `format_commands`, `read_only_dirs`, `allow_same_vendor_verifier` and `sysv_ipc`, and name two vendors again. `0.2.0` refuses a config with them. Move each `reference.patch` out of `~/.hstack/holdouts/` as well, because `0.2.0` refuses a set that holds one.
- Observed on 2026-12-25 with a copy of a real ledger from `0.2.0`. All 9 runs, 110 events and 16 attempts were still there. `0.2.0` refused the new ledger and read the copy again.
- **A red base can go unseen.** When the builder's change is green, nothing checks the base any more. A change that also repairs a red base can reach `VERIFIED`, and nothing says that the base was red.
- **`hstack resume` refuses a config** that names other vendors than the run started with.

## Verification summary

Observed on the release branch on 2026-12-25, on macOS with Python 3.13.18:

- `./scripts/check-all.sh` passed, with 3,286 tests.
- `python3 scripts/release_check.py --tags-from-git -- factory 0.3.0` exited 0.

## Known gaps

- **`hstack merge` takes a cancelled check for a passed one** ([#358](https://github.com/hugues-vnsgn/hstack/issues/358)). Look at the checks on GitHub before you merge.
- **A usage limit loses the builder's unfinished edits** ([#346](https://github.com/hugues-vnsgn/hstack/issues/346)). `hstack resume` starts that builder again from a clean checkout.
- **A live worker can still be stuck.** A beat means that the process runs, not that it makes progress.
- **`auto_merge` is held** until 20 clean merges, per ADR-0001.
- **Workers and Tier 1 need macOS.** On Linux, only the logic, SQLite, Git and GitHub parts are tested.
- **`hstack override-verifier` and most ways to resume are unobserved live.** [Known limits](https://github.com/hugues-vnsgn/hstack/blob/factory-v0.3.0/docs/FACTORY.md#known-limits) lists them.

The [0.2.0 notes](https://github.com/hugues-vnsgn/hstack/releases/tag/factory-v0.2.0) list the older gaps.
