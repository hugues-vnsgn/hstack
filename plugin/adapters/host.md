# Host contract

hStack's skills use Cursor's tool names. This page maps them to your host.

Read this page once per session, and again after compaction. "Read the host contract" in a skill means that read. Then read each page that fits:

| You run in | Read |
|---|---|
| Claude Code | No host page |
| Cursor | [cursor.md](hosts/cursor.md), before any other tool call |
| Google Antigravity | [antigravity.md](hosts/antigravity.md), before any other tool call |
| Codex | [codex.md](hosts/codex.md), before any other command |
| Orca pane | Your section of [orca.md](hosts/orca.md), before your first dispatch |
| Orca bot chat | Your section of [orca.md](hosts/orca.md), before any other tool call |

## What this page can change

- The skill keeps its phases, gates, panel sizes, fallbacks and stop rules. This page only translates tools and limits you.
- Nothing here grants permission. The user decides on installs, credentials, system settings, sends outside the run, pushes, PRs, merges and releases. Other reversible work in the task follows the mode's [Autonomy](../skills/hugues-mode/SKILL.md#autonomy).
- Do not scan user settings.
- Follow the project's own PR policy.

## Mobile applicability

Load mobile guidance only for an explicitly selected mobile task: Swift/iOS, Kotlin/Android, KMP or CMP. Then read [mobile workflows](../skills/hugues-mode/references/mobile-workflows.md) in full before you choose a route or start a phase. Its authority, routing, regression, arena, target-proof and verification-skill requirements are mandatory.

## Reach a skill

**A bundled skill, except `setup-hstack`:** `/<name>` and "the **<name>** skill" mean: read `<plugin>/skills/<name>/SKILL.md` ([`<plugin>`](#plugin-root-and-bundled-scripts)) in full with your file-read tool.

- Only `setup-hstack` can be invoked by a model. The user can type the others.
- On Claude Code, never call the Skill tool for the others. If the host refuses one, still read its file. The user turns them off by disabling the plugin.

**`setup-hstack` and every skill from elsewhere** go only through the host's native mechanism. Codex has no Skill tool: select the enabled entry in its catalog and read the complete SKILL.md.

- If the skill is unavailable, disabled, denied or unknown, hold the step that needs it. Never read the file instead, even when a skill tells you to.
- If only the user can start a skill, give the exact command and wait.
- A printed command or a file proves neither that a skill ran nor that you may use it.

For both kinds:

- A fresh worker reaches each skill itself. Its parent's word is not enough.
- Read a reference only when the phase needs it. Never follow links recursively or load linked skills early.
- Resolve a relative path from the file that names it, and `playbooks/…` from the mode's folder, never from the project's directory.
- When figure-it-out needs a principle, use the loaded mode or read that principle's SKILL.md. Never restart task routing.

## Plugin root and bundled scripts

`<plugin>` is the folder that holds `skills/` in the absolute path of the hStack SKILL.md you loaded. Claude Code shows that path as the skill's base directory, Codex in its skills list.

- Keep `<plugin>` for the whole run, even when it is a maintainer's checkout. Never swap in a newer or cached copy.
- A worker works out `<plugin>` from the mode path in its brief.

## Tools

Native: the host has it. Substitute: use what the list names. Skip: write the [skip line](#skip-a-step). The Codex and Antigravity answers come from the rules, not an observed run, except Antigravity's tool names. If your session's tools differ, the session wins.

| Skill text says | Claude Code | Codex | Antigravity |
|---|---|---|---|
| `AskQuestion` | Native: `AskUserQuestion` | Native | Native: `ask_question` |
| Todo list | Substitute | Substitute | Substitute |
| Files, search, Git | Native, else `rg`, `grep` or `find` | Native | Native: [other names](hosts/antigravity.md#tool-names) |
| Built-in PR tool | Substitute | Substitute | Substitute |
| "Control skill", `cursor-team-kit` | Substitute | Substitute | Substitute |
| `/loop` | Native | Substitute | Substitute |
| Bugbot | Substitute | Substitute | Substitute |
| Cloud agent | Substitute | Substitute | Substitute |
| Cursor Automations | Skip | Skip | Skip |

- **`AskQuestion`:** with no question tool, as in Claude Code's `-p` mode, write the question in your report and hold the step.
- **Todo list:** the substitute is `checklist.md` in the [evidence store](#evidence-store). A run that uses workers or ends in a PR keeps it even where the list is native. Name it in your reply.
- **PR tool:** run the step's forge command, such as `gh pr create`. Write no skip line.
- **Control skill:** `control-cli` for a CLI or TUI, `control-ui` for a browser, Electron or web UI. On iOS or Android, invoke the repo's simulator-driving skill, such as `test-ios` or `test-android`, else use XCTest or UiAutomator through the [native helper](../skills/hugues-mode/references/native-execution.md).
- **`/loop`** runs in this local session. The substitute is to wait in it. Never use a cloud schedule for work that needs local devices. On Codex and Antigravity, scheduling between turns stays a gap.
- **Bugbot** means any installed review bot, per [Publication](../skills/hugues-mode/references/host-notes.md#publication).
- **Cloud agent:** use a local worktree worker, for a verifier too. Skip only a step that needs the cloud agent itself.
- **Cursor Automations** covers routines, `update_state` calls, `api2.cursor.sh/automations` webhooks, routine wakes and `SendToUser` secret requests.
- **Anything else missing,** such as a driver or forge API: [hold](#skip-a-step) the operation. Never run a race's arms one after another.

## Skip a step

**Skip** is for what this host never has. Write one line, with no bullet or bold: `Skipped in <host>: <step>. <reason>.`

- Keep the playbook's text. Do not ask the user to choose, offer an alternative or retry.
- Hold a step that needs the skipped output, and name the placeholder. Continue the others.
- A skip line never checks a gate. A skipped mandatory gate holds the result.

**Hold** is for what is missing now: a permission, capability, readable file, script, tool, answer or skill. Leave the step undone, continue independent work and report what is missing. Its gate stays unchecked.

## Evidence store

A skill's "agent store" is this folder. Use the one the operator named or the program already recorded, else `~/hstack-evidence/<date>-<task>/`.

- Resolve it once to an absolute path. Put it in briefs, helpers and pickup notes. On resume, keep it ([Codex exception](hosts/codex.md)).

## Read before you act

Read the whole file, again after compaction if still needed, and only when its row applies.

| Before you | Read |
|---|---|
| Start a worker, work as one, pick a role's model or run setup-hstack | [workers.md](workers.md) |
| Run a bundled script, such as `watch-pr`, `log.sh` or `check_records.py` | [Bundled scripts](paths.md#bundled-scripts) |
| Write a checklist, a verdict, a plan, a log or other state | [Records](paths.md#records) |
| Touch `.swift` | [Swift](../skills/swift-best-practices/SKILL.md) |
| Touch `.kt` or `.kts` | [Kotlin](../skills/kotlin-best-practices/SKILL.md) |
| Touch `.ts` or `.tsx` | [TypeScript](../skills/typescript-best-practices/SKILL.md), then [type system discipline](../skills/principle-type-system-discipline/SKILL.md) |
| Touch `.rs` or `Cargo.toml` | [Rust](../skills/rust-best-practices/SKILL.md) |
| Touch SQL, a migration, a schema file, an ORM model or an app query, or design a table, column, index or constraint | [SQL](../skills/sql-best-practices/SKILL.md) |
| Run `xcodebuild`, `swift build`, `swift test`, or Gradle in an Android, KMP or CMP project, not plain JVM or server Gradle | [Native execution](../skills/hugues-mode/references/native-execution.md) |
| Arm a loop or a run that ticks | [Playbook rereads](../skills/hugues-mode/references/host-notes.md#playbook-rereads) |
| Find, create or update a project's skill | [Project skill paths](../skills/hugues-mode/references/host-notes.md#project-skill-paths) |
| Read past chats or any transcript, or set up a personal mode, bot, webhook or server | [Scoped history](../skills/hugues-mode/references/host-notes.md#scoped-history) |
| Author a skill, prepare a PR, or triage or report on a review bot | [Publication](../skills/hugues-mode/references/host-notes.md#publication) |

To touch a file is to read or edit it. No host loads a language skill for you. The skill chooses no playbook and grants no permission.
