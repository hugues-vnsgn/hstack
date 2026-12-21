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
  a last resort. The one exception is the 1 px shift in the jank table below,
  where it stays on that element while it can animate.
- Gate hover motion behind `@media (hover: hover) and (pointer: fine)` so touch
  screens do not get stuck hover states.
- Give `@media (prefers-reduced-motion: reduce)` an opacity-only variant with
  the same timing.
- Easing tokens, when the codebase has none: `cubic-bezier(0.23, 1, 0.32, 1)`
  for ease-out and `cubic-bezier(0.77, 0, 0.175, 1)` for ease-in-out. Vaul's
  sheet curve is `cubic-bezier(0.32, 0.72, 0, 1)` over 0.5 s
  (`TRANSITIONS` in `src/constants.ts`, Vaul v1.1.2).

## Per-frame values

- Write values that change every frame (pointer position, drag offset, scroll
  progress) to a ref and the element's style, or to a Motion value. Never to
  React state, which re-renders the tree every frame.
- Do not drive a child's transform through a custom property set on a large
  container every frame. It restyles every descendant. Set the transform on the
  element. Registering the property with `@property` and `inherits: false`, and
  setting it on the element that reads it, may also narrow the restyle
  (unverified here).
- During a drag, call `setPointerCapture`, ignore extra pointers once the drag
  has started, and set `touch-action` to the axis the browser should keep: a
  vertical drag sets `touch-action: pan-x`.

## Motion

Values from the motion.dev documentation, the Motion changelog and Motion's
source, read 2026-12-03, latest release 14.14.0.

- Put `<MotionConfig reducedMotion="user">` at the app root. With the user's
  reduced-motion setting on, it disables transform and layout animations in
  `motion` components and keeps opacity and color. Its default is `"never"`.
- **A spring that must carry gesture velocity uses `visualDuration` and
  `bounce` on Motion 14.12.0 or later, never `duration`.** Check the installed
  version first. A spring set with `duration` lasts exactly that long and starts
  from rest. Motion treats a spring with `duration` or `bounce` as time-defined,
  and from 12.34.3 a time-defined spring got no velocity, so a `visualDuration`
  and `bounce` spring started from rest through 14.11.1. From 14.12.0 it takes
  both inherited and explicit velocity. Below 14.12.0, use `stiffness`,
  `damping` and `mass` for a spring that carries velocity.
- Always set `bounce`, 0 included. A `visualDuration` given without `bounce`
  is skipped, and the spring runs Motion's default physics (Motion's plan 030;
  no release with a fix was found).
- Keep `bounce` between 0.1 and 0.3, and only after a drag. Use 0 otherwise.
  The range is the source's taste, not a Motion default.
- `dragMomentum` defaults to `true`. Set it to `false` when `onDragEnd` hands
  the release to its own spring. `dragElastic` defaults to 0.5. Lower is a
  stiffer rubber band.
- Motion runs eligible animations through the Web Animations API, so they keep
  running while the main thread is busy (motion.dev, read 2026-12-03). A spring
  that animates a Motion value after a drag is not one of them. It runs on the
  main thread.

A drag-to-dismiss sheet, for Motion 14.12.0 or later. Moving back toward the
start at release cancels, even past the distance. `MotionConfig` documents its reduced-motion policy for
`motion` components, not for an imperative `animate()` call, so the release
checks the setting itself.

```tsx
const y = useMotionValue(0);
const reduceMotion = useReducedMotion();

<motion.div
  drag="y"
  dragMomentum={false}
  style={{ y }}
  onDragEnd={(event, info) => {
    const goingBack = info.velocity.y < 0;
    if (!goingBack && (info.offset.y > dismissDistance || info.velocity.y > dismissVelocity)) dismiss();
    else if (reduceMotion) animate(y, 0, { type: "tween", ease: "easeOut", duration: 0.15 });
    else animate(y, 0, { type: "spring", visualDuration: 0.3, bounce: 0, velocity: info.velocity.y });
  }}
/>
```

Set `dismissVelocity` in px/s. `info.velocity` is the pointer's speed over
roughly the last 100 ms, and Motion's `PanSession` divides by seconds, although
its type comment says px/ms. Vaul v1.1.2, for comparison, dismisses at 25% of
the drawer's visible size (`closeThreshold`, default 0.25) or at a drag faster
than 0.4 px/ms (`VELOCITY_THRESHOLD`). Vaul's figure is the distance moved over
the time since pointer down (`src/index.tsx`), an average over the whole drag,
not a release speed. 0.4 px/ms is 400 px/s, so a check of
`info.velocity.y > 0.4` would dismiss on almost any touch.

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
