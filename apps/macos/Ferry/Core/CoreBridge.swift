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

    func ssoLoginNative(_ profile: String) async throws {
        try await ready().ssoLoginNative(profile: profile)
    }

    // MARK: Library (favorites, groups, manual hosts, export)

    func favorites() -> [String] {
        (try? core?.favorites()) ?? []
    }

    func toggleFavorite(_ id: String) throws -> Bool {
        try ready().toggleFavorite(id: id)
    }

    func groups() -> [Group] {
        (try? core?.groups()) ?? []
    }

    func createGroup(_ name: String) throws -> Group {
        try ready().createGroup(name: name)
    }

    func renameGroup(_ id: String, _ name: String) throws {
        try ready().renameGroup(id: id, name: name)
    }

    func deleteGroup(_ id: String) throws {
        try ready().deleteGroup(id: id)
    }

    func setMember(_ groupID: String, _ hostID: String, _ member: Bool) throws {
        if member {
            try ready().addToGroup(groupId: groupID, hostId: hostID)
        } else {
            try ready().removeFromGroup(groupId: groupID, hostId: hostID)
        }
    }

    func manualHosts() -> [ManualHost] {
        (try? core?.manualHosts()) ?? []
    }

    func saveManualHost(_ host: ManualHost) throws -> ManualHost {
        try ready().saveManualHost(host: host)
    }

    func deleteManualHost(_ id: String) throws {
        try ready().deleteManualHost(id: id)
    }

    func exportConfig() throws -> String {
        try ready().exportConfig()
    }

    func importConfig(_ json: String, merge: Bool) throws {
        try ready().importConfig(json: json, merge: merge)
    }

    // MARK: Power and console

    func powerPlan(_ id: String, _ action: PowerAction) throws -> PowerPlan {
        try ready().powerPlan(id: id, action: action)
    }

    func powerExecute(_ token: String, typedName: String?) async throws {
        try await ready().powerExecute(planToken: token, typedName: typedName)
    }

    func consoleUrl(_ id: String) -> String? {
        (try? core?.consoleUrl(id: id)) ?? nil
    }

    func profiles() async throws -> [AwsProfile] {
        try await ready().profiles()
    }

    // MARK: Profile editing and the in-app terminal

    func createSsoProfile(_ input: SsoProfileInput) throws {
        try ready().createSsoProfile(input: input)
    }

    func createKeyProfile(_ input: KeyProfileInput) throws {
        try ready().createKeyProfile(input: input)
    }

    func deleteProfile(_ name: String) throws -> Bool {
        try ready().deleteProfile(name: name)
    }

    func profileSwitchCommand(_ profile: String?, shell: ShellFlavor) throws -> String {
        try ready().profileSwitchCommand(profile: profile, shell: shell)
    }

    func connectArgv(_ id: String, method: ConnectMethod?, tab: String) throws -> [String] {
        try ready().connectArgv(id: id, method: method, tab: tab)
    }

    func sshSettings(_ id: String) throws -> SshSettings {
        try ready().sshSettings(id: id)
    }

    func setSshSettings(_ id: String, user: String, auth: SshAuth, identityFile: String?) throws {
        try ready().setSshSettings(id: id, user: user, auth: auth, identityFile: identityFile)
    }

    func muxArgv(_ id: String, tab: String, _ op: MuxOp) throws -> [String] {
        try ready().muxArgv(id: id, tab: tab, op: op)
    }

    /// Connects over SSH; the session then talks to the host directly, not through this actor.
    func sftpOpen(_ id: String) async throws -> SftpSession {
        try await ready().sftpOpen(id: id)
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

    /// Quit: stops every tunnel (graceful, 3 s, force) and waits for an in-flight refresh.
    func shutdown() async {
        await core?.shutdown()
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
