# hStack 0.12.0

## What's new

The factory now works by hStack's own playbooks and rules, and the skills have a new one, `/benny`.

### The factory

Up to 0.11.1, no worker saw the rules or the playbooks of hStack.

- **Every worker gets the hStack rules that fit its step.** They come from the skills of the same
  release and are part of the program. hStack picks the language rules from your files: Rust,
  TypeScript, Kotlin, Swift and SQL. The key `skills` in the repo config sets them by hand.
- **The review can name the rule that a change breaks.** You see it in `hstack status`, in the pull
  request and in the brief of the next builder.
- **A bug fix starts with a test that shows the bug.** Put `playbook: bug-fix` in the spec. One
  builder writes only the test, and it must fail on the code as it is. The next builder repairs the
  bug and cannot change that test.
- **A refactoring starts with a test of today's behavior.** Put `playbook: refactoring` in the spec.
  The test must pass before and after the change.
- **A feature can start with a design.** Put `design: true` in the spec. A worker plans the files, the data and
  the tests, hStack checks the plan against your repo, and the builder gets it. Without the key, a
  feature is built at once, as before.
- **`hstack status`, the board and `hstack mcp`** show the playbook, the step and the version of the rules.

The [factory guide](https://github.com/hugues-vnsgn/hstack/blob/v0.12.0/docs/FACTORY.md#playbooks)
describes each step and what to do when one stops.

### The skills

- **`/benny` sorts a bug report.** Paste a report, and it reads your project's source and shows a reply and a
  ticket decision. It writes nothing. It works in Claude Code, Google Antigravity and omp, and needs
  Python 3.11 or newer.
- **`/benny` can also reproduce a reported bug** in the real app and keep the evidence.
- **Slack is optional.** For the link of a Slack message, `/benny` can post the reply in its thread and file a
  GitHub issue, after you say yes. The two switches for that start off.
- **`worker.py` has isolated jobs** for a brief that quotes text from strangers. The model of such a job
  runs without your secrets.
- **The Factory run playbook** names the playbook of each work item.

## Before you update

- **Finish or stop your runs first.** The ledger moves to version 5. `hstack` refuses the move while a
  run is not finished, names the run, and changes nothing. A run that `hstack resume` could still
  continue, such as one in `BLOCKED_BUILDER_QUOTA`, counts as not finished. A run in `VERIFIED` or
  `PR_OPENED` can stay.
- **The way back needs the old ledger.** 0.11.1 and 0.3.1 cannot read version 5. hStack keeps a copy
  of the old ledger beside the new one. Runs from after the update are not in it.
- **Your specs and configs need no change.** A spec without the new keys works as a feature.
- **If your test files have unusual names,** set `test_paths` in `[verification]` before you use
  `bug-fix` or `refactoring`.

## Update

Download the new program, check it, and unpack it over the old one:

```sh
cd "$(mktemp -d)"
gh release download v0.12.0 --repo hugues-vnsgn/hstack
shasum -a 256 -c SHA256SUMS
mkdir -p ~/.local/bin
tar -xzf hstack-0.12.0-aarch64-apple-darwin.tar.gz -C ~/.local/bin hstack
hstack --version
```

The last command must print `hstack 0.12.0`. Do not download the program with a browser, because macOS may block a copy that a browser saved.

For the skills, use the commands in [Get hStack](https://github.com/hugues-vnsgn/hstack/blob/v0.12.0/README.md#get-hstack). For omp, remove the old marketplace, add the new clone, and run `omp plugin install hstack@hstack --force`.

## What it costs

Measured on 2026-12-29 on one small Rust project, against 0.11.1. `claude` built and reviewed. The project
has eight work items: five features, two bug fixes and one refactoring. The features ran twice on 0.12.0, with and without a
design. Every run passed without a fix round, on both versions.

| Kind of run | Items | Cost against 0.11.1 | Time against 0.11.1 |
|---|---|---|---|
| Feature, the default | 5 features | 1.11 times | 1.13 times |
| Feature with `design: true` | the same 5 | 1.46 times | 1.55 times |
| Bug fix and refactoring | the other 3 | 1.54 times | 1.81 times |

The design saved no fix round in this test, so it is a choice and not the default.

**What the rules buy.** Ten prepared changes went to the reviewers of both versions. Five had one
planted fault each, such as a job that charges a customer twice when it runs twice.

| Reviewer | Faults stopped by 0.11.1 | Faults stopped by 0.12.0 | Good changes stopped by 0.12.0 |
|---|---|---|---|
| `claude` | 3 of 5 | 5 of 5 | 0 of 5 |
| `agy` | 4 of 5 | 5 of 5 | 1 of 5, for a rounding that one can argue about |

These are small samples. They show a direction and no exact rate.

## What was checked

- **Live, on the real GitHub,** on 2026-12-29 with a build from before the release, in a private test
  repository: a feature with a design, a bug fix and a refactoring went from the spec to the merge.
  `agy` built two and `claude` built one, and the other vendor reviewed each.
- **The upgrade of a real ledger** with ten finished runs, from version 4 to 5: every stored value stayed the
  same, and 0.11.1 refused the new ledger with a message.
- **`/benny`:** three models matched the expected answer on six sample reports, twice each, before the last fixes. After them,
  Claude Code triaged one sample report from a file, on 2026-12-29.
- **With stand-ins** for GitHub and the workers: 155 whole-run tests, 35 of them new, with a
  `kill -9` in each new step.

## Known gaps

- **No workers on Linux or Windows yet.** There is no ready program for them or for an Intel Mac.
- **Not seen live:** a fix round, a refused design, a test step that was refused, a stop at a real usage limit in a new step,
  a large project, and any language but Rust and JavaScript. Tests with stand-ins cover most of this.
- **A red check of any kind counts as the proof of a bug,** also a red lint. Only the review sees
  whether the test failed for the right reason.
- **macOS 11 to 26:** the program is built for them, but live runs were on macOS 27 only.
- **`/benny`:** No real Slack workspace and no real ticket have been tried, so keep both switches off until you have
  tried it in a private test channel. It does not read a GitHub issue by itself: save the issue as text or paste it.
  No host has run the newest pages on how to reproduce a bug. Linux and Windows are not tried.
- **Skills:** the gaps in the
  [0.11.1 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.11.1/docs/RELEASE-0.11.1.md#known-gaps) carry over.

[Known limits](https://github.com/hugues-vnsgn/hstack/blob/v0.12.0/docs/FACTORY.md#known-limits)
in the guide lists the older ones.
