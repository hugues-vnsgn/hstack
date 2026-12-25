# Evidence store

A skill's "agent store" is this folder. Use the one the operator named or the program already recorded, else `~/hstack-evidence/<date>-<task>/`.

- Resolve it once to an absolute path. Put it in briefs, helpers and pickup notes. On resume, keep it ([Codex exception](hosts/codex.md)).
- `checklist.md` holds the steps, marked per [Playbooks](../skills/hugues-mode/SKILL.md#playbooks). A worker keeps one only if it may write here. For each review, the main agent writes a `verdict-<n>.md` that starts with these lines, in order: `Verdict:` (`PASS`, `PASS+NOTES` or `FAIL`), `Commit:` (full SHA), `Builder:` and `Reviewer:` (vendor and model), `hStack:` (version).
- Plans go in its `docs/`, unless a plan or log path is given. Pass `log.sh` the complete log-file path.

## Bundled scripts

Run each one as [Plugin root and bundled scripts](host.md#plugin-root-and-bundled-scripts) says.

| Text says | Run |
|---|---|
| `scripts/watch-pr/watch-pr`, also with `--queued-stack` | `bun "<plugin>/skills/hugues-mode/scripts/watch-pr/watch-pr" <arguments>` |
| `scripts/log.sh` | `bash "<plugin>/skills/show-me-your-work/scripts/log.sh" <arguments>` |
| `scripts/check_records.py` | `python3 "<plugin>/skills/hugues-mode/scripts/check_records.py" <arguments>` |
