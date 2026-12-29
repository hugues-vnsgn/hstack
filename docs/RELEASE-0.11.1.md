# hStack 0.11.1

## What's new

Four fixes to the step that merges a pull request. Python 0.3.1 and hStack 0.11.0 have all four
faults. The skills are the same as in 0.11.0.

- **Only into the branch that was checked.** If somebody changes the base branch of the pull
  request on GitHub, `hstack merge` refuses. Set the base branch back and run it again. If the
  request was already merged into the other branch, the run ends in `BLOCKED_PR_DRIFTED`.
- **Never the pull request of a fork.** A fork can have a branch with the same name. hStack no
  longer takes its request for the one of the run.
- **`MERGED` means merged.** GitHub can accept a merge and do it later, because of a merge queue
  or because required checks still run. hStack now looks again. If the request is still open after
  about 5 seconds, `hstack merge` exits with 1, the run stays in `PR_OPENED`, and
  `hstack resume <run_id>` records the end later.
- **Only in the right repository.** If `origin` in your checkout names another repository than the
  pull request is in, `hstack merge` refuses. A repository that was renamed on GitHub works once
  `origin` has the new name.

The [factory guide](https://github.com/hugues-vnsgn/hstack/blob/v0.11.1/docs/FACTORY.md) lists
each new message and what to do.

## Who should update

Everybody who uses `hstack merge`. A script that calls it should know that exit code 1 can now
mean "accepted, but not merged yet".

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

## What was checked

- **On the real GitHub,** on 2026-12-29 with a build from before the release, in a private test
  repository. A run went from its spec to an open pull request. With another base branch,
  `hstack merge` and `hstack resume` refused, and both worked after the base was set back. After
  the repository was renamed, `hstack merge` refused until `origin` had the new name, and then
  merged.
- **With stand-ins** for GitHub and the workers: 120 whole-run tests, 16 of them new. The worker who wrote
  the new ones had only the rules and not the code.
- **0.11.0 on a real project,** on 2026-12-29: a change to a Rust server with PostgreSQL went from
  its spec to the merge in 48 minutes, with a hidden test set and no fix round.

## Known gaps

- **No workers on Linux or Windows yet.** There is no ready program for them or for an Intel Mac. A build from source on an Intel Mac is unobserved.
- **macOS 11 to 26:** the program is built for them, but no live run has used one. Live runs were on macOS 27 only. The 0.11.0 scenario tests also pass on macOS 15 and 26 at GitHub.
- **Not seen live:** a real merge queue, a pull request of a real fork, a fix round, a real usage
  limit, `hstack override-verifier`, and a repo with Gradle. Tests with stand-ins cover most of
  this.
- **Skills:** an omp terminal that you opened and named yourself, a lead in Codex or omp, and Windows remain unobserved. On 2026-12-29, a new Claude Code session and a new Antigravity session ran a skill of an installed 0.11.0. The gaps in the [0.10.0 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.10.0/docs/RELEASE-0.10.0.md#known-gaps) carry over.

[Known limits](https://github.com/hugues-vnsgn/hstack/blob/v0.11.1/docs/FACTORY.md#known-limits)
in the guide lists the older ones.
