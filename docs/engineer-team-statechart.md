# Engineer Team statechart

This page shows how an hStack Engineer Team moves a task from the owner's request to a merge, and which rules that flow keeps. A TLA+ model produced the chart, and TLC checked the rules on every reachable state. The model describes the design. It is not a record of an observed team run, so every claim about a live Orca team stays a gap until someone observes it.

## The flow

```mermaid
---
title: "Engineer Team hStack flow"
---
stateDiagram-v2
  state "Legend" as legend {
    lg0: orchestrate
    lg1: build
    lg2: verify
    lg3: hold
    lg4: ship
  }
  class lg0 blue
  class lg1 purple
  class lg2 orange
  class lg3 tan
  class lg4 teal
  s0: Waiting for task (Leader bot)
  s1: Intake and brief (Leader bot)
  s2: Building: agy_coder_bot (Gemini)
  s3: Building: Coder bot overflow
  s4: Building: Leader Claude worker
  s5: Checking: Claude reviewer + bug-hunter
  s6: Checking: Code Reviewer Bot + bug-hunter
  s7: Fix round: fresh Gemini builder
  s8: Fix round: fresh Claude builder
  s9: Both checks passed on head SHA
  s10: Verified + PR text drafted (technical_writer_bot)
  s11: Held locally, no push (Leader bot)
  s12: Report sent to owner (Leader bot)
  s13: PR open for merge (Leader bot)
  s14: Merged and released (Leader bot)
  [*] --> s0
  s0 --> s1: owner types task in chat or handoff, schedule, event, or webhook
  s1 --> s2: Leader bot hands Gemini or arena seat
  s1 --> s3: Leader bot hands overflow (4 slots full)
  s1 --> s4: Leader bot starts worker (slots < 4)
  s2 --> s5: commit locally and freeze head SHA
  s3 --> s6: commit locally and freeze head SHA
  s4 --> s6: commit locally and freeze head SHA
  s5 --> s7: review or gate FAILS
  s6 --> s8: review or gate FAILS
  s5 --> s9: reviewer and bug-hunter both PASS
  s6 --> s9: reviewer and bug-hunter both PASS
  s7 --> s5: commit locally and freeze head SHA
  s8 --> s6: commit locally and freeze head SHA
  s9 --> s10: technical_writer_bot drafts PR and report
  s9 --> s12: owner chat run, send report
  s9 --> s11: unsolicited wake, save PR draft locally
  s10 --> s12: owner chat run, send report
  s10 --> s11: unsolicited wake, save PR draft locally
  s12 --> s13: owner types push/PR go-ahead
  s13 --> s14: owner types merge/release go-ahead
  class s0 blue
  class s1 blue
  class s2 purple
  class s3 purple
  class s4 purple
  class s5 orange
  class s6 orange
  class s7 purple
  class s8 purple
  class s9 orange
  class s10 orange
  class s11 tan
  class s12 teal
  class s13 teal
  class s14 teal
```

A task from the owner's chat can go all the way to a merge. A task from a handoff, a schedule, an event or a webhook stops at `Held locally, no push`. The chart shows no arrow from that state to a PR or a merge.

## Who owns what

| Role | What it does in the chart |
|---|---|
| `Leader bot` | Takes the task, writes the brief, picks a builder, sends the report to the owner, and pushes, opens a PR, merges or releases only on the owner's typed go-ahead. |
| `Leader bot`'s Claude workers | Build when fewer than 4 slots are in use. A fresh Claude worker runs a fix round on Claude-built work. |
| `Coder bot` | Builds overflow work when all 4 slots are full. |
| `agy_coder_bot` | Builds on the Gemini seat, including an arena seat. A fresh Gemini builder runs the fix round. |
| `Code Reviewer Bot` | Reviews work that a Claude builder wrote. It runs on Gemini. |
| `bug-hunter` | Runs the gate on the frozen head SHA, beside the reviewer. Both must pass. |
| `technical_writer_bot` | Drafts the PR text and the report after both checks pass. On an unsolicited run, the draft stays local. |

When Gemini builds, a Claude reviewer checks the work. The reviewer is never the builder's vendor.

## Rules TLC checked

TLC explored every reachable state and found no violation of these six rules.

| Rule | What it says |
|---|---|
| `TypeOK` | Every variable stays in its declared set. |
| `NoSameVendorReview` | A review counts only when the reviewer's vendor differs from the builder's. |
| `NoDeliveryBeforeBothChecks` | The report, the PR and the merge need both the review and the gate to pass. |
| `NoPublishFromUnsolicitedTrigger` | A run that no owner chat started never reaches `PR open` or `Merged`. |
| `NoMergeWithoutTypedGoAhead` | A merge needs an owner chat run, a push go-ahead, a merge go-ahead, and both checks passed. |
| `NoDeadlock` | Every state has a step out, or the `Done` action covers it. |

TLC summary: 123 distinct states, 170 steps, zero violations. The chart draws 15 states and 20 arrows. The generated report is [`report.md`](diagrams/engineer-team-statechart/report.md).

## What the chart hides

The generated report counts two groups of steps that the chart does not draw.

- 24 single-checker steps, where one checker passes before the other. The view hides them, because `step` in `view.mjs` returns `null` for each one.
- 24 steps that stay in one chart state. Each is a `Done` self-loop on `Merged and released` or `Held locally, no push`. These loops keep `NoDeadlock` true and change nothing.

## What the model leaves out

- It allows 1 fix round. A task whose fix round also fails has no step in the model.
- It does not model a lost worker or a retry.
- It models one item. It does not model several items that contend for the 4 worker slots, so the `slots < 4` and `4 slots full` labels are choices, not a queue.
- It does not model the weekday 07:00 cron trigger. An unsolicited wake stands in for it, along with a handoff, an event and a webhook.

## Source files and regeneration

The files are in [`diagrams/engineer-team-statechart/`](diagrams/engineer-team-statechart/):

- [`EngineerTeam.tla`](diagrams/engineer-team-statechart/EngineerTeam.tla) is the model.
- [`EngineerTeam.cfg`](diagrams/engineer-team-statechart/EngineerTeam.cfg) lists the rules for TLC.
- [`view.mjs`](diagrams/engineer-team-statechart/view.mjs) turns model states and steps into the chart's words and colors.
- [`chart.mmd`](diagrams/engineer-team-statechart/chart.mmd) is the Mermaid text above.
- [`report.md`](diagrams/engineer-team-statechart/report.md) is the report that `statechart` wrote.

To make the files again, run the `statechart` skill's command from the repository root. Use a new `--out` folder.

```sh
plugin/skills/statechart/scripts/statechart \
  docs/diagrams/engineer-team-statechart/EngineerTeam.tla \
  --config docs/diagrams/engineer-team-statechart/EngineerTeam.cfg \
  --view docs/diagrams/engineer-team-statechart/view.mjs \
  --out /tmp/engineer-team-statechart
```

The first run installs TLC and Java with mise and needs the network.
