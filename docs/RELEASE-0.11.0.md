# hStack 0.11.0

## What's new

From 0.11.0 on, the skills and the factory have one version and come in one release.

### Factory

The factory is a new program, written in Rust. It does the work of the Python factory
0.3.1, with the same commands, flags, home folder, repo configs and ledger (#381, #382).

- **One file, no Python.** You download `hstack` for a Mac with Apple silicon. You no
  longer need Python or `uv`.
- **Nothing to convert.** Your ledger stays at version 4. The new program shows the runs
  that 0.3.1 recorded, and 0.3.1 can read what the new program writes.
- **The Python factory ends at 0.3.1.** Its source gets no more changes and will be deleted.
  The tag `factory-v0.3.1` stays.

### Skills

The bundle still has 67 skills, 66 of them user-only, the same playbooks and two agents.

- **You can watch an omp worker in Orca (#380).** In an Orca pane, a model written
  `<provider>/<id>`, such as a DeepSeek model, now runs in omp itself, in its own terminal.
  You can type to it, and the lead can give it a second task. Before, you saw the log of
  `worker.py`. Outside Orca nothing changes.
- **It asks before other commands (#380).** The lead allows the commands that the job
  needs. omp asks on its screen before any other command, and a session stops at $1.
- **`/hugues-help` links the install steps of every host (#373)** and of the factory.
- **Factory run holds when `hstack` is missing,** and gives you the install steps.

## What to change when you update

- **The factory: remove the Python program first.** Both programs are called `hstack` and
  use `~/.local/bin`. If you remove the old one later, `uv` deletes the new one.
- **Nothing** in `~/.hstack` and in `.hstack/models.md`.
- **A skills run that started on 0.10.0.** Finish it on 0.10.0.

## Update the factory

You need a Mac with Apple silicon, `gh` 2.50.0 or later, and the `claude` CLI, `agy` or
both. The program is built for macOS 11 or newer.

1. Let active runs finish or stop. A run in `VERIFIED` or `PR_OPENED` can stay.
2. Close every `hstack status --watch`, and every chat that uses `hstack mcp`.
3. If you have the Python program, remove it:

   ```sh
   uv tool uninstall hstack-factory
   ```

4. Download the new one, check it and unpack it:

   ```sh
   cd "$(mktemp -d)"
   gh release download v0.11.0 --repo hugues-vnsgn/hstack
   shasum -a 256 -c SHA256SUMS
   mkdir -p ~/.local/bin
   tar -xzf hstack-0.11.0-aarch64-apple-darwin.tar.gz -C ~/.local/bin hstack
   ```

5. Run `hstack --version`, `hstack doctor` and `hstack status`. The first one must print
   `hstack 0.11.0`, and the last one must list the same runs as before. If the
   shell does not find `hstack`, add `~/.local/bin` to your `PATH`.

**Do not download it with a browser.** The program has no Apple developer signature and is
not notarized, so macOS may block a copy that a browser saved. macOS does not mark files
from `gh` or `curl` that way.

**To go back,** do steps 1 and 2 again, then:

```sh
rm ~/.local/bin/hstack
uv tool install "git+https://github.com/hugues-vnsgn/hstack@factory-v0.3.1"
```

The [factory guide](https://github.com/hugues-vnsgn/hstack/blob/v0.11.0/docs/FACTORY.md#install)
also says how to build the program from source.

## Update the skills

Pin every host to the tag. A host that follows `main` gets changes that no release has
checked. These commands were observed with `v0.11.0` on 2026-12-29 for Claude Code, Codex and
omp. For Google Antigravity they were observed with 0.10.0.

### Claude Code

```sh
claude plugin marketplace remove hstack
claude plugin marketplace add hugues-vnsgn/hstack#v0.11.0
claude plugin install hstack@hstack
```

The remove also uninstalls the plugin, so run all three. On a new install, skip the
remove. Then restart Claude Code and start a new session.

### Google Antigravity

```sh
agy plugin install https://github.com/hugues-vnsgn/hstack/tree/v0.11.0/plugin
```

It replaces the installed copy. `agy plugin list` must then show `hstack` at 0.11.0 with
`Source: antigravity`. If the source is `claude-code`, run
`agy plugin uninstall hstack` first.

### omp

omp cannot pin a marketplace to a tag, so clone the tag and add the clone:

```sh
git clone --depth 1 --branch v0.11.0 https://github.com/hugues-vnsgn/hstack.git "/absolute/path/to/clone"
omp plugin marketplace add "/absolute/path/to/clone" && omp plugin install hstack@hstack
```

Keep the `&&`. Without the marketplace, omp looks for the npm package `hstack`, which
belongs to someone else. These are the commands for a new install. An update of an
installed copy is unobserved.

### Codex

```sh
codex plugin marketplace remove hstack
codex plugin marketplace add https://github.com/hugues-vnsgn/hstack.git --ref v0.11.0
codex plugin add hstack@hstack
```

On a new install, skip the remove. Keep the `--ref`.

### Cursor

Cursor loads hStack from the Claude Code install. Update Claude Code, then reload the
Cursor window.

## What the new factory does differently

There are 25 known differences from 0.3.1. In most of them, the new program refuses
something odd that Python accepted. The
[full list](https://github.com/hugues-vnsgn/hstack/blob/v0.11.0/tests/parity/differences.md)
has them all. You may notice these:

- **Text.** `--help`, usage errors and the messages about broken TOML have other words. The
  exit codes are the same.
- **A program left over from a killed run.** If hStack cannot stop it, or cannot tell
  whether it still runs, the command refuses and says so. The next command tries again.
  Python went on, so two workers could end up in one folder.
- **`hstack doctor` on Linux** now fails, because no worker can start there. Python passed
  the check.
- **Your own Git settings** no longer reach the Diff Gate. It uses the Git of the repo's
  toolchain, like every other step.
- **Broken numbers.** `NaN`, `Infinity` and a number that is too large, such as `1e400`, make
  a `package.json` or the answer of a worker invalid.
- **An empty path,** such as `--home ""`, is refused. Python took the current folder.

## Validation

### Skills

All runs are from 2026-12-28 on macOS, with Claude Code 2.1.358, Orca 1.4.324, `agy` 1.6.4 and
omp 19.8.15. The plugin files were those of this release, loaded from a folder and not
installed. The task was the one from 0.10.0, a new delete command in a small notes app that
talks to a server. It deletes data, so the rule for risky changes applies, and another
vendor's model did the review. After each run, the finished command was tried by hand against
the server, also with the server down, and it worked. `check_records.py --playbook` passed for
each.

| Host | What ran | What happened |
|---|---|---|
| Claude Code, headless, `auto` mode | The Feature playbook and step 1 of Shipping | 10 steps done and 2 skipped with a reason. Opus 5.6 built it and Gemini 4 Hydrogen passed it. Nothing was refused. $1.95. |
| Claude Code in an Orca pane, `auto` mode | The same task | 8 steps done and 2 skipped with a reason. Opus 5.6 built it, and Gemini 4 Hydrogen passed it in a split. $2.30. |
| omp in an Orca pane, one-shot, DeepSeek V4.1 Flash | The same task | 8 steps done and 1 skipped with a reason. Two Claude build jobs did not count, one for a missing field and one that ended `denied`. Gemini 4 Neon then built it. Opus 5.6 passed it. That job also ended `denied`, after it had tried two commands that it was not allowed to run, but it gave a full answer. $0.11 on the gateway, without the Claude and Gemini jobs. |
| Antigravity in an Orca pane, `auto` mode, Gemini 4 Neon | The same task | 7 steps done and 1 skipped with a reason. A Gemini 4 Neon subagent built it. Two Claude reviews ended `denied`, because the lead had not allowed a command that they needed. The third one passed it. |

None of these runs used an omp worker in its own terminal.

Seen on 2026-12-28 on macOS while #380 was built, with Orca 1.4.324, omp 19.8.15 and DeepSeek
V4.1 Flash: Claude Code 2.1.358 on Opus 5.6 and `agy` 1.6.4 on Gemini 4 Neon each led a bug fix
in an Orca pane. Each opened an omp terminal, gave it two tasks, ran the test and closed it. No
worker cost more than about $0.02. In separate tests, omp asked before a command that was not
allowed, and it stopped at its cost limit.

### Factory

On 2026-12-28 on macOS, with a build from before the release:

- **Two live runs** in a private test repository, with claude 2.1.358, `agy` 1.6.4 and `gh`
  2.106.0. Opus 5.6 built the first and Gemini 4 Neon reviewed it. It took 56 seconds to
  `VERIFIED`, and hStack renewed a `claude` login that had run out. Gemini 4 Neon built the
  second and Opus 5.6 reviewed it. It took 134 seconds and had a hidden test set. Neither
  needed a fix round. Both were published and merged.
- **Refusals.** In the same repository, `hstack merge` refused a commit without a check, one
  with a pending check, one with a red check, and a wrong commit.
- **After a kill.** On 2026-12-29, with a program that the release workflow had built in a
  trial run. `kill -9` stopped hStack once while Opus 5.6 was building and once while
  Gemini 4 Neon was reviewing. Each worker lived on until `hstack resume` stopped it and
  started a new attempt. Both runs reached `VERIFIED`.
- **Compared with 0.3.1.** 920 commands on copies of 60 real runs gave the same output, exit
  code, ledger events and pull request text. They ran without a network and with a stand-in
  for `gh`. Both programs also read 217 recorded answers of `claude` and `agy` alike.
- **Scenarios.** All 104 pass. They compare whole runs with the recorded answers of 0.3.1,
  with stand-ins for the workers and for `gh`.
- **The update.** In a scratch folder: removing 0.3.1, unpacking the new program, and going
  back.

The release workflow builds the program on a Mac at GitHub and runs the 104 scenarios
against that same file before it publishes it.

## Known gaps

### Factory

- **No workers on Linux or Windows yet.** There is no ready program for them or for an Intel
  Mac. A build from source on an Intel Mac is unobserved.
- **macOS 11 to 26:** the program is built for them, but no live run has used one. All live
  runs were on macOS 27. The 104 scenarios also pass on macOS 15 and 26 at GitHub.
- **Not seen live with the new program:** a fix round, a real usage limit,
  `hstack override-verifier`, and a repo with Gradle, Cargo or PostgreSQL. Tests with
  stand-ins cover most of this.

Python 0.3.1 has the next four weak places too. They are not fixed yet:

- **The base branch is not checked again before a merge.** If somebody changes the base of
  the pull request on GitHub, `hstack merge` puts the commit into a branch that it was never
  checked against. Before you merge, compare the base on GitHub with the `base` line of
  `hstack status <run_id>`.
- **A pull request from a fork can be taken for the run's own.** This needs a lost answer of
  GitHub while hStack opens the pull request, and a fork with the same branch name at the
  same commit. After a `hstack resume` that finished a publish, open the `pr` link and check
  that the request comes from your repository.
- **Merge queues are not supported.** On a repository with one, `hstack merge` may only put
  the pull request into the queue, and the run would still say `MERGED`. We read this in the
  help of `gh` and have not run it. Merge such a pull request on GitHub, and then run
  `hstack resume <run_id>`.
- **Changing `origin` while a pull request is open is not safe.** The run looks up its number
  in the repository that `origin` names now. If the other repository has a pull request with
  that number at the same commit, `hstack merge` merges that one. With another commit, the
  run ends in `BLOCKED_PR_DRIFTED` for good. Finish the open pull requests first.

[Known limits](https://github.com/hugues-vnsgn/hstack/blob/v0.11.0/docs/FACTORY.md#known-limits)
in the guide lists the older ones.

### Skills

- **omp terminals:** nobody has tried one that you opened and named yourself, a lead that runs
  in Codex or omp, or Windows.
- **The installed release:** no session has used an installed 0.11.0.
- The gaps in the [0.10.0 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.10.0/docs/RELEASE-0.10.0.md#known-gaps)
  carry over, except that a session has now used an installed 0.10.0.
