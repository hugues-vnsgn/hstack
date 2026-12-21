# Android lifecycle and Compose

Keep screen work in its lifecycle owner. With the consumer's supported AndroidX
Lifecycle version, collect UI flows with collectAsStateWithLifecycle or
repeatOnLifecycle. A ViewModel can survive configuration changes but not process
death. Preserve only the minimal restorable input through the project's saved
state mechanism and reconstruct derived state. Test both recreation and process
restoration when affected. See [lifecycle collection](https://developer.android.com/topic/libraries/architecture/lifecycle)
and [state saving](https://developer.android.com/develop/ui/compose/state-saving).

Keep composable evaluation free of work with external effects. Choose
LaunchedEffect keys for restart and cancellation, rememberUpdatedState for a
current callback in a retained effect, and DisposableEffect for paired cleanup.
Composition lifetime and Android foreground lifetime differ. Select both
explicitly when an operation must stop in the background.
See [Compose effects](https://developer.android.com/develop/ui/compose/side-effects).

Check state hoisting, stable item identity, duplicate collectors and stale retry
results. Move blocking work off the main dispatcher at the owning dependency.
Verify affected navigation and back behavior, keyboard and focus, TalkBack
semantics and large font scale on the Android target. Use the existing unit seam
for transitions and platform tests for lifecycle or native ownership behavior.
AndroidX APIs and experimental annotations must match installed versions.

For motion and gestures, apply [UI motion](../../hugues-mode/references/ui-motion.md)
first. Compose animates with `spring` by default. An animation retargeted in
flight continues from the current value and velocity, while a `tween` runs on a
fixed duration. For a drag, hold the position in an `Animatable`. Call `stop()`
on touch down, `snapTo` the pointer during the drag and feed each position to a
`VelocityTracker`. On release, project the end with
`splineBasedDecay(...).calculateTargetValue`, then settle with
`animateTo(target, initialVelocity = velocity)` or fling away with
`animateDecay`. See [gesture animation](https://developer.android.com/develop/ui/compose/animation/advanced).
Compose scales animation time through `MotionDurationScale`, where 0 ends the
motion on the next frame. On androidx-main, `WindowRecomposer.android.kt` reads
the device's `Settings.Global.ANIMATOR_DURATION_SCALE` into that scale. An older
Compose may not, so check the consumer's version, observe the change with
animation scale 0 on the Android target, and keep the state change visible.
