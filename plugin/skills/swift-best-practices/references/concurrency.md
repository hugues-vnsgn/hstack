# Swift concurrency

The baseline already inspects each target's language mode, strict-concurrency
level, default actor isolation and upcoming features. Change isolation or
concurrency build settings only when the project already uses them or the owner
asks. Default isolation and NonisolatedNonsendingByDefault move where existing
code runs, so turning either on is a behavior change, not a cleanup.

Add concurrency only as far as a stated reason requires. Start with synchronous
code on the main actor. Use `async` to wait on latency the SDK already offloads,
such as network or disk. On Swift 6.2 or later, mark your own expensive work
`@concurrent` after a profile shows the hang. Move state to a dedicated actor
only when main-actor state forces constant hops. A child task for trivial work
costs more than it saves. See [async function isolation](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0461-async-function-isolation.md).

Main-actor default isolation suits app and UI targets. Never give it to a
library: library APIs stay `nonisolated` so the client decides where work runs.
In a target that already defaults to the main actor, declare `nonisolated`
where code must be callable from any actor, and `@concurrent` where it must
leave the caller's actor. See
[default actor isolation](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0466-control-default-actor-isolation.md).

For a data-race diagnostic, try these fixes in order and stop at the first that
holds:

1. Stop sharing. Give each task its own instance, or finish every mutation
   before sending a non-Sendable value and never touch it again.
2. Make the shared data a Sendable value type, so sharing becomes copying.
3. Isolate it to the main actor or to an actor that owns it.
4. Only then guard it with `Mutex` or `Atomic` from Synchronization, held in a
   `let`, or claim `@unchecked Sendable` over real internal synchronization.
   Check `Mutex` and `Atomic` against the baseline's Availability row.

For a global or static variable, prefer a `let`, then a global actor such as
`@MainActor`, then a `let` holding a `Mutex`. Use `nonisolated(unsafe)` last,
only behind external synchronization, with a comment saying which. See
[common problems](https://www.swift.org/migration/documentation/swift-6-concurrency-migration-guide/commonproblems).

A legacy delegate protocol has no isolation, so a main-actor class cannot
conform to it as written. If you own the protocol, declare its real isolation.
Otherwise confirm in the API's documentation that callbacks arrive on the main
thread, then use a `nonisolated` witness that enters `MainActor.assumeIsolated`
or a `@preconcurrency` conformance. `MainActor.assumeIsolated` always traps on
the wrong executor instead of racing. A `@preconcurrency` conformance traps only
in the Swift 6 language mode; in Swift 5 mode it adds no check, so prefer the
`assumeIsolated` witness there. When delivery is off the main thread, hop to
the main actor explicitly. A `@preconcurrency import` of a module that has not
adopted concurrency turns Sendable errors about its types into warnings or hides
them, depending on the language mode; remove it once the module adopts
concurrency.
See [incremental adoption](https://www.swift.org/migration/documentation/swift-6-concurrency-migration-guide/incrementaladoption).

```swift
protocol ChannelDelegate: AnyObject {  // a legacy protocol with no isolation
    func channelDidReceive(_ message: String)
}

@MainActor
final class InboxModel: @preconcurrency ChannelDelegate {
    private(set) var messages: [String] = []
    func channelDidReceive(_ message: String) { messages.append(message) }
}

@MainActor
final class BadgeModel: ChannelDelegate {
    private(set) var unread = 0
    nonisolated func channelDidReceive(_ message: String) {
        MainActor.assumeIsolated { unread += 1 }
    }
}
```

SwiftUI views are main-actor isolated, but a closure whose parameter type is
`@Sendable` can run off the main actor: the `visualEffect` effect and the
`onGeometryChange` transform, though not its action. `Shape` and `Layout` are
nonisolated Sendable protocols, so their methods can run off the main actor
too. Check the signature in the deployed SDK. Copy the value the closure needs
into its capture list instead of capturing `self`. See [visualEffect](https://developer.apple.com/documentation/swiftui/view/visualeffect(_:)).

```swift
import SwiftUI

struct PulseView: View {
    @State private var isPulsing = false

    var body: some View {
        Circle()
            .visualEffect { [isPulsing] content, _ in  // copy the value, not self
                content.blur(radius: isPulsing ? 2 : 0)
            }
            .onTapGesture { isPulsing.toggle() }
    }
}
```

A migration changes settings, so it starts only when the owner asks for it.
Migrate to the Swift 6 language mode one module at a time. Starting from the
outermost module, the one nothing else depends on, is usually easiest because
its changes stay local. Root causes such as unsafe global state and types that
should be Sendable often sit in dependencies you own: fix those first, even
though they are outside the module. Stay in Swift 5 mode while you enable one
upcoming concurrency feature at a time, then complete checking, so problems
surface as warnings. Then switch that module's language mode and move to the
next. Keep refactors out of the migration change. See the
[migration strategy](https://www.swift.org/migration/documentation/swift-6-concurrency-migration-guide/migrationstrategy).

Interleaved tasks interleave their log lines. Log through `Logger` with a
subsystem and category. Give each operation an identifier at its start and put
it in every message for that operation, so one failure can be filtered from a
device log. The system redacts dynamic strings and objects by default. Mark the
identifier `privacy: .public` only when it is random and holds no personal
data. See [Logger](https://developer.apple.com/documentation/os/logger) and
[log privacy](https://developer.apple.com/documentation/os/generating-log-messages-from-your-code).
