# UI motion

Before pasting this reference into a prompt or the evidence store, resolve its
relative links to absolute installed paths from this file's directory.

These rules hold on every platform. Syntax lives in [web motion](ui-motion-web.md),
[SwiftUI](../../swift-best-practices/references/swiftui.md) and
[Android Compose](../../kotlin-best-practices/references/android-compose.md).
Take every value from the codebase's motion tokens or from these references.
Extend an existing token rather than add a near copy of it.

## Should it animate

Answer both gates before writing motion code. Failing a gate means no animation,
and that is a finished result, not a gap.

1. **Frequency.** An action started from the keyboard, or used 100+ times a
   day, gets no animation. One used tens of times a day gets a reduced one: a
   short fade or nothing. Occasional surfaces (dialogs, sheets, toasts) get
   standard motion. Rare or first-run moments may get more. Infer the frequency
   from the product and record the assumption rather than stop to ask.
2. **Purpose.** Name one from this list, or do not animate.
   - Feedback that an input landed.
   - Spatial consistency: where the thing came from or went.
   - A state change the user must notice.
   - Preventing a jarring jump in layout or content.
   - Explanation, in onboarding or marketing only.
   - Delight, in the rare tier only.

Data the user reads or acts on never moves for style.

## Easing and duration

| Motion | Easing |
| --- | --- |
| Enters or exits | ease-out |
| Moves or morphs while on screen | ease-in-out |
| Constant motion, progress, a press being held | linear |

Never use ease-in for UI. It spends the start of the motion, where the user is
waiting for a response, doing almost nothing.

| Element | Duration |
| --- | --- |
| Press feedback | 100–160 ms |
| Tooltip, small popover | 125–200 ms |
| Dropdown, menu | 150–250 ms |
| Modal, drawer, sheet | 200–500 ms |

Any other UI motion, toasts included, stays under 300 ms. Use a spring for
anything a gesture can touch. Anything a new trigger can interrupt uses motion
that retargets: a transition or a spring.

## Interruption and exits

- Animate from the value on screen now, never from the start or the old target.
  A new trigger mid-flight retargets the motion. It does not restart it.
- Use motion that retargets (transitions, springs) for anything triggered
  rapidly. A keyframed sequence restarts from its first frame.
- Never lock input while motion runs.
- Exits are faster than entrances, and leave the way the element came in.
- Never scale from 0. Start at 0.95–0.97 scale together with zero opacity.
- A popover, menu or tooltip grows from its trigger. A modal stays centered.
- A hold to confirm runs linear while held and snaps back with a fast ease-out
  on early release. Symmetric timing there is a bug.

## Choreography

When two or more things move on one event:

- **Cast roles.** The lead moves first, travels furthest and lasts longest.
  Support moves less and finishes sooner. Decoration fades or stays still.
  Containers whose content animates stay still. Two leads mean the hierarchy is
  wrong, not the motion.
- **Relate each pair** with the first row of the relation table below that
  fits.
- **Stagger** 30–80 ms per item, non-uniform with shrinking gaps, and keep the
  whole group under about 300 ms. Only the first few items get their own delay.
  Order by importance, not by source order.
- One entrance per container. Never animate a parent's entrance and also
  stagger its children.
- No stagger on high-frequency UI: menus, command palettes, tab content, list
  rows.
- Exits run together, shorter and simpler, with no reverse stagger.
- A re-trigger mid-sequence stops the running motion before it starts the next.

| Relation | When |
| --- | --- |
| Together | They are one object, or their order means nothing. |
| Sequence | Showing both at once would look broken: two rich states swapping in a resizing container, one element passing through another, or a cause and then its effect. The handoff still overlaps slightly. |
| Carry | Children move with their moving parent. |
| Overlap | Anything else, with a stagger. |

## Gestures

A gesture has two phases.

1. **Track.** While the pointer or finger is down, the element follows it 1:1
   from where it was grabbed. No easing, duration or spring. Respond on touch
   down, not on release.
2. **Release.** A spring takes over, seeded with the release velocity. Never a
   fixed-duration curve, which ignores how hard the user threw.

- Dismiss on distance or on velocity, whichever crosses first. A short fast
  flick dismisses, and so does a slow drag past the distance. State the unit
  with every velocity threshold.
- Snap to the target nearest the end point projected from the release velocity,
  not to the one nearest the release point. Use the platform's projection.
- Past a bound, rubber-band. Movement continues against growing resistance,
  never a hard stop.
- Wait about 10 px of movement (points or dp on native) before locking to one
  axis.
- Bounce only after a drag released with force. An element closed by a button
  gets no bounce, because the user applied no force.
- Derive linked values, such as backdrop opacity or the scale behind a sheet,
  from the one drag value, so an interrupted gesture cannot desync them.
- Dragging back toward the start cancels.
- Prefer the platform's or the codebase's sheet, drawer, menu and toast
  components to hand-rolled ones.

## Reduced motion

Reduced motion means gentler, not zero. Drop travel, scale, parallax and bounce.
Keep opacity and color changes, and keep every state change visible. Collapse a
choreographed group into one fade instead of shortening it. Tracking under a
finger stays, because the user produces it. A fling or a bounce settles with a
short fade or a short move. Ship the reduced variant with the animation.

## Removing motion

Delete what fails the gates, reduce what is over budget, and keep the rest.
Frequency outranks every other rule. A tens-a-day element reduced to a plain fade
is correct, and a 100+ a day one keeps no motion at all. Before deleting an
animation, check each hazard.

| Hazard | What breaks |
| --- | --- |
| Hidden start state | The element starts invisible or offset, and only the animation brought it in. Remove the start state with the animation. |
| Code awaiting the animation | Completion callbacks, end events or timers sized to the duration fire early or never. |
| Exit-delayed unmount | Work hooked to the exit's completion stops running. Move it to the close itself. |
| Animation masking a layout jump | Removal exposes a shift. Keep the animation and record the shift as its own defect. |
| Focus moved in a callback | Focus stops moving. Move it at the state change. |
| Tests | Tests and selectors that wait on animation names, durations or end events break or pass vacuously. |

Then search for every removed name and delete what nothing references any more.

## Jank

Name the cause before changing code. Label each finding "from code" or "needs a
recording on the target". A fast development machine proves nothing. State the
device class and refresh rate with any frame claim: a frame has 16.7 ms at
60 Hz and about 8.3 ms at 120 Hz.

| Symptom | Likely cause | Fix |
| --- | --- | --- |
| Stutters while it moves | A size or layout position is animated, so layout reruns every frame | Animate offset, scale or alpha instead |
| Drops frames only while the screen loads or navigates | The motion runs on the busy UI thread | Use the platform's off-thread animation path, or move the work |
| Gets worse as the content grows | A per-frame write invalidates a whole subtree | Write the value on the moving element only |
| Each frame rebuilds the view | A per-frame value is stored in UI state | Keep per-frame values out of UI state |
| A blur or shadow lags | An expensive effect is recomputed every frame | Shrink it, or fade a prerendered copy, then measure |
| Properties you did not choose animate | A catch-all animated property list | Name the exact properties |

## Review

Report findings under the host action's existing verdict. This rubric adds no
verdict of its own.

| Check | Finding when |
| --- | --- |
| Frequency | A keyboard-started or 100+ a day action animates, or a tens-a-day one is not reduced. |
| Purpose | No purpose from the list can be named, or data the user reads moves for style. |
| Easing | Ease-in on UI, or an entrance or exit without ease-out unless a spring drives it. |
| Duration | Outside its band, other UI over 300 ms, or an exit no faster than its entrance. |
| Origin | A scale from 0, or an anchored popover growing from its own center. |
| Interruption | A re-trigger restarts or jumps, input is locked, or a release uses a fixed-duration curve. |
| Choreography | Parent and children both enter, a uniform stagger, a stagger on high-frequency UI, or a group over budget. |
| Gestures | No 1:1 tracking, dismissal on distance only, a hard stop at a bound, or bounce without a drag. |
| Reduced motion | No reduced variant, or one that also hides the state change. |
| Performance | An animated size or layout position, or a per-frame write to UI state. |
| Cohesion | Near-duplicate curves or durations instead of the codebase's tokens. |

## Output

Write every finding or change as one row of one table, with the file and line in
Before. Never a stacked Before and After list.

| Before | After | Why |
| --- | --- | --- |

After the table, give the feel check: what was observed, with the recording
path, target, device class and refresh rate, or the named gap.
