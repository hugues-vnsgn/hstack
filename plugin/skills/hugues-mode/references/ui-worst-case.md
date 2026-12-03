# Worst-case data

Before pasting this reference into a prompt or the evidence store, resolve its
relative links to absolute installed paths from this file's directory.

Most UI is built against kind data: a name that fits on one line, a count with
no separator, every optional field filled. This reference feeds a screen the
realistic worst case through its real data boundary and reports what breaks.
Its second half covers content that moves when the user did not move it.

These rules hold on every platform. Syntax lives in the [native table](#native)
and the [web block](#web). Report findings under the host action's existing
verdict; this adds no verdict of its own. The playbook decides whether a break
is fixed now or reported.

## Rules

1. **Map every rendered value.** List each value the screen shows with its
   source, type, limit and whether it is optional. Include the ones people
   forget: counts in headers, relative times, badge and status text, labels that
   come from data, tooltips, images, and the length of each list. The map is
   done when every value has a source and either a limit or "no limit found".
2. **Plausible or from the schema.** Each worst-case value is one a real user
   could produce, or the actual limit from the validation schema, the database
   column, the API contract or the input's maximum length. A run of one
   repeated letter proves nothing and gets dismissed. "No limit found" is a
   finding, rated Fragile. So is a client limit shorter than the stored one:
   longer values arrive through imports and the API.
3. **Change the data at its boundary, never the component.** The worst case
   enters where the demo data does: the fixture, the mock, the preview input,
   the API stub. Editing the component, its layout or its styles to provoke a
   break tests the edit.
4. **Spread the failures across the first rows**, the way real data is: the
   long name in row one, the long email in row two, the one-letter name in row
   three. Stacked into one row, one failure hides the next.
5. **Short breaks ship too.** Test short, missing and singular values as hard as
   long ones. The one-letter name, the missing image, "1 members" and the empty
   list reach production more often than the long name.
6. **Cover the states one dataset cannot.**
   - **Empty**: zero items, and the no-results state, if one exists at all.
   - **One**: a single item, with every count at exactly 1.
   - **Huge**: the realistic upper bound, 1,000+ items when the list is
     unpaginated. That is a performance break as well as a visual one.
7. **Switch states where the fixture is chosen.** A debug-only switch selects
   Demo, Worst case, Empty, One and Huge, so a reviewer can flip states while
   looking. It never ships.
8. **Keep the worst-case fixture as a regression test** where the stack allows:
   a preview or snapshot per state, or a UI test that loads the fixture. After a
   fix, rerun every state, Demo included, because a fix for the worst case must
   not break the demo.

## Catalog

Take the rows that match the fields in the map.

| Category | Values that break things |
| --- | --- |
| Names | `Zofia Brzęczyszczykiewicz-Nowakowska`: long, hyphenated, accented. `Jonathan Edward Whitfield Jr.`: first-and-last-word initials give `JJ`. `Q` and `Al`: the column looks empty. `Nguyễn Thị Ánh Tuyết`: stacked marks that a tight line height clips. `陈静怡`: no space to split on. `عبد الله`: right-to-left. `Juan Pablo de los Santos`: lowercase particles. `🧑🏾‍🚀 Ade`: an emoji first, which a naive first-character slice splits. Leading, trailing and repeated spaces. No name at all, only an email. |
| Identifiers | An email with no break opportunity, `maximilian.oberhauser@regional-operations.example.com`, and the shortest real one, `x@y.test`. Plus-addressing, `ana+invoices@example.com`. A long URL whose meaningful part is at the end. A UUID. File names whose version and extension sit at the end: `Annual budget 2027 - draft (legal review) v14.xlsx`, `PXL_20261203_184512345.PORTRAIT.jpg`. The shortest and longest handles allowed. Use `example.com` and `.test` domains, so a fixture never reaches a real inbox. |
| Labels and copy | A long job title or status badge. A long word with no space, `Rechtsschutzversicherungsgesellschaften`. A translated label longer than its source. A dozen tags on one item, and one tag wider than its container. A blank, whitespace-only or "Untitled" title. Markup and entities that must render as literal text: `<b>hi</b>`, `&amp;`, `**bold**`. A line break in a single-line field. A pasted page of text. |
| Numbers | 0: empty meters and division by zero. 1: plurals. A count that needs a group separator. A million, where a compact form fits. A large currency total. A negative amount. A sum printed raw as `0.30000000000000004`. A meter past 100% or below 0%. A null or not-a-number value printed literally. The user's locale separators. A value that updates live. |
| Collections | 0 items. 1 item. Exactly one page, and one page plus one. 1,000+ items, unpaginated. One item ten times the size of the rest. Items with identical names. |
| Time | Now, shown as "0 seconds ago". The points where relative time changes unit or turns absolute. A future date. The zero timestamp, `1970-01-01`. A time near midnight that falls on another day in the user's time zone. A duration long enough to need rolling up into days. |
| Media | An image that fails to load. No image at all. A very wide and a very tall image. A transparent or dark logo on a dark background. A slow image with no reserved size. |
| States | Loading, with a placeholder that does not match the final layout. A server error shown raw, or not at all. Partial data: optional fields filled on some rows and not others. Every status value in one list. No permission: disabled actions, and whether the row keeps its layout. The current user in the list. |
| Environment | The smallest width the product supports, then the widest. The largest text size the platform offers. Dark mode. Right-to-left. Touch, where hover-only actions cannot be reached. Pseudo-locales that lengthen, accent and reverse the text. |

## Truncate, wrap or clamp

Every long string forces a choice. Make it per field, never globally.

- **Wrap** text the user needs whole to tell items apart: names, titles in a
  detail view.
- **End-truncate** secondary text whose start carries the meaning: a role, a
  description, a message preview. Always pair it with a way to read the whole
  value.
- **Middle-truncate** values that differ at the end: file names, paths, emails
  that share a long domain, hashes. End truncation makes them look identical.
- **Clamp** multi-line previews in cards to a fixed number of lines, so card
  heights stay predictable.
- **Never truncate numbers**, amounts, dates or anything the user compares.
  Give them the room.

## Report

One table, one row per break, worst first, with the fix's file and line.

| # | Severity | Field | Worst-case value | What happens | Fix |
| --- | --- | --- | --- | --- | --- |

- **Broken**: content cannot be read, an action cannot be reached, or the wrong
  data shows.
- **Ugly**: readable but visibly wrong, such as a squeezed image or a badge
  wrapped onto two lines.
- **Fragile**: fine today and one realistic step from breaking, such as no
  limit or no fallback.

After the table, list the **Decisions**: each break with more than one right
answer (truncate or wrap, what a missing role shows, paginate or virtualize),
one line each with a recommendation and its reason. Then list **What held up**:
the worst cases the screen already handles. It shows the probe was real and
tells the next change what not to touch.

Say which findings were observed on a target, with its width and text size, and
which were inferred from code. A layout break shows in a screenshot. A check you
could not run is a named gap.

## Content that moves

A shift is content that moves when nothing the user did explains it: data
arriving, an image or font loading, a banner appearing, a result landing late.
A fast machine with a warm cache hides most of them, so load each screen on a
slowed network with an empty cache, at a phone width and a wide one.

- **Motion the user asked for is not a shift.** Opening a section, expanding a
  row or adding an item moves content as the user asks. A result that lands
  late, a second after the tap, is a shift: show the pending state at its final
  size at once, then fill it.
- **Fix the cause.** Make the final size known before the content arrives:
  reserved space, explicit dimensions or an aspect ratio, a placeholder the size
  of the content, fixed-width digits. Never hide, fade or delay content to mask a
  shift. A fade on content that moves is a slower jump, and
  [UI motion](ui-motion.md#removing-motion) keeps a masked jump a defect of its
  own.
- **Look above and beside.** The element that moved is rarely the cause.
  Something above or beside it changed size. Group shifts by cause: a dozen
  shifted rows on several screens are often one image without a size.
- **A placeholder is the real component in a loading state**, so the two cannot
  drift apart. Take the placeholder count from the page size. Keep the previous
  data on screen while new data loads, with a quiet pending sign. Never insert
  above what the user is reading; offer a "new items" control instead.
- **Measure, then watch the recording.** Measurement misses movement. The most
  common miss is text whose width changes in place while nothing beside it
  moves.

Then check the shifts that come after the screen has loaded:

- A validation error pushes Submit down. Reserve the error's line.
- A label that changes, such as "Save" becoming "Saving…" or "Copy" becoming
  "Copied", resizes its button. Size the button to its widest label.
- A counter, timer, price or relative time widens as it updates.
- Selection or hover makes text bold or adds a border.
- Opening a dialog or menu shifts the content behind it.
- An endless list appends and moves what the user was reading.
- A toast, update banner or notice lands in the flow instead of over it.

Report one row per cause, worst first, with the fix's file and line and the
before and after recordings.

- **Mis-tap**: an element moves while the user can tap it, so a tap lands on the
  wrong thing.
- **Jump**: visible content moves with nothing the user did to explain it.
- **Jitter**: small or repeated movement, such as a number changing width or a
  one-pixel border on selection.

On the web, [control-ui](../../control-ui/SKILL.md#cdp-capabilities)'s layout
shift inspection measures shifts, and the [web block](#web) says what it misses.
Native platforms have no layout-shift API, so the evidence there is a screen
recording on the target under a slowed network, stepped through frame by frame.
hStack has not observed that native lane. A shift you could not record is a
named gap. Third-party content you cannot fix goes in the report with what
reduces it.

## Native

The SwiftUI and Compose answers to the rules above, checked against Apple's and
Android's documentation on 2026-12-03. Where a cell says unverified, check the
consumer's toolchain before relying on it.

| Need | SwiftUI | Compose |
| --- | --- | --- |
| A fixed-size image or icon squeezed | A fixed `.frame(width:height:)` on the image, and `.layoutPriority(1)` on the text that must keep its room | A fixed `Modifier.size` on the image, and `Modifier.weight(1f)` on the text column, never on the image |
| Long text pushing a trailing action out | `.lineLimit` on the text and `.fixedSize()` on the action | `maxLines` with `overflow = TextOverflow.Ellipsis` on the weighted text; the action keeps its own size |
| Middle truncation | `.truncationMode(.middle)` | `TextOverflow.MiddleEllipsis`, on a single line only: multiline text clips instead. The Compose UI release that added it is unverified, so check the consumer's |
| Digits that jitter or misalign | `.monospacedDigit()` | `fontFeatureSettings = "tnum"` in the `TextStyle` |
| Plurals | String Catalog plural variants (Vary by Plural), or a `.stringsdict` | `pluralStringResource(R.plurals.members, count, count)` over a `<plurals>` resource |
| Locale numbers and dates | `Text(value, format: .number)` and the other format styles | The platform number and date formatters, given the user's locale |
| Initials | A `Character` is a whole grapheme, so `name.first` keeps an emoji whole | A `Char` is one UTF-16 unit, so `first()` can split an emoji. Take initials with `BreakIterator.getCharacterInstance()`; whether it keeps joined emoji whole on the target is unverified |
| An image box that holds its shape | A fixed frame with `.aspectRatio(contentMode: .fill)` and `.clipped()`, and initials when loading fails | A fixed `Modifier.size` or `Modifier.aspectRatio` with `ContentScale.Crop`, and initials when loading fails |
| A placeholder at the final size | `.redacted(reason: .placeholder)` on the real view | The real composable in its loading state |
| A label that changes | A `ZStack` holding every label, the inactive ones `.hidden()` | A `Box` holding every label, the inactive ones at `Modifier.alpha(0f)` with `clearAndSetSemantics {}` |
| A fixture per state | One named `#Preview` per state, or `#Preview(arguments:)` over the states where the consumer's Xcode has it (its availability is unverified) | `@PreviewParameter` with a `PreviewParameterProvider` that yields Demo, Worst case, Empty, One and Huge |
| The fixture in the running app | A debug-only launch argument read where the fixture is chosen, set in the scheme or in `XCUIApplication().launchArguments` | A debug-only intent extra read where the fixture is chosen |
| The largest text size | Dynamic Type at the accessibility sizes: `.environment(\.dynamicTypeSize, .accessibility5)` in a preview, or Larger Text on the device | Text at font scale 2.0: `@Preview(fontScale = 2f)`, or `adb shell settings put system font_scale 2.0` |
| Right-to-left and pseudo-locales | The scheme's App Language set to Right-to-Left Pseudolanguage, Double-Length Pseudolanguage or Accented Pseudolanguage; `.environment(\.layoutDirection, .rightToLeft)` in a preview | `isPseudoLocalesEnabled = true` on the debug build type, then `en-XA` (accented and lengthened) and `ar-XB` (right-to-left) in the device's languages; `@Preview(locale = "ar")` |
| The smallest width | The smallest supported device in the Simulator | `@Preview(widthDp = …)` at the smallest supported width, and an emulator of that size |
| Evidence of a shift | No layout-shift API: `xcrun simctl io booted recordVideo` under a slowed network | No layout-shift API: `adb shell screenrecord` under a slowed emulator network |

## Web

The web syntax for the rules above. Recheck each fix against the consumer's
browser targets. Choose the state with a debug-only `?data=worst` query
parameter read where the fixture is chosen, so a reload keeps it. Check at 320 px
wide unless the product sets its own smallest width, then at its widest, and
with browser zoom at 200% for the largest text size.

| You see | Cause | Fix |
| --- | --- | --- |
| An avatar or icon squeezed into an oval | A flex child shrinking | `flex-shrink: 0` on every fixed-size box |
| Text overflowing its box | A flex or grid child at `min-width: auto` | `min-width: 0` on the text column, `minmax(0, 1fr)` in a grid |
| An email or URL running past the edge | No break opportunity in the string | `overflow-wrap: anywhere`. `word-break: break-all` breaks every word, not only the one that overflows |
| A trailing action pushed off the row | The middle took the room | `min-width: 0` on the middle, `flex-shrink: 0` on the action |
| A file name that lost its extension | `text-overflow` truncates only at a line's end | Split the value and keep its end in a span that does not shrink |
| Tall scripts clipped at the top or bottom | A tight `line-height` with `overflow: hidden` | A looser `line-height`, and no clipping on text |
| Wrong initials, or half an emoji | `name.split(" ")[0][0]` | Graphemes from `Intl.Segmenter`, name suffixes skipped, an icon as fallback |
| "1 members", a raw `1284`, `NaN` | Hand-built plurals and numbers | `Intl.PluralRules` and `Intl.NumberFormat` in the user's locale, with null guarded |
| Digits that jitter or misalign | Proportional figures | `font-variant-numeric: tabular-nums` |
| User text shown as markup, or escaped twice | Escaping at the wrong layer | Escape once, at render. Never inject user data as HTML |

Content that moves:

| You see | Cause | Fix |
| --- | --- | --- |
| Content drops when an image loads | An `<img>` without `width` and `height` | The intrinsic `width` and `height` attributes with `height: auto`, or an `aspect-ratio` |
| Lines reflow when the web font arrives | The fallback font's metrics differ | A fallback `@font-face` with `size-adjust` and the ascent, descent and line-gap overrides, generated from the real font, never guessed |
| A button resizes when its label changes | Its width follows the current label | Every label in one cell (`display: inline-grid`, each child at `grid-area: 1 / 1`), the inactive ones `visibility: hidden` |
| Text moves when it turns bold | Bold text is wider | Reserve the bold width with a hidden bold copy, and keep a transparent border in every state |
| The page slides sideways when a dialog opens or a scrollbar appears | The scrollbar's width comes and goes | `scrollbar-gutter: stable` on the root, tested with scroll bars always shown |
| A full-height section resizes while a phone scrolls | `dvh` follows the browser toolbar | `svh` for layout heights, and `width: 100%`, not `100vw` |

Measure through [control-ui](../../control-ui/SKILL.md#cdp-capabilities):
throttle the network, disable the cache and record. The layout-shift
measurement leaves these out (web.dev and MDN, read 2026-12-03):

- A shift within 500 ms of a tap, click or key press is flagged
  `hadRecentInput` and treated as expected. Scrolls, drags and hover are not
  that kind of input, so their shifts count.
- Movement by `transform` is not a shift, and neither is an element that grows
  without moving another.
- Shifts inside an iframe are not reported to the page that holds it.
- Only elements visible in the viewport count.
- Each entry names at most five moved elements, and they are what moved, not
  the cause.

Watch the recording for all of these. Which browsers report layout shifts at all
is unverified here; confirm the one you measure in does.
