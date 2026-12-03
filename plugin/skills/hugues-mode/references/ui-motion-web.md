# Web motion

Before pasting this reference into a prompt or the evidence store, resolve its
relative links to absolute installed paths from this file's directory.

This is the web syntax for [UI motion](ui-motion.md). Read that first; its gates,
bands and rubric apply unchanged. Each library value below names its source and
the version or date it was read. Recheck it against the version the consumer has
installed before relying on it.

## Cheapest tool first

Take the first tool that does the job.

1. A CSS transition, for state changes and anything triggered rapidly, because a
   transition retargets from its current value.
2. `@starting-style`, for an entrance without script. Check browser support for
   the consumer's targets first.
3. A CSS animation, for a predetermined sequence or a loop. It restarts when
   triggered again, so keep it off rapid triggers.
4. The Web Animations API (`element.animate()`), for programmatic motion with
   CSS-grade performance and no library.
5. The Motion library (motion.dev), for springs, layout animation, exit
   animation and gestures.

Prefer the codebase's component library for a sheet, drawer, menu or toast
before building one.

## Properties

- Animate `transform`, `opacity`, `filter` and `clip-path`. Browsers can run
  them on the compositor. `transform` and `opacity` are safe everywhere, and
  `filter` and `clip-path` vary by browser (motion.dev performance guide, read
  2026-12-03).
- Never write `transition: all`. List the exact properties.
- Move by `translate()` with a percentage of the element's own size where that
  is the intent, not by hard-coded pixels.
- Set `transform-origin` to the trigger's side for an anchored popover. Many
  component libraries expose the trigger's origin as a CSS variable.
- Add `will-change` last, only after a recording shows a problem it fixes, on
  the animating element alone, and remove it when the motion ends. MDN calls it
  a last resort.
- Gate hover motion behind `@media (hover: hover) and (pointer: fine)` so touch
  screens do not get stuck hover states.
- Give `@media (prefers-reduced-motion: reduce)` an opacity-only variant with
  the same timing.
- Easing tokens, when the codebase has none: `cubic-bezier(0.23, 1, 0.32, 1)`
  for ease-out and `cubic-bezier(0.77, 0, 0.175, 1)` for ease-in-out. Vaul's
  sheet curve is `cubic-bezier(0.32, 0.72, 0, 1)` over 0.5 s
  (`TRANSITIONS` in Vaul's `src/constants.ts` on GitHub, read 2026-12-03,
  release not pinned).

## Per-frame values

- Write values that change every frame (pointer position, drag offset, scroll
  progress) to a ref and the element's style, or to a Motion value. Never to
  React state, which re-renders the tree every frame.
- Do not drive a child's transform through a custom property set on a large
  container every frame. It restyles every descendant. Set the transform on the
  element, or register the property with `@property` and `inherits: false`.
- During a drag, call `setPointerCapture`, ignore extra pointers once the drag
  has started, and set `touch-action` to the axis the browser should keep: a
  vertical drag sets `touch-action: pan-x`.

## Motion

Values from the motion.dev documentation and the Motion changelog, read
2026-12-03, latest release 14.14.0.

- Put `<MotionConfig reducedMotion="user">` at the app root. With the user's
  reduced-motion setting on, it disables transform and layout animations and
  keeps opacity and color. Its default is `"never"`.
- **A spring that must carry gesture velocity uses `visualDuration` and
  `bounce`, never `duration`.** A spring set with `duration` lasts exactly that
  long, starts from rest and ignores `velocity`; since 12.34.3 velocity is never
  transferred to it. A `visualDuration` spring (11.12.0 and later) takes in the
  velocity of the animation or gesture it interrupts. An explicit `velocity`
  next to `visualDuration` and `bounce` is honored from 14.12.0. Stiffness,
  damping and mass are the other velocity-aware choice.
- Keep `bounce` between 0.1 and 0.3, and only after a drag. Use 0 otherwise.
- `dragMomentum` defaults to `true`. Set it to `false` when `onDragEnd` hands
  the release to its own spring. `dragElastic` defaults to 0.5. Lower is a
  stiffer rubber band.
- Motion runs eligible animations through the Web Animations API, so they keep
  running while the main thread is busy (motion.dev, read 2026-12-03).

A drag-to-dismiss release:

```tsx
onDragEnd={(event, info) => {
  if (info.offset.y > dismissDistance || info.velocity.y > dismissVelocity) dismiss();
  else animate(y, 0, { type: "spring", visualDuration: 0.3, bounce: 0, velocity: info.velocity.y });
}}
```

Express `dismissVelocity` in the unit `info.velocity` reports. Vaul, for
comparison, dismisses at 25% of the drawer's visible size (`closeThreshold`,
default 0.25) or at a release faster than 0.4 px/ms (`VELOCITY_THRESHOLD`), from
the same Vaul source as the curve above.

## Jank

The causes in [UI motion](ui-motion.md#jank) map to these on the web.

| Symptom | Cause | Fix |
| --- | --- | --- |
| Stutters while it moves | `width`, `height`, `top`, `left`, `margin` or `padding` animated | `scale()` and `translate()` |
| Drops frames only while loading or navigating | Script-driven frames on a busy main thread | A CSS transition, a CSS animation or the Web Animations API on compositor properties |
| A drag lags more as the list grows | A custom property on the container updated every frame | Write `transform` on the dragged element |
| React re-renders every frame | `setState` on each pointer move or frame | A ref and `element.style`, or a Motion value |
| A blur lags in one browser | A large animated `filter: blur()` | A smaller radius, measured in that browser |
| A 1 px shift where motion starts or ends | A layer promoted at the handoff (unverified) | `will-change: transform` on that element, once the shift is seen |
| Properties you did not choose animate | `transition: all` | List the properties |

Confirm with a recording: the DevTools Performance panel for dropped frames and
long tasks, and the Animations panel for slowed playback. CPU throttling models a
slow CPU, not a weak GPU.
