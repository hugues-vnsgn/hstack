# Host notes

Rules that few tasks need. [host.md](../../../adapters/host.md#read-before-you-act) says when to read each section. `<plugin>` is the loaded plugin root, as host.md defines it.

## Codex

**Reading.** Codex cuts the middle out of command output above 10,000 tokens, about 40 KB. Read one file per command, and a longer file in ranges. If you see `truncated output`, read the missing range before you go on.

**Sandbox.** Start Codex with `codex --add-dir <evidence store> --add-dir <worktree root>`, so that it can write there with the sandbox on. Otherwise ask to escalate each command that the sandbox blocks. Known ones are `adb`, `xcrun simctl`, the Gradle wrapper, `swift build`, `swift test`, and `git` index writes in a linked worktree.

- Run commands directly, never through a wrapper script that runs arbitrary arguments.
- Keep the evidence store you resolved. Use `/tmp` instead only when your final message names it.

## Bun helper setup

`watch-pr` needs Bun, and dependencies installed in `<plugin>/skills/hugues-mode/scripts`. Check both before you run it. Its bootstrap can install the dependencies, so do not run it without the owner's permission to install.

1. In a session that can write to that folder, offer this setup once for each newly installed copy. Show it with `<plugin>` expanded to the absolute path:

   ```sh
   cd "<plugin>/skills/hugues-mode/scripts" && bun install --frozen-lockfile && bun "<plugin>/skills/hugues-mode/scripts/watch-pr/watch-pr" --help
   ```

2. Run it only when the owner approves an install for that copy.
3. Check that it exits 0, and that `node_modules/commander/package.json` and `node_modules/.hugues-mode-tools-install-key` exist.
4. Run later `watch-pr` calls from the project's directory.

If the dependencies or the key are missing and you cannot write there or may not install, hold the step. Report the expanded command, its folder and the approval it needs. Do not retry the helper or skip the step silently. If Bun itself is missing, report that as a separate gap.

## Playbook rereads

Every loop tick rereads its playbook, because a long run drifts from it.

- Read the file at its absolute path under `<plugin>` with your file-read tool. Older text that says `git show origin/main:skills/...` means this read. A plan that you write names the absolute path.
- Read files that belong to the project's trunk with the project's Git, as before.
- When the run starts, record the `version` in `<plugin>/.claude-plugin/plugin.json`. If it changed or `<plugin>` is gone, stop and settle it with the operator. In Antigravity and Cursor the install path has no version, so an update there replaces files under a live run.
- Never move a live run to another copy.

## Project skill paths

Where a skill names a `.cursor/skills` path in the project, use the folder that the project already uses for skills. If it has none, use `.claude/skills` on Claude Code and `.agents/skills` on Codex.

- Find the project root from the project's instructions and layout.
- Keep categories and the user's edits. An update changes the skill where it is and never moves it.
- This covers automate-me's search for modes and its output, create-verification-skill's `verify-<app>/SKILL.md` and `features/` files, and maintain-verification-skill's search.
- Keep the feature map beside its skill. Keep the rules on maintaining the whole map and on what may be edited.
- Keep the gates for several candidates and for a missing target.
- A personal or global location needs the user's explicit scope. Use only one that the host supports and the user authorized.

## Scoped history

- Read only the transcripts supplied for the active workspace, never another project's history.
- Installing hStack grants none of these: reading personal transcripts, writing a personal mode, creating a bot or webhook, sending data, asking for credentials, exposing a server, or setting up Tailscale. Do each only when the user's current request covers it, and keep the skill's own confirmations.
- Recall keeps its shortcut for a state capsule. For its handoff from habits to a skill, read automate-me's SKILL.md in full.
- A digest is not a transcript. It does not prove an audit for show-me-your-work, and it is not the repeated evidence that automate-me needs.

## Publication

**Authoring a skill.** `create-skill` means the writing-for-agents skill plus the package checks. If writing-for-agents is missing, report that gap and never say that you ran it. The bundled unslop skill is the standard for prose.

**Review bots.** "Bugbot" means any of these that the user installed: Claude Code Review, the Claude GitHub Action review, Codex review (`chatgpt-codex-connector`) or Cursor Bugbot. Both Claude bots use the Claude GitHub App. Setup installs none of them. [Bugbot triage](bugbot-triage.md) applies to all their comments unchanged.

Without a review bot, write the plan box as `Bugbot triage done. Not applicable. Reason no review bot.` and leave it unticked. Report it as not applicable.

**Publishing on hold, or no remote or forge.** Save the PR title and the PR body locally, in separate files. Check them against the Opening a PR playbook for format, section order, Scope and verification. Report the paths and hold. Skip only the writes to the forge. A draft gives no permission to publish.
