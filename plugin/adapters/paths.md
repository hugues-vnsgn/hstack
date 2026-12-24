# Bundled scripts and records

Read this page before you run a bundled script or write a record. [host.md](host.md) defines [`<plugin>`](host.md#plugin-root-and-bundled-scripts) and the [evidence store](host.md#evidence-store).

## Bundled scripts

- Run a bundled script by its quoted absolute path, with the same arguments, from the project's directory. Plans, stores and logs resolve against that directory.
- If `<plugin>` or a script is missing, do not search for another copy.
- The project's own commands keep their paths, such as `scripts/snapshot.sh`.
- Before you run `watch-pr` from a newly installed copy, read [Bun helper setup](../skills/hugues-mode/references/host-notes.md#bun-helper-setup).

| Text says | Run |
|---|---|
| `scripts/watch-pr/watch-pr`, also with `--queued-stack` | `bun "<plugin>/skills/hugues-mode/scripts/watch-pr/watch-pr" <arguments>` |
| `scripts/log.sh` | `bash "<plugin>/skills/show-me-your-work/scripts/log.sh" <arguments>` |
| `scripts/check_records.py` | `python3 "<plugin>/skills/hugues-mode/scripts/check_records.py" <arguments>` |

## Records

- `checklist.md` holds the steps, marked per [Playbooks](../skills/hugues-mode/SKILL.md#playbooks). A worker keeps one only if it may write to the evidence store. For each review, the main agent writes a `verdict-<n>.md` that starts with these lines, in order: `Verdict:` (`PASS`, `PASS+NOTES` or `FAIL`), `Commit:` (full SHA), `Builder:` and `Reviewer:` (vendor and model), `hStack:` (version).
- Plans go in the evidence store's `docs/`, unless a plan or log path is given. Pass `log.sh` the complete log-file path.
- Keep all state outside the plugin. This rule gives no access to another program's state.
