import Foundation

/// The single owner of the Rust core. Shells talk to Rust only through this actor (PLAN §5.2).
actor CoreBridge {
    static let shared = CoreBridge()

    private let core = FerryCore(listener: EventForwarder())

    func hello(_ name: String) throws -> String {
        try core.hello(name: name)
    }
}

/// Receives core events on Rust threads and hops to the main actor.
private final class EventForwarder: EventListener {
    func onEvent(event: CoreEvent) {
        Task { @MainActor in
            // M1: route HostsChanged / Error into the panel model.
            _ = event
        }
    }
}
