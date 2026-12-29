# hStack 0.11.1

## What's new

These four fixes change how the factory finds and merges the pull request of a run.

- **The base branch is checked.** `hstack merge` refuses an open pull request whose base branch is not the run's base branch. It names both branches, says to set the base back on GitHub or close the pull request, and calls neither `gh pr checks` nor `gh pr merge`. The run stays `PR_OPENED`, so you can set the base back. `hstack resume` refuses with the same words and leaves the run where it is. A pull request already merged into another base ends the run in `BLOCKED_PR_DRIFTED`, and the blocker names both branches. A closed pull request still ends in `ABORTED`. A changed head commit is checked first, as before.
- **A fork's pull request is not the run's pull request.** `gh pr list` now ignores requests whose `isCrossRepository` is true. If a lost `gh pr create` left only a fork's request, `hstack resume` opens the run's own request. If a fork's request and the run's own request both exist, `hstack resume` adopts the run's own request. If the recorded open request turns out to be from a fork, `hstack merge` and `hstack resume` refuse and leave the run in `PR_OPENED`.
- **`MERGED` means GitHub merged the pull request.** After `gh pr merge` succeeds, hStack reads the pull request view again, up to 5 times with a second between reads, until the request is no longer open. If it is still open, for example in a merge queue or while a required check runs, the run stays `PR_OPENED`, no action remains pending, and an event records the result. `hstack merge` exits 1 and says GitHub has not merged it yet; `hstack resume <run_id>` records the end later. If the read fails or is stopped, the merge stays pending and `hstack resume <run_id>` finds out how it ended. hStack never writes `MERGED` without a view that says `MERGED`, and never calls `gh pr merge` twice in one command.
- **A renamed repository works, and another repository is refused.** `gh pr view` now uses the pull request address that the run recorded, without `--repo` or a bare number. GitHub forwards the address of a renamed repository, and the update works when `origin` also names the new repository. If the view names a different repository than `origin` does now, `hstack merge` and `hstack resume` refuse, name both repositories, tell you to set `origin` back, and leave the run unchanged. The case of the letters does not count. An answer with a missing or empty `baseRefName`, or a non-boolean `isCrossRepository`, is refused like an invalid state.

## Who should update

Everybody who runs `hstack merge` should update. The skills are the same as in 0.11.0, so a host that already has 0.11.0 skills does not need a skill update. Update both to `v0.11.1` so their versions match.

## Update the factory

If the Python factory is installed, run `uv tool uninstall hstack-factory` first. Then download the new program, check it, and unpack it over the old one:

```sh
cd "$(mktemp -d)"
gh release download v0.11.1 --repo hugues-vnsgn/hstack
shasum -a 256 -c SHA256SUMS
mkdir -p ~/.local/bin
tar -xzf hstack-0.11.1-aarch64-apple-darwin.tar.gz -C ~/.local/bin hstack
hstack --version
```

The last command must print `hstack 0.11.1`. Do not download the program with a browser. It has no Apple developer signature and is not notarized, so macOS may block a copy that a browser saved. macOS does not mark files from `gh` or `curl` that way.

To go back to Python 0.3.1, remove `~/.local/bin/hstack` and run:

```sh
uv tool install "git+https://github.com/hugues-vnsgn/hstack@factory-v0.3.1"
```

The Python source stays at the tag `factory-v0.3.1`.

## Update the skills

The skill files are the same as in 0.11.0. To update every host to `v0.11.1`, use the install and update commands in [Get hStack](https://github.com/hugues-vnsgn/hstack/blob/v0.11.1/README.md#get-hstack) with `v0.11.1` instead of `v0.11.0`. For omp, remove the old marketplace, add the new clone, and run `omp plugin install hstack@hstack --force`; the README has the commands.

## Validation

The 0.11.1 scenario tests use a stand-in for `gh` and GitHub. A real merge queue was never tried; only a stand-in was used.

TODO(lead): live runs

## Known gaps

- **No workers on Linux or Windows yet.** There is no ready program for them or for an Intel Mac. A build from source on an Intel Mac is unobserved.
- **macOS 11 to 26:** the program is built for them, but no live run has used one. Live runs were on macOS 27 only. The 0.11.0 scenario tests also pass on macOS 15 and 26 at GitHub.
- **Not seen live with the new program:** a fix round, a real usage limit, `hstack override-verifier`, and a repo with Gradle, Cargo or PostgreSQL. Tests with stand-ins cover most of this.
- **Skills:** an omp terminal that you opened and named yourself, a lead in Codex or omp, and Windows remain unobserved. On 2026-12-29, a new Claude Code session and a new Antigravity session ran a skill of an installed 0.11.0. The gaps in the [0.10.0 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.10.0/docs/RELEASE-0.10.0.md#known-gaps) carry over.

[Known limits](https://github.com/hugues-vnsgn/hstack/blob/v0.11.1/docs/FACTORY.md#known-limits)
in the guide lists the older ones.
