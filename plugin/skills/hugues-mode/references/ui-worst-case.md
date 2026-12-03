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

1. **Map every rendered value**: its source, type, limit and whether it is
   optional. Easy to miss: a count in a header, a relative time, badge and
   status text, a button label filled from data, a tooltip, an avatar, and how
   many items a list holds. The map is done when every value has a source and
   either a limit or "no limit found".
2. **Plausible or from the schema.** Each worst-case value is one a real user
   could produce, or the actual limit from the validation schema, the database
   column, the API contract or the input's maximum length; repeated filler
   letters prove nothing. "No limit found" is a finding, rated Fragile; test it
   with a long value a real user could still enter. So is a client limit
   shorter than the stored one, because imports and the API skip the form.
3. **Change the data at its boundary, never the component.** Swap the dataset
   where the demo data comes in: a fixture, a mock, a preview input or a stubbed
   response. A break produced by editing the component's layout or styles
   describes that edit, not the component.
4. **Spread the failures across the first rows**, the way real data is: the
   long name in row one, the long email in row two, the one-letter name in row
   three. Stacked into one row, one failure hides the next.
5. **Short breaks ship too.** Test short, missing and singular values as hard as
   long ones. The one-letter name, the missing image, "1 members" and the empty
   list reach production more often than the long name.
6. **Cover the states one dataset cannot.**
   - **Empty**: zero items, and the no-results view. A screen with no empty
     state is a finding.
   - **One**: a single item, with every count at exactly 1.
   - **Huge**: as many items as production can hold; for an unpaginated list,
     1,000+. At that size scrolling and memory fail along with the layout.
7. **Keep the switch out of release builds.** A switch where the fixture is
   chosen selects Demo, Worst case, Empty, One and Huge, so a reviewer can flip
   states while looking. The switch and its fixtures sit behind a build-time
   flag, so a release build holds neither. Check one release build for a fixture
   value or the switch's name.
8. **Keep the worst-case fixture as a regression test** where the stack allows:
   a preview or snapshot per state, or a UI test that loads the fixture. After a
   fix, rerun every state, Demo included: a fix aimed at the worst case can
   still break the ordinary one.

## Catalog

Take the rows that match the fields in the map.

| Category | Values that break things |
| --- | --- |
| Names | `Zofia Brzęczyszczykiewicz-Nowakowska`: long, hyphenated, accented. `Jonathan Edward Whitfield Jr.`: first-and-last-word initials give `JJ`. `Q`: one letter. `Nguyễn Thị Ánh Tuyết`: stacked marks that a tight line height clips. `陈静怡`: no space to split on. `عبد الله`: right-to-left. `🧑🏾‍🚀 Ade`: an emoji first, which a naive first-character slice splits. Extra spaces. No name, only an email. |
| Identifiers | An email with no break opportunity, `maximilian.oberhauser@regional-operations.example.com`, and a short one, `x@y.test`. A URL whose meaningful part is at the end. A UUID. A file name whose version and extension sit at the end: `Annual budget 2027 - draft (legal review) v14.xlsx`. Use `example.com` and `.test` domains, so a fixture never reaches a real inbox. |
| Labels and copy | A long job title or status badge. A long word with no space, `Rechtsschutzversicherungsgesellschaften`. A translated label longer than its source. A dozen tags on one item. A blank or whitespace-only title. Hostile text that must render as literal characters: `<b>hi</b>`, `&amp;`, `**bold**`. A line break in a single-line field. A pasted page of text. |
| Numbers | 0: empty meters and division by zero. 1: plurals. A count that needs a group separator. A million, where a compact form fits. A negative amount. A raw float sum such as `0.30000000000000004`. A meter past 100% or below 0%. A null or not-a-number value printed literally. The user's locale separators. A value that updates live. |
| Collections | 0 items. 1 item. Exactly one page, and one page plus one. 1,000+ items, unpaginated. One item ten times the size of the rest. Identical names. |
| Time | Now, shown as "0 seconds ago". The points where relative time changes unit or turns absolute. A future date. The zero timestamp, `1970-01-01`. A time near midnight that falls on another day in the user's time zone. A long duration never rolled up into days. |
| Media | An image that fails to load, or none at all. A very wide and a very tall image. A dark logo on a dark background. A slow image with no reserved size. |
| States | Loading, with a placeholder that does not match the final layout. A server error shown raw, or not at all. Optional fields filled on some rows and not others. Every status value in one list. No permission. The current user in the list. |
| Environment | The smallest width the product supports, then the widest. The largest text size the platform offers. Dark mode. Right-to-left. Touch, where hover-only actions cannot be reached. Pseudo-locales that lengthen, accent and reverse the text. |

## Truncate, wrap or clamp

Every long string forces a choice. Make it per field, never globally.

- **Wrap** text the user needs whole to tell items apart: names, titles in a
  detail view.
- **End-truncate** secondary text whose start carries the meaning: a role, a
  description, a message preview. Always pair it with a way to read the whole
  value.
- **Middle-truncate** values whose start and end both carry meaning: file names
  (the extension), paths (the leaf), hashes and identifiers. End truncation
  drops the half that tells them apart.
- **Clamp** a card's preview text to a set line count, so every card in a grid
  keeps one height.
- **Numbers stay whole.** Amounts, dates, counts and anything the user compares
  are never cut. When one has no room at the smallest width or the largest text
  size, let it wrap onto its own line or switch to a compact form that keeps its
  meaning (1.2M, with the exact value a tap away), never an ellipsis.

## Report

One table, one row per break, worst first, with the fix's file and line.

| # | Severity | Field | Worst-case value | What happens | Fix |
| --- | --- | --- | --- | --- | --- |

- **Broken**: content cannot be read, an action cannot be reached, or the wrong
  data shows.
- **Ugly**: readable, but plainly wrong: a squeezed image, a badge wrapped onto
  two lines.
- **Fragile**: nothing visible yet, but one realistic change breaks it, such as
  a field with no limit or an image with no fallback.

After the table, list the **Decisions**: each break with more than one right
answer (truncate or wrap, what a missing role shows, paginate or virtualize),
one line each with a recommendation and its reason. Then list **What held up**:
the worst cases the screen already handles. It proves the probe had teeth and
marks what the next change should leave alone.

Say which findings were observed on a target, with its width and text size, and
which were inferred from code. A layout break shows in a screenshot. A check you
could not run is a named gap.

## Content that moves

This section covers movement nobody asked for. Whether to animate a change the
user did ask for is [UI motion](ui-motion.md#should-it-animate)'s call.

A shift is content that moves when nothing the user did explains it: data
arriving, an image or font loading, a banner appearing, a result landing late.
A fast machine with a warm cache hides most of them, so load each screen on a
slowed network with an empty cache, at a phone width and a wide one.

- **Motion the user asked for is not a shift.** Opening a section, expanding a
  row or adding an item moves content as the user asks. A result that lands
  late, a second after the tap, is a shift: show the pending state at its final
  size at once, then fill it.
- **Fix the cause.** Settle the size before the content lands: reserved space,
  explicit dimensions or an aspect ratio, a placeholder the size of the content,
  fixed-width digits. Never hide, fade or delay the content to cover a shift:
  the movement still happens, only later and slower.
  [UI motion](ui-motion.md#removing-motion) likewise treats a jump hidden under
  an animation as a defect of its own.
- **Look above and beside.** The report names what moved; what changed size is
  usually a neighbour above or beside it. Group by cause, since many shifted
  rows across screens often trace to one image without a size.
- **A placeholder is the real component in a loading state**, so the two cannot
  drift apart. Take the placeholder count from the page size. Keep the previous
  data on screen while new data loads, with a quiet pending sign. Never insert
  above what the user is reading unless the scroll position is held; prepending
  older chat history is the usual case.
- **Measure, then watch the recording.** Measurement misses movement; text that
  grows or shrinks in place without pushing a neighbour is the miss seen most.

Then check the shifts that come after the screen has loaded:

- A validation error pushes Submit down. Reserve the error's line.
- A label that changes, such as "Save" becoming "Saving…" or "Copy" becoming
  "Copied", resizes its button. Size the button to its widest label.
- A counter, timer, price or relative time widens as it updates.
- Selection or hover makes text bold or adds a border.
- Opening a dialog or menu shifts the content behind it.
- An endless list appends and moves what the user was reading.
- A toast, update banner or notice lands in the flow instead of over it.

Report one row per cause, worst first:

| # | Severity | Where | What moved | Cause | Fix | Before and after |
| --- | --- | --- | --- | --- | --- | --- |

- **Mis-tap**: something tappable moves while the user can tap it, so the tap
  hits the wrong target.
- **Jump**: content on screen moves and no action of the user's accounts for it.
- **Jitter**: a small or recurring twitch, such as digits changing width or a
  border that appears on selection.

On the web, [control-ui](../../control-ui/SKILL.md#cdp-capabilities)'s layout
shift inspection measures shifts, and the [web block](#web) says what it misses.
Native platforms have no layout-shift API, so the evidence there is a screen
recording on the target under a slowed network, stepped through frame by frame.
hStack has not observed that native lane. A shift you could not record is a
named gap. Third-party content you cannot fix goes in the report with what
reduces it.

## Native

API names here were checked against Apple's and Android's documentation on
2026-12-03. No recipe here has been run on a target. Where a cell says
unverified, check the consumer's toolchain first.

| Need | SwiftUI | Compose |
| --- | --- | --- |
| A fixed-size image or icon squeezed | A fixed `.frame(width:height:)` on the image | A fixed `Modifier.size` on the image |
| Text that must keep its room beside other content | `.layoutPriority(1)` on that text | `Modifier.weight(1f)` on the text column, never on the image |
| Long text pushing a trailing action out | `.lineLimit` on the text and `.fixedSize()` on the action | `maxLines` with `overflow = TextOverflow.Ellipsis` on the weighted text; the action keeps its own size |
| Middle truncation | `.truncationMode(.middle)` | `TextOverflow.MiddleEllipsis`, on a single line only: multiline text clips instead. The Compose UI release that added it is unverified |
| A number with no room | `.fixedSize(horizontal: true, vertical: false)` on the number so its neighbour wraps, or stack them at the largest sizes. `.minimumScaleFactor` comes last: it undoes the user's text size | `softWrap = false` on the number and `weight(1f)` on its neighbour, or stack them at the largest sizes. `TextAutoSize.StepBased()` on `BasicText` comes last; the release that added it is unverified |
| Digits that jitter or misalign | `.monospacedDigit()` | `fontFeatureSettings = "tnum"` in the `TextStyle` |
| Plurals | String Catalog plural variants (Vary by Plural), or a `.stringsdict` | `pluralStringResource(R.plurals.members, count, count)` over a `<plurals>` resource |
| Locale numbers and dates | `Text(value, format: .number)` and the other format styles | The platform number and date formatters, given the user's locale |
| Initials | A `Character` is a whole grapheme, so `name.first` keeps an emoji whole | A `Char` is one UTF-16 unit, so `first()` can split an emoji. `BreakIterator.getCharacterInstance()` finds graphemes; whether it keeps joined emoji whole on the target is unverified |
| An image box that holds its shape | `.aspectRatio(contentMode: .fill)` and `.clipped()` in a fixed frame, initials when loading fails | `ContentScale.Crop` in a fixed `Modifier.size` or `Modifier.aspectRatio`, initials when loading fails |
| A placeholder at the final size | `.redacted(reason: .placeholder)` on the real view | The real composable in its loading state |
| A label that changes | A `ZStack` holding every label, the inactive ones `.hidden()` | A `Box` holding every label, the inactive ones at `Modifier.alpha(0f)` with `clearAndSetSemantics {}` |
| A fixture per state | One named `#Preview` per state, or `#Preview(arguments:)` over the states (the Xcode release that added it is unverified) | `@PreviewParameter` with a `PreviewParameterProvider` that yields Demo, Worst case, Empty, One and Huge |
| The fixture in the running app | A launch argument read inside `#if DEBUG`, with the fixtures in the same block, set in the scheme or in `XCUIApplication().launchArguments` | An intent extra read by code in the `debug` source set, where the fixtures live too, so a release build compiles neither |
| The largest text size | Dynamic Type at the accessibility sizes: `.environment(\.dynamicTypeSize, .accessibility5)` in a preview, or Larger Text on the device | Text at font scale 2.0: `@Preview(fontScale = 2f)`, or `adb shell settings put system font_scale 2.0` |
| Right-to-left and pseudo-locales | The scheme's App Language set to a pseudolanguage: Double-Length (expansion), Accented and Tall (clipping), Bounded String (truncation), Right-to-Left, or Right-to-Left Pseudolanguage With Right-to-Left Strings. `.environment(\.layoutDirection, .rightToLeft)` in a preview | Turn on developer options and restart the device, set `isPseudoLocalesEnabled = true` on the debug build type, then pick `en-XA` (accented, longer) or `ar-XB` (right-to-left) in the device's languages. `@Preview(locale = "ar")` |
| The smallest width | The smallest supported device in the Simulator | `@Preview(widthDp = …)` at the smallest supported width, and an emulator of that size |
| Evidence of a shift | No layout-shift API: `xcrun simctl io booted recordVideo` under a slowed network | No layout-shift API: `adb shell screenrecord` under a slowed emulator network |

## Web

The web syntax for the rules above. Recheck each fix against the consumer's
browser targets.

Read a `?data=worst` query parameter where the fixture is chosen, behind the
bundler's development flag, so the production bundle drops the reader and the
fixtures; search the production bundle for a fixture value to confirm. Check at
320 px wide unless the product sets its own smallest width, then at its widest.
Browser zoom at 200% grows boxes along with text, so also raise the browser's
default font size, or the root font size: text in relative units grows while
boxes sized in pixels do not.

| You see | Cause | Fix |
| --- | --- | --- |
| An avatar or icon squeezed into an oval | A flex child shrinking | `flex-shrink: 0` on every fixed-size box |
| Text overflowing its box | A flex or grid child at `min-width: auto` | `min-width: 0` on the text column, `minmax(0, 1fr)` in a grid |
| An email or URL running past the edge | No break opportunity in the string | `overflow-wrap: anywhere`, which breaks only a string that cannot fit. `word-break: break-all` splits any word at the line's end, even one that would fit whole on the next line |
| A trailing action pushed off the row | The middle took the room | `min-width: 0` on the middle, `flex-shrink: 0` on the action |
| A file name that lost its extension | `text-overflow` cuts only at a line's end | Split the value and keep its end in a span that does not shrink |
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
| Text moves when it turns bold | Bold glyphs take more room | An invisible bold duplicate of the label that sets the box's width in advance |
| A card nudges when it gains a border on hover or selection | The border exists only in that state | A transparent border in every state, or an `outline`, which takes no space |
| The page slides sideways when a dialog opens or a scrollbar appears | The scrollbar's width comes and goes | `scrollbar-gutter: stable` on the root, tested with scroll bars always shown |
| A full-height section resizes while a phone scrolls | `dvh` follows the browser toolbar | `svh` for layout heights |
| A full-width block wider than the page | `100vw` counts the scrollbar's width | `width: 100%` |

Measure through [control-ui](../../control-ui/SKILL.md#cdp-capabilities):
throttle the network, disable the cache, then capture a trace with screenshots
or record the screen, since control-ui lists traces, not video. Only Chromium
browsers report layout shifts: Chrome 77 and later, and the Edge, Opera and
WebView builds on it. Firefox and Safari do not, and control-ui's measurement
cannot cover them, so check them by watching a recording. The measurement also
leaves out (web.dev and MDN compatibility data, read 2026-12-03):

- A shift within 500 ms of a tap, click or key press is marked
  `hadRecentInput` and left out of the CLS score; the entry is still reported.
  Scrolls, drags and pinch-zoom are not recent input, so shifts during them
  count. A validation error that pushes Submit down lands inside that window,
  so judge each one yourself.
- Movement by `transform` is not a shift, and neither is an element that grows
  without moving another.
- Shifts inside an iframe are not reported to the page that holds it.
- Only elements visible in the viewport count.
- Each entry names at most five moved elements, and they are what moved, not
  the cause.

Watch the recording for all of these.
