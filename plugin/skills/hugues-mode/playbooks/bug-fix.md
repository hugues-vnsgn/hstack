### Bug fix

**You own this task. Plan, review, verify.** Delegate investigation and the fix to subagents, stay in the lead. Pick each subagent's reasoning level for the job, per the Subagents section.

Be scientific. Every shipped line traces to runtime evidence. Belt-and-suspenders that "might help" is a hypothesis, not a fix. It does not ship. When evidence refutes a hypothesis, revert what it motivated. The smallest change the evidence justifies ships, nothing more.

1. Reproduce it yourself on the matching surface via the control skill (Non-negotiables), even when a debug or instrumentation protocol says to ask the user to reproduce. Ask the user only with a stated, specific reason the control surface cannot reach the target, and only after driving it as far as it goes. If it won't reproduce directly, synthesize the trigger, tighten conditions, or instrument until it fires.
2. Binary-search the cause. Form the candidate hypotheses, then rule them out until one survives. Seed them with a trace of the affected subsystem and the **why** skill for regression history. Each pass, take the split that cuts the most remaining problem space, get runtime evidence, eliminate. When program state is unclear, add instrumentation or logging and read it as the code runs. Don't guess. Drive a long or stubborn hunt with Cursor's `/loop` command. Confirm the surviving *mechanism* with runtime evidence before step 3's `architect` or an `interrogate` fan-out.
3. Plan the fix. If it crosses a function boundary, `architect` first. Delegate implementation to a subagent using your configured bug-fix model (default `claude-opus-5-6 xhigh or gemini-4-neon xhigh`) with a specific scope.
   **A small change has one writer.** Small means one purpose, one part of the system, and a plan of about 150 changed lines of production code or fewer. For a fix, one worker writes the failing test, sees it fail, commits it, then writes the fix and runs the same test again. Before you accept the fix, run that test on both commits yourself, or read the two native reports that the [native helper](../references/native-execution.md) kept. When step 5 lets you skip the test, prove the fix at runtime.
4. Verify on the same surface. The original repro now passes. "Inconclusive" or wrong-surface is not a pass. Flag it.
   Your check here is the run that opens the fixed screen or path, per [Before review](../worker.md#before-review). Say so in the step 3 brief, so that the worker does not open it too. Whoever wrote the fix lists what each fake leaves out.
5. Stage the commits so the failing repro lands before the fix in git history. See the **tdd** skill for the failing-test-first cadence when the bug has a cheap local test path. Skip it when the test would be expensive, integration-heavy, or unclear.
   This is the canonical **sequence-verifiable-units** principle skill, the failing test first and the fix on top.

   For a mobile bug that is not small, keep the adapter's separate regression and production workers, as follows.
   Use a fresh general-purpose regression worker. It reads only the `tdd` SKILL.md,
   the matching language baseline at absolute installed paths, the native execution
   adapter at its absolute installed path, and the files named
   in its brief. It does not load the full mode or principles. The production worker is unchanged.
   Include `<plugin>/skills/hugues-mode/references/native-execution.md` as an absolute installed path in the brief.
   Any build or test command the regression worker runs goes through the native helper.
   Put this contract in the regression brief. It overrides transitive skill reads
   and TDD's production-edit steps.
   The coordinator never writes the regression test. On a stall, dispatch one fresh
   replacement with a narrower brief. A second stall marks the regression step
   blocked. State it in the final message.
   Run the same selected regression through the [native execution helper](../references/native-execution.md)
   before the production change and afterward. Independently inspect RED and GREEN,
   actual counts and the retained native reports. If automated testing is impractical,
   record the concrete reason and executable runtime reproduction without claiming
   automated RED/GREEN. Original runtime proof and the final consumer recipe remain required.
6. Run **Opening a PR**.

**Reply:** what was broken, root cause, fix, how you verified. Paste failing-then-passing repro output verbatim.
