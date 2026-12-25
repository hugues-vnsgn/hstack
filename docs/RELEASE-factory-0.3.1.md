# hStack AI Software Factory `v0.3.1`

Release `factory-v0.3.1` (`hstack-factory` version `0.3.1`) fixes three faults. A builder that hits a usage limit keeps its work. `hstack merge` refuses a cancelled check. A worker can no longer leave a command that hStack runs later. The first two were known gaps of `0.3.0`.

**Update if you run `0.3.0`.** The third fault is a security fix. The ledger and the repo config stay as they are, but `hstack merge` now needs `gh` 2.50.0 or later.

Observed means that it ran on the maintainer's Mac on the date given. Unobserved means that only tests cover it. [docs/FACTORY.md](https://github.com/hugues-vnsgn/hstack/blob/factory-v0.3.1/docs/FACTORY.md) has the details of each point.

## A stopped builder keeps its work

([#367](https://github.com/hugues-vnsgn/hstack/pull/367), closes [#346](https://github.com/hugues-vnsgn/hstack/issues/346))

- **What changed.** When a usage limit, a blocked turn or a refused `claude` login stops a builder, hStack saves its edits. The next builder of that round starts with them. Its brief lists the files and says that they may be unfinished. Before, that builder started from a clean checkout.
- **What you see.** `hstack status <run_id>` has an `unfinished` line. It says how many files were saved or came back, or why not.
- **Look for secrets.** Edits that came back are part of the change. `hstack publish` pushes them like any other edit, and only the review looks for a secret in them. The saved copy itself is a commit in the mirror under `~/.hstack/mirrors/`. hStack never pushes that commit, but it stays on your disk after the run.
- **What is not saved.** A crash of hStack itself, a timeout and a used-up budget save nothing.

Observed on 2026-12-25 with a live Claude builder and reviewer in a small test repo. A stand-in took back four of the first builder's seven files and reported a usage limit. After `hstack resume`, the other three came back, the second builder wrote the missing four, and the run reached `VERIFIED`. Unobserved: a real usage limit, and a login that is refused during the work.

## A cancelled check stops the merge

([#366](https://github.com/hugues-vnsgn/hstack/pull/366), closes [#358](https://github.com/hugues-vnsgn/hstack/issues/358))

- **What changed.** `hstack merge` goes on only if each check passed, was skipped or is neutral. A cancelled, failed or pending check refuses the merge, and so does a pull request without any check. The error names the checks, and the run stays `PR_OPENED`.
- **What to do.** Run that check again on GitHub, wait until it passes, and run the same `hstack merge` again.

Observed on 2026-12-25 by calling the check on three pull requests of this repository. It accepted two with green checks and refused one whose checks were pending. Unobserved: a whole `hstack merge` with this version, and its refusal of a cancelled check on a live pull request.

## Workers stay out of Git folders

([#368](https://github.com/hugues-vnsgn/hstack/pull/368), closes [#365](https://github.com/hugues-vnsgn/hstack/issues/365))

- **The fault.** hStack runs Git in the worker's clone after the worker is done, outside the sandbox. A worker could write a Git filter into the clone's `.git`, and hStack then ran that command with your rights. No live worker did this. The builders have no shell, and the file tools of both CLIs refused a write to `.git/config` in our test, but the sandbox let it through.
- **What changed.** The sandbox refuses each worker a write to any `.git`, a move of its clone, and a copy of a whole folder in one system call. A resume or a retry deletes the old clone and makes a new one, so nothing that a worker left in its `.git` is used.
- **The cost.** The new clone took 0.4 to 2.3 seconds longer than the old reset, measured on four repositories.

Observed on 2026-12-25 on macOS, with claude 2.1.357 and `agy` 1.6.4. Live builders edited and created files as usual, and live reviewers gave a verdict. In 186 attack cases, a planted command ran only in the 6 controls that plant it from outside the sandbox. A rename that changes only the case of a name still passes, and did no harm.

## Upgrade notes

- **Coming from `0.3.0`,** let active runs finish or stop, then install. The ledger stays at version 4, and you can go back to `0.3.0` the same way.
- **Coming from `0.2.0`,** read the [upgrade notes of `0.3.0`](https://github.com/hugues-vnsgn/hstack/releases/tag/factory-v0.3.0) first, because that release moves the ledger.
- **Check `gh --version`.** `hstack doctor` does not check it.
- **A run that `0.3.0` stopped** has no saved edits. When you resume it, its builder starts from a clean checkout as before.

## Verification summary

Observed on the release branch on 2026-12-25, on macOS:

- `./scripts/check-all.sh` passed, with 3,685 tests. Among them are the hidden tests of #346 and #358, which are now part of the repository ([#369](https://github.com/hugues-vnsgn/hstack/pull/369)).
- `python3 scripts/release_check.py --tags-from-git -- factory 0.3.1` exited 0.

## Known gaps

- **A deleted mirror can block a resume.** The new mirror holds only the local branches of your checkout. If the commit that the round started from is not on one of them, `hstack resume` fails and the run stays blocked.
- **A live worker can still be stuck.** A beat means that the process runs, not that it makes progress.
- **`auto_merge` is held** until 20 clean merges, per ADR-0001.
- **Workers and Tier 1 need macOS.** On Linux, only the logic, SQLite, Git and GitHub parts are tested.
- **`hstack override-verifier` and most ways to resume are unobserved live.** [Known limits](https://github.com/hugues-vnsgn/hstack/blob/factory-v0.3.1/docs/FACTORY.md#known-limits) lists them.

The [0.3.0 notes](https://github.com/hugues-vnsgn/hstack/releases/tag/factory-v0.3.0) list the older gaps.
