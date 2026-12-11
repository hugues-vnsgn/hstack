> Historical 0.1.0 implementation record. Its rewritten workflows and deferrals are superseded on the unreleased restoration branch. Read the [development guide](DEVELOPER-GUIDE.md) for current source contracts and evidence limits.

# Retained research skills

This package retains `how` and `why` from upstream 0.15.9 at
`e43c7ee26e0038c6c1fa8380dd34ce86ff94cb2a`. The
[source receipt](upstream/retained-research-provenance.json) accounts for all 16
skill and reference files: eight adapted and eight verbatim. Each entry binds
the materialized upstream blob and SHA-256 to the disposition ledger and records
the destination SHA-256, retained contracts and deviations.
The upstream 0.15.25 merge rebound the provenance receipt to `6ce45c59b9301a638c1fe1a7b8dc2a82b650898f` after porting the upstream changes, and the 0.15.32 merge rebound it to `e73df471cd4bd918367e99f3dd9c51bd53ddf5f0`, and the 0.15.36 merge to `4dd1d05818d19792e7cd6e818f1667f95f7e1dbe`, and the 0.15.43 merge to `2f87c854fe3e2fcda44ca86b46ede35aad3c46b7`, and the 0.15.48 merge to `9e278fe4d4ecd8bfe98b1b79bf4be662efb338cc`, and the 0.15.51 merge to `aa9d1dfec8a1e0a24e6cd71fb4f85d8ce66e75cb`; this record still describes the original package.

The 0.15.43 merge replaces the retained `how` and `why` with upstream's single files. The 14 reference files and the explorer, explainer, investigator and synthesizer roles are retired, so the [receipt](upstream/retained-research-provenance.json) binds `how` and `why` only. The tables below describe the original 0.15.9 package, not the current skills.

| Upstream contract | Retained behavior |
|---|---|
| `how`: assess complexity | Simple or uncertain scope uses one fresh direct explainer and zero explorers. |
| `how`: complex exploration | Two to four distinct explorers run concurrently, then a fresh explainer reconciles every report. |
| `how`: explanation | Source paths, flow, boundaries and gaps feed the applicable Overview / Key Concepts / How It Works / Where Things Live / Gotchas sections; presentation makes light edits. |
| `why`: code anchor | Paths, lines, symbols, commits, PR numbers and linked tickets seed the investigation. History templates include blame, renames, patches and pickaxe. |
| `why`: source coverage | All seven categories remain in the coverage map. Investigators own actual available tools or MCPs; nulls, access gaps, retention limits and justified skips remain visible. |
| `why`: investigation | Parallel source investigators search broadly, read complete records, quote precisely and return contradictions and cross-source leads. Defensive targets add the incident/postmortem angle. |
| `why`: synthesis | A fresh synthesizer reads every report and the complete epistemics framework, spot-checks authorized citations and separates Direct / Supported / Inferred / Speculative / Unknown. |
| `why`: output | Concrete unknowns, per-category Sources Consulted and confidence language remain intact. Change precursors add Preserve / Change / Avoid / Risk constraints. |

The adaptation uses the existing [host adapter](../plugin/skills/hugues-mode/references/host-notes.md)
for Claude Code Agent and Codex native subagents. Research roles inherit the
parent model by default. Markdown reads replace attempts to invoke leaves whose
frontmatter disables model invocation. Actual schemas determine tool arguments;
a declared read-only assignment preserves available MCP read access without
assuming Cursor Task, Ask, model slugs or an unsupported `readonly` field.

Source playbooks keep upstream search patterns and caveats. Their index makes
service names and query names conditional examples, with actual schema and access
checks before use. Local git/history and `gh`/PR access are verified separately.
The warehouse reference treats upstream column conventions as examples to check,
rather than a fact about every consumer schema. The synthesizer template replaces
an unresolvable example URL with an instruction to cite a verified URL.

Consumer research reads source and existing artifacts. Read-only source queries, including schema inspection and SQL retrieval, proceed
within the current research request and authorized access. Tests, app launches,
builds, devices, service writes/setup or new private-data transmission outside
that source scope require explicit current human authority. Tools that launch
new AI analyses follow the same boundary. Actual authority or capability gaps
leave a prepared query and a recorded limit. Source review does not execute the app.
Research sends no messages, edits no consumer files and performs no service setup.

Validation uses the existing package and upstream checkers, strict Claude
metadata validation, Python unittest discovery, shell syntax and whitespace
checks. The retained research regressions mutate package files and receipts to
check discovery, local links and provenance rejection. These are static package
checks; they do not prove native host invocation, delegated research quality,
MCP access or mobile runtime behavior. No new consumer run or observed host proof
is claimed here. The coordinator owns final routing/document integration and
independent acceptance review.
