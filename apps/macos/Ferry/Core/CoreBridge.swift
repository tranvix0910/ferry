import Foundation

/// The single owner of the Rust core. Shells talk to Rust only through this actor (PLAN §5.2).
actor CoreBridge {
    static let shared = CoreBridge()

    /// Core events. `PanelModel` is the one consumer and handles them on the main actor.
    nonisolated let events: AsyncStream<CoreEvent>

    /// Nil when the store cannot be opened; throwing calls then rethrow `openError`.
    private let core: FerryCore?
    private let openError: Error?

    init() {
        let (events, sink) = AsyncStream.makeStream(of: CoreEvent.self, bufferingPolicy: .bufferingNewest(100))
        self.events = events
        do {
            core = try FerryCore(listener: EventForwarder(sink: sink))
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

    func search(_ query: String, limit: UInt32 = 1000) -> [HostSummary] {
        core?.search(query: query, filter: .all, limit: limit) ?? []
    }

    func recentHosts(limit: UInt32 = 5) -> [HostSummary] {
        core?.recentHosts(limit: limit) ?? []
    }

    func hostDetail(_ id: String) -> HostDetail? {
        core?.hostDetail(id: id)
    }

    func refresh(_ scope: RefreshScope) async throws -> ScanSummary {
        try await ready().refresh(scope: scope)
    }

    func connect(_ id: String, method: ConnectMethod?) async throws {
        try await ready().connect(id: id, method: method)
    }

    func connectCommand(_ id: String, method: ConnectMethod?) throws -> String {
        try ready().connectCommand(id: id, method: method)
    }

    func ssoLogin(_ profile: String) async throws {
        try await ready().ssoLogin(profile: profile)
    }

    func profiles() async throws -> [AwsProfile] {
        try await ready().profiles()
    }

    func setting(_ key: String) -> String? {
        (try? core?.setting(key: key)) ?? nil
    }

    func setSetting(_ key: String, _ value: String) throws {
        try ready().setSetting(key: key, value: value)
    }

    // MARK: Tunnels

    func tunnels() -> [TunnelView] {
        core?.tunnels() ?? []
    }

    func saveTunnel(_ preset: TunnelPreset) throws -> TunnelPreset {
        try ready().saveTunnel(preset: preset)
    }

    func deleteTunnel(_ id: String) throws {
        try ready().deleteTunnel(id: id)
    }

    func startTunnel(_ id: String) async throws {
        try await ready().startTunnel(id: id)
    }

    func stopTunnel(_ id: String) async throws {
        try await ready().stopTunnel(id: id)
    }

    func checkPort(_ port: UInt16) -> PortOwner? {
        core?.checkPort(port: port)
    }

    func networkChanged() {
        core?.onNetworkChange()
    }
}

/// Receives core events on Rust threads; the stream hands them to the main actor.
private final class EventForwarder: EventListener {
    let sink: AsyncStream<CoreEvent>.Continuation

    init(sink: AsyncStream<CoreEvent>.Continuation) {
        self.sink = sink
    }

    func onEvent(event: CoreEvent) {
        sink.yield(event)
    }
}
