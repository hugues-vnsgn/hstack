# Updates from pstack

hStack's skills started as a copy of [pstack](https://github.com/cursor/plugins/tree/main/pstack). The owner chooses what comes over from each new version. This page says how to check and keeps every choice.

**Last checked:** 2026-12-27, pstack 0.15.51, commit `aa9d1dfe`. Nothing newer in `cursor/plugins` up to `3f7f415a`.

## Check for updates

Do this when the owner says "check pstack", and before each release.

1. Get pstack, and list what is new since the commit above:

   ```sh
   up="$(mktemp -d)/plugins"
   git clone -q --filter=blob:none --single-branch https://github.com/cursor/plugins.git "$up"
   git -C "$up" log --reverse --format='%h %cs %s' aa9d1dfe..HEAD -- pstack
   ```

2. Read the diffs. Give the owner a table with one row per feature, never one per file: what changed, whether it helps hStack, and your advice. Leave out what this page already settles, but say so when a change builds on something skipped.
3. Wait for the owner's choice on each row:
   - **Take:** add it as pstack wrote it, under the rules below.
   - **My way:** add it with the owner's changes, or write our own version of the idea.
   - **Skip:** leave it out.
4. `skills/` and `agents/` in pstack go to `plugin/skills/` and `plugin/agents/`. For each file, apply the rules' new names first:
   - **Changed:** run `git merge-file <ours> <old> <new>` with pstack's old and new versions. It keeps hStack's own edits. Show the owner both sides of each conflict.
   - **Added:** copy it, then apply the other rules.
   - **Removed:** show the owner what hStack would lose before you delete it.
5. Test it. With the owner's go-ahead, open a PR that also updates the commit above, in both places, and adds a row per choice below.

## Rules for everything that comes over

- `hugues` replaces the author's handle in every name and text. The setup skill is `setup-hstack`, and the agent `comment-sicko` is `hugues-comment-sicko`.
- An agent has a second copy in `plugin/antigravity-agents/`. Change both.
- Every skill is user-only, except `setup-hstack`.
- Every skill except a principle links to the [host contract](plugin/adapters/host.md).
- Models come from hStack's roles, never from pstack's defaults.
- `plugin/UPSTREAM-LICENSE` stays as long as any pstack text ships.

## Where benny's files went

Paths on the left start at `automations/benny/`, those on the right at `plugin/skills/benny/`. The text on the right is rewritten, so read an upstream change and carry the rule over by hand.

| pstack | hStack |
|---|---|
| `skills/triage-issue-reports/SKILL.md`, sections 2 to 5 | `references/triage.md` |
| The same file, sections 1 and 6 to 10 | `scripts/benny.py` writes the reply. `scripts/benny_post.py` posts it and files the ticket, through `benny_slack.py` and `benny_tracker.py`. `scripts/benny_github.py` reads a GitHub issue, which pstack's benny cannot, and posts the reply there. A follow-up and the attachments are left out for now. |
| `skills/triage-issue-reports/references/routing.example.md` | `references/routing.example.toml` |
| `skills/setup-benny/SKILL.md`, `FOR_AGENTS.md` | `references/setup.md` |
| `templates/configuration.example.yaml` | `references/config.example.toml` and `references/machine.example.toml`, with only the keys that the script reads |
| `skills/reproduce-and-fix-issues/SKILL.md` | `references/reproduce.md` |
| `skills/reproduce-and-fix-issues/references/verify-existing-fix.md` and `control-adapter.md` | The same names in `references/` |
| `skills/reproduce-and-fix-issues/references/feature-map.example.md` | `plugin/skills/create-verification-skill/`, whose skill keeps a feature map |
| `templates/*-automation-prompt.md`, `README.md` | Left out, because Cursor starts nothing here |

## Choices

| pstack | Feature | Choice | Why |
|---|---|---|---|
| 0.15.51 | `no-prose` skill, stricter eval playbook, `reframe` example | Take | Came over with the whole update on 2026-12-11. |
| 0.15.49 | Lean 4 proofs in `statechart` | Take | Same. |
| 0.15.50 | Shorter text in `statechart` | Take | Same. |
| Any | Test folder of `statechart` (`scripts/test/`) | My way | Left out, with its `test` script and `fast-check`: every user would install 443 files that hStack never runs. |
| Any | In `statechart`, the removal of an empty output folder before the rename on Windows, and the retries when it deletes its folders (`statechart.ts`, `janitor.ts`, `kill.ts`) | My way | On Windows, an empty `--out` folder ended in `EPERM`, and a killed run left its temporary folder behind (#164). |
| Any | Marks in the Playbooks section of `hugues-mode`, and the `check_records.py` lines in its `opening-a-pr`, `shipping` and `autopilot-full` playbooks | My way | One fixed format for done and skipped steps, so that `check_records.py` can refuse a step without evidence, and a merge that no passing verdict covers. |
| Any | In `hugues-mode`, the read-only audit in the line that routes to `figure-it-out`, and "of your diff" in the `no-comments` trigger | My way | An audit of screens against a checklist took the Investigation playbook, whose steps explain code, and one worker loaded `no-comments` for a "UI review". |
| Any | The lines on [Before review](plugin/skills/hugues-mode/worker.md#before-review) in its `feature`, `bug-fix`, `shipping` and `autopilot-full` playbooks and in `interrogate`, which now also reports gaps. The one in `bug-fix` replaces its sentence on unit tests. | My way | Bugs passed the tests and a review, because nobody had opened the app, or because the fake left out something that the real service does. |
| Any | The lines on a risky change in its `shipping` and `autopilot-full` playbooks | My way | A reviewer from the builder's vendor passed a bug that one from another vendor found. The check moves to another vendor's model, with no extra round. |
| Any | The names of Cursor's own tools and folders in `how`, `recall`, `automate-me`, and in `hugues-mode` its Babysit line and its `authoring-a-skill` playbook | My way | On another host, each named something that is not there. Names left as pstack wrote them are translated in the [host contract](plugin/adapters/tools.md) and the [host notes](plugin/skills/hugues-mode/references/host-notes.md), so translate a new one there first. |
| Any | The [One review](plugin/skills/hugues-mode/playbooks/opening-a-pr.md#one-review) section in its `opening-a-pr` playbook, the lines on it in `shipping`, the small change with one writer in `bug-fix` and `feature`, and the lines on one review and on waiting in `hugues-mode`. One review replaces `interrogate` in the last step of `bug-fix`. | My way | In a comparison, one small mobile fix cost eight times as much as plain Claude, with three reviewers and four writers. A web fix got no reviewer and lost a behavior. |
| Any | The exception to the live lane, and what counts as wording-only, in its `autopilot-full` playbook | My way | A PR that only touches docs has nothing to run live, so it never got a clean verdict. A rephrased instruction changes what an agent does, so it still gets a verifier. |
| Any | `is_background: true` in the header of its `hugues-agent` | My way | Left out. hStack had carried it over as `background: true`, and with that Claude Code ignores `run_in_background: false`, so a one-shot run could not wait for the worker. Every call says which one it wants. |
| Any | In `hugues-mode`, the line on reproducing a bug or proving a change, which replaces "Shipping UI / IDE / CLI", and the sentence on a step that names another agent type | My way | The mode must work for any language and stack. A service, library or job had no rule for how to prove a change. |
| Any | The check of the host at the start of `make-bot-ui`, and the last sentence of its description | My way | Only a host with webhook routines can finish the steps. On the others, an agent could build a page whose buttons wake nothing. |
| Any | In `hugues-mode`, the lines on what goes ahead without asking and what always pauses under Autonomy, and in its `worker.md` the line on when to stop | My way | The [host contract](plugin/adapters/host.md#what-this-page-can-change) lists what the user decides. pstack let team chat and ticket updates go out unasked, and its worker did not stop for an install, credentials, a system setting, a push, a PR, a merge or a release. |
| Any | In its `worker.md`, the line on when to hold or block | My way | It ruled out a hold for a missing permission, tool or skill, which the [host contract](plugin/adapters/host.md#skip-a-step) asks for. |
| Any | Cursor automations (`automations/benny/`) | My way | They only work in Cursor, and only prompt text held their safety rules. The `benny` skill does the job on Claude Code, Antigravity and omp: a script starts a model that can only read, and writes the reply itself. So far the user starts each triage by hand and says yes to each reply before it goes to a GitHub issue or to Slack, and reproducing a bug writes no fix. [Where benny's files went](#where-bennys-files-went) maps the files. |
| Any | README, guide, harness pages, manifests and logo | Skip | hStack has its own README, manifests, host pages and help skill. |
| Any | `worktree-audit.sh` | Skip | The worktree cleanup playbook has hStack's own checks. |
