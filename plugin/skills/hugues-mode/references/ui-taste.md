# UI taste

Before pasting this reference into a prompt or the evidence store, resolve its
relative links to absolute installed paths from this file's directory.

Each correction a user makes to UI is taste the agent lacked. Left unwritten,
the next session repeats the mistake and the user corrects it again. This
reference turns those corrections into rules in the consumer repo's `DESIGN.md`,
where the next agent reads them. It writes rules only: it changes no component
code and adds no rule the user did not express. Edits to skills stay with
[reflect](../../reflect/SKILL.md).

Use it at the end of a run that built or changed UI and drew corrections, after
a [variant pick](ui-variants.md), or when the user asks to record UI taste or to
`prune` the rules.

## Signals

Read the current conversation from its first turn. Explicit corrections are the
minority, so look for all five signals.

| Signal | Looks like | It means |
| --- | --- | --- |
| An explicit correction | "No, a soft shadow, not a border" | The rule, often with its reason |
| A silent edit | The user changed a value in a file you wrote | Your default was wrong and their value is the rule. Diff the file against what you last wrote |
| A repeated nudge | "Smaller." "Still too big." "Fine." | Your default was off by the whole distance. Record where they stopped, not the steps |
| A revert or rejection | "Undo that", an addition deleted, a variant passed over | What not to do. The reason is usually missing |
| A confirmed non-obvious choice | "Yes, keep the icon outside the button" | A choice a fresh agent would plausibly not repeat |

For each one, keep the user's exact words or the diff, what you had done, what
they wanted instead, and any reason they gave. Skip what is not taste:
functional bugs, content for one screen, and corrections to your reading of the
task.

Read an earlier session only when the user names it. Find its transcript where
[recall](../../recall/SKILL.md) looks, under the
[scoped-history rule](../../../adapters/host-special-skills.md#scoped-history):
the active workspace's transcripts only, and never a folder assumed from one
host. When no transcript path resolves, work from the current conversation and
say what it covers.

Done when every turn has been read and each correction is listed with its quote
or diff.

## Filter

Walk each correction through these questions in order.

1. Would a fresh agent building a different component in this repo make the same
   mistake? If not, skip it as a one-off.
2. Does a rule in `DESIGN.md`, `AGENTS.md` or a project skill already cover it?
   If that rule says the same thing, it failed: rewrite it stricter, with a
   value, a token or "never", instead of adding a second one. If it says the
   opposite, show both and let the user pick.
3. Can a violation be found by matching code, such as a banned value, a raw
   color instead of a token, or a forbidden property? Then it is a check
   candidate.
4. Did the user say it holds everywhere, not only in this repo? Ask where their
   global rules live. Otherwise it is a project rule.

Done when each correction ends as skipped, a rewrite, a conflict, a check
candidate or a new rule.

## Write the rule

Write a rule for a class of components, not one instance, at the narrowest level
that would have prevented the mistake on the next, different component.

| Level | Example | Verdict |
| --- | --- | --- |
| Instance | "The delete icon in this row gets a tooltip" | Too narrow: it protects one button |
| Class | "Icon-only buttons in toolbars, rows and cards always carry a visible label or a tooltip" | Write this |
| Universal | "Never use icon-only buttons" | Too broad: it bans a compact toolbar the user wants |

The same correction on two different components is evidence for the class. When
two levels both fit, ask.

Word the rule strictly: this codebase's values and token names, "always" or
"never", not "prefer" or "try to", unless the user framed it as a preference.
Write for an agent that was not here. Name the component class, the value, the
token or the file, never "the card from earlier".

Never invent a reason. Use the user's own, in their words. When they gave none,
write your best guess, mark it *inferred*, and ask them to confirm it before it
is written. A wrong reason is worse than none, because the next agent stretches
it to cases it does not fit.

Then read only the rule and its reason and picture the original task. If an agent
that knows nothing else could still build the wrong version, add the value, the
token or the exception.

## Where it goes

Rules go in `DESIGN.md` at the consumer repo's root, under the section that
matches: Surfaces, Color, Typography, Spacing and layout, Motion, Interaction or
Copy. Create the file or the section when it is missing. Each entry is the rule
in bold, its reason, and an HTML comment holding the date and the user's own
words:

```md
## Interaction

- **Icon-only buttons in toolbars, rows and cards always carry a visible label or a tooltip.**
  Why: the user could not tell what an unlabeled icon does without trying it.
  <!-- 2026-12-03: "I can't tell what half these buttons do" -->
```

The comment dates the rule and keeps what the user actually said, so a later
correction that conflicts with it shows which is newer.

A section that grows past about 40 lines and matters to only some tasks moves
into a project skill, leaving a one-line pointer in `DESIGN.md`.

A `DESIGN.md` no agent reads changes nothing. If the consumer's `AGENTS.md` does
not already point to it, add one line there: "Read DESIGN.md before building or
changing UI." Add it only once.

## Make it structural

A taste rule that a lint, a token or a test can enforce becomes one, as
[encode lessons in structure](../../principle-encode-lessons-in-structure/SKILL.md)
says: a lint for a banned value, a token in place of raw values, a test for a
forbidden property. The check carries the reason in its message or a comment
beside it, and `DESIGN.md` gets one line naming the check instead of restating
the rule. When the check flags existing code, report the count and ask whether
it starts as a warning or the code gets fixed. Never fix it unasked, because
that changes component code.

## Propose, then stop

Present the proposal below, then stop and wait for the user's approval before
writing anything, the same gate [reflect](../../reflect/SKILL.md) holds before it
edits a skill. Write only the items the user approves, then show the diff of
`DESIGN.md`, `AGENTS.md` and any check.

| # | You said | Rule | Why | Where |
| --- | --- | --- | --- | --- |

Below the table, list in this order:

- **Needs your answer:** each *inferred* reason, unclear level and
  global-or-project question, one line each with your recommendation.
- **Conflicts:** the existing rule, the new correction, and the one you would
  keep.
- **Make it a check:** each check with its exact config or test, and what it
  flags in the current code.
- **Skipped:** one line per skipped correction and why, so the user can
  override it.

A session with no taste corrections says so in one line. That is a good result.

## Prune

`prune` reads `DESIGN.md` and proposes merges for duplicates, fixes for
contradictions, stricter wording for vague rules, and removal of dead rules:
those that name a component, token or file the codebase no longer has. It
proposes, then stops, under the same gate.
