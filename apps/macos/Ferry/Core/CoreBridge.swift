import Foundation

/// The single owner of the Rust core. Shells talk to Rust only through this actor (PLAN §5.2).
actor CoreBridge {
    static let shared = CoreBridge()

    /// Nil when the store cannot be opened; calls then throw `openError`.
    private let core: FerryCore?
    private let openError: Error?

    init() {
        do {
            core = try FerryCore(listener: EventForwarder())
            openError = nil
        } catch {
            core = nil
            openError = error
        }
    }

    private func ready() throws -> FerryCore {
        guard let core else { throw openError ?? CancellationError() }
        return core
    }

    func hello(_ name: String) throws -> String {
        try ready().hello(name: name)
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
