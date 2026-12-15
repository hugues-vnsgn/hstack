# Build the change and clean the diff

The build playbooks share one discipline. Say what you observed, and let the playbook demand the evidence. This page shows what to put in the prompt for each common build task, then the cleanup habit that keeps diffs reviewable.

## Prompt each build playbook with what you know

A bug prompt states the symptom and asks for a reproduction first:

```text
/hugues-mode this command emits two records after a retry. repro first, then fix and verify.
```

A feature prompt states the behavior and what must not change:

```text
/hugues-mode add a --json flag. text output stays byte-identical. verify both forms.
```

A refactoring prompt pins behavior before structure moves:

```text
/hugues-mode move parsing into one module, zero behavior change. record the current output first and prove it's unchanged after.
```

A perf prompt states the measurement, not an impression:

```text
/hugues-mode startup takes 1.8s on this fixture. trace it, fix the measured cause, show me before and after.
```

Each of these routes to its playbook ([Bug fix](../../plugin/skills/hugues-mode/playbooks/bug-fix.md), [Feature](../../plugin/skills/hugues-mode/playbooks/feature.md), [Refactoring](../../plugin/skills/hugues-mode/playbooks/refactoring.md), [Perf issue](../../plugin/skills/hugues-mode/playbooks/perf-issue.md)), and the playbook supplies the steps you didn't type: reproduce before fixing, name the data shape before implementing, pin behavior before restructuring, profile before optimizing.

For sustained improvement of one number, there's the [Hillclimb playbook](../../plugin/skills/hugues-mode/playbooks/hillclimb.md). Give it the metric, a target, and a floor on attempts, and it loops one hypothesis at a time with a frozen measurement harness. It keeps wins and reverts everything else.

Both perf playbooks run [`/benchmark-checklist`](../../plugin/skills/benchmark-checklist/SKILL.md) on their numbers. Perf issue vets its baseline and every number after it, and Hillclimb vets its harness before freezing it. [Verify and ship](./06-verify-and-ship.md#vet-a-measured-number-with-benchmark-checklist) shows when to type it yourself.

Sometimes you want the cause before any fix. For a live symptom, such as a leak, an idle CPU spin, or a visual glitch, the [Runtime forensics playbook](../../plugin/skills/hugues-mode/playbooks/runtime-forensics.md) instruments the running process. For a profile you already captured, the [Trace forensics playbook](../../plugin/skills/hugues-mode/playbooks/trace-forensics.md) reads the artifact and maps the hot frame to source. Both return a diagnosis, not a fix:

```text
/hugues-mode here's a cpuprofile from the slow startup. tell me where the time goes and which source lines own it. no fix yet.
```

## Write the failing test first with `/tdd`

When a bug has a cheap local test path, the whole prompt can be two words:

```text
/tdd implement
```

In context, that's enough. [`/tdd`](../../plugin/skills/tdd/SKILL.md) writes the smallest test that fails for the intended reason, then the fix, then reruns the test. If a test would need broad harness setup or brittle mocks, the skill says so and uses the closest executable check instead. Don't force a test where a real command is stronger evidence.

## Load the TypeScript rules by name

[`typescript-best-practices`](../../plugin/skills/typescript-best-practices/SKILL.md) turns the type-system principles into concrete rules: discriminated unions, `unknown` at boundaries, exhaustive variants, schema-derived types. It is user-only, so the host never loads it on its own. When `/hugues-mode` runs a task, the agent reads it in full before it reads or edits a `.ts` or `.tsx` file, per the [TypeScript scope](../../plugin/adapters/host-typescript.md). Outside that, type `/typescript-best-practices` when a task touches those files.

## Load the Rust rules by name

[`rust-best-practices`](../../plugin/skills/rust-best-practices/SKILL.md) gives Rust work a short rules table and seven gates: `cargo fmt`, two `cargo clippy` passes, the tests, and `cargo deny`, Miri and `proptest` when they apply. The agent reports a gate whose tool is missing as not run. The skill is user-only. When `/hugues-mode` runs a task, the agent reads it in full before it reads or edits a `.rs` file or a `Cargo.toml`, per the [Rust scope](../../plugin/adapters/host-rust.md). Outside that, type `/rust-best-practices` when a task touches those files.

## Load the SQL rules by name

[`sql-best-practices`](../../plugin/skills/sql-best-practices/SKILL.md) covers schema design, queries, indexes, transactions and migrations. Its gates run migrations up, down and up again in a throwaway database, compare `EXPLAIN (ANALYZE, BUFFERS)` before and after an index change, and lint with squawk or sqlfluff when they run. It never changes a shared or production database. The skill is user-only. When `/hugues-mode` runs a task, the agent reads it in full before SQL, migration or schema files, before queries in app code, and when a plan adds or changes tables, per the [SQL scope](../../plugin/adapters/host-sql.md). Outside that, type `/sql-best-practices`.

## Clean before you commit

The [Opening a PR playbook](../../plugin/skills/hugues-mode/playbooks/opening-a-pr.md) runs [`/deslop`](../../plugin/skills/deslop/SKILL.md) on the diff before each commit, and `/hugues-mode` applies [`/unslop`](../../plugin/skills/unslop/SKILL.md) to the PR description and commit bodies. `/deslop` is not an upstream skill. hStack bundles a copy of the `deslop` skill from Cursor's `cursor-team-kit` plugin, under its MIT license.

For prose, `/unslop` takes a target and any extra rules you have:

```text
/unslop the readme changes, no emdashes
```

You'll develop your own shorthand. The skill reads intent fine from terse prompts like `unslop that, tighten it`.

## Strip the comments with `/no-comments`

Comments need their own pass, and not from the agent that wrote them. An author defends its comments the way you'd defend yours. So before review, hand them to fresh eyes:

```text
/no-comments the diff
```

[`/no-comments`](../../plugin/skills/no-comments/SKILL.md) spawns [Comment Sicko](../../plugin/agents/hugues-comment-sicko.md), a read-only reviewer with a short keep list: license headers, doc comments on a public API, links that explain what code can't, behavior forced by an external dependency you can't reshape. Everything else goes. A surprise in your own code gets no such pass. The comment comes back as a refactor flag, and `/no-comments` fixes the flags it accepts at the root cause. When a comment claims a constraint, "do not remove", the skill offers to encode the claim as a type, test, or lint. Either way, the comment comes out.

The division of labor is worth keeping straight. `/deslop` cleans slop out of the code, `/unslop` cleans it out of prose, and `/no-comments` hands the comments to a reviewer who didn't write them.

**Pitfall:** cleanup is not optional polish. A diff with narrating comments and defensive dead weight reads as unfinished to reviewers, and the extra code is where the next bug hides. If the diff feels padded, say `deslop it` before you commit, not after review calls it out.

Next: [Verify and ship](./06-verify-and-ship.md).
