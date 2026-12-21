# UI variants

Before pasting this reference into a prompt or the evidence store, resolve its
relative links to absolute installed paths from this file's directory.

Read this inside the [Prototype playbook](../playbooks/prototype.md) when the
decision is how one piece of UI should look or behave. It sharpens the
playbook's switcher, verification and hand-off steps and replaces none of them:
the build stays in its scratch folder, and the reply still gives a
recommendation. A behavioral or timing fork follows the playbook alone.

## Directions

- Build 3 to 5 variants. Default to three, and go higher only on the user's
  request or for a wide design space. Past five, the comparison blurs. The one
  exception: when the space holds only two real directions, build two and say
  so rather than pad a third.
- Before writing code, list each variant with a descriptive name and its design
  direction in one phrase, such as "Quiet: borders, no shadows, almost no
  motion". The name says the direction. Never "Option A" or "Variant 2".
- No two variants share a direction. Two that differ only in color, accent or
  copy count as one direction: swap one for a different layout, density,
  interaction model or motion story. If two converge while you build, cut one
  and say so.
- Every variant works: real interactions, its own motion, and plausible content
  with realistic names and numbers. No placeholder text, no dead controls.
- Every variant uses the consumer's tokens for color, type, spacing, radius and
  motion, so each could ship in this product. Shared tokens are not convergence.
  When the consumer has no tokens, give every variant the same plain base,
  neutral grays, one accent and the system font, and let the direction carry
  the difference.

## Showing them

- Show one variant at a time, full size, in realistic context: a toast over a
  page, a card among its siblings, a button inside its form. For a UI decision,
  comparing means flipping between full-size variants, never placing them side
  by side.
- The swap is instant. Flipping between variants is a frequent action, so it
  fails the [frequency gate](ui-motion.md#should-it-animate) and gets no
  animation. Each switch remounts the variant, so its entrance plays again.
- The switcher is harness chrome, not a contestant. It is fixed at the bottom
  center of the screen, moves to the top when a variant needs the bottom, and is
  unthemed, so it never takes the consumer's styling.

### Switcher contract on the web

| Input | Effect |
| --- | --- |
| `1`–`N` | Show that variant |
| `←` and `→` | Show the previous or next variant, wrapping at the ends |
| `R` | Replay: remount the current variant without switching |
| A click on a name | Show that variant |

- Ignore the keys while focus is in a text field, a select or editable content,
  or while a modifier key is held.
- Keep the selection in the `?v=N` URL parameter, so a reload or a shared link
  opens the same variant. Without one, open variant 1.
- Exactly one name is marked current at any time.
- Offer replay only when some variant animates.

On SwiftUI, UIKit or Compose, the variants live in a scratch target or a
debug-only file that is deleted afterwards, like the playbook's scratch folder.
The switcher's analog is a debug-only segmented control that floats over the
screen, or a launch argument that picks the variant, so a relaunch opens the
same one. This analog is unobserved: no hStack run has built or driven it, so
record it as a gap until one does.

## Verify

Flip through every variant yourself on the matching surface before showing any:
the switcher reaches each one, each renders, each control responds, and the
console or log is clean. Screenshot each one as the playbook's verify step says.
A still screenshot shows layout, not feel, so record motion as the
[UI adapter's evidence](../../../adapters/ui.md#evidence) section says.

## Hand-off

Present the set in one table first, neutrally. No row is marked as the favorite,
and each cost is stated as plainly as each strength.

| Variant | Direction | When it's right | Its cost |
| --- | --- | --- | --- |
| Quiet | Borders, no shadows, almost no motion | A tool used all day | The least memorable |
| Editorial | Large type, generous space | A moment that deserves weight | Takes vertical space |

After the table, give your recommendation on its own line, with a reason drawn
from the product's character or how often the UI is used, not from looks alone:

**Recommendation:** Quiet, because this screen is opened many times a day.

The neutral table lets the user judge each direction before reading the pick,
and the recommendation is the one the playbook asks for. Close with where the
switcher runs, its URL or file path, and the keys that flip it.

## After the pick

The user chooses. When they ask for another round, keep the switcher and build a
fresh set that diverges around the direction they chose.

Once a variant wins, hand its direction to Feature for the real build, on the
consumer's conventions and tokens, as the playbook says. Keep the winner's
scratch as Feature's reference until that build lands. Then delete only what
this run created, the other variants, the switcher and the scratch folder or
target, unless the user asks to keep them, and confirm nothing in production
source imports from them.

Keep the pick, the variants passed over and the user's reason, in their own
words, in the run's report. When the user asks to capture taste, they are
signals for the proposal in [UI taste](ui-taste.md): a pick with no reason
becomes a question there, never a rule, and nothing is written until the user
approves.
