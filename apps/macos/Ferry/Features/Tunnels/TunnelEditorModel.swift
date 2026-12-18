import Foundation
import Observation

/// Draft state for the Create/Edit Tunnel sheet. Validation here mirrors the core's; the core has the final say.
@MainActor @Observable
final class TunnelEditorModel {
    let isNew: Bool
    var name: String
    private(set) var via: HostSummary?
    var method: TunnelMethod
    var localPort: String {
        didSet { if localPort != oldValue { checkPort() } }
    }
    var remoteHost: String
    var remotePort: String
    var autoReconnect: Bool
    var startOnLaunch: Bool
    var hostQuery = "" {
        didSet { if hostQuery != oldValue { searchHosts() } }
    }
    private(set) var hostResults: [HostSummary] = []
    private(set) var portOwner: PortOwner?
    private(set) var error: String?
    private(set) var saving = false

    private let original: TunnelPreset?
    /// The edited tunnel is running, so its own process holds its port.
    private let running: Bool
    private let tunnels: TunnelsModel
    private var portTask: Task<Void, Never>?
    private var searchTask: Task<Void, Never>?

    init(tunnels: TunnelsModel, editing view: TunnelView? = nil) {
        self.tunnels = tunnels
        let p = view?.preset
        original = p
        running = view?.status.isRunning ?? false
        isNew = p == nil
        name = p?.name ?? ""
        via = p.flatMap { tunnels.hosts[$0.viaHostId] }
        method = p?.method ?? .ssm
        localPort = p.map { String($0.localPort) } ?? ""
        remoteHost = p?.remoteHost ?? ""
        remotePort = p.map { String($0.remotePort) } ?? ""
        autoReconnect = p?.autoReconnect ?? true
        startOnLaunch = p?.startOnLaunch ?? false
        searchHosts()
    }

    var viaName: String? { via?.name ?? original.map { tunnels.hostName($0.viaHostId) } }

    var localPortValue: UInt16? { Self.port(localPort) }
    var remotePortValue: UInt16? { Self.port(remotePort) }

    var canSave: Bool {
        !name.trimmingCharacters(in: .whitespaces).isEmpty && (via != nil || original != nil)
            && localPortValue != nil && remotePortValue != nil && !saving
    }

    /// Picks the via host and defaults the method from it: SSM when the agent is online, else SSH.
    func choose(_ host: HostSummary) {
        via = host
        method = host.kind == .ec2 && host.ssm == .online ? .ssm : .ssh
        hostQuery = ""
    }

    func clearHost() { via = nil }

    /// Saves through the core. Returns true when the sheet can close.
    func save() async -> Bool {
        guard canSave, let local = localPortValue, let remote = remotePortValue else { return false }
        saving = true
        defer { saving = false }
        let trimmed = remoteHost.trimmingCharacters(in: .whitespaces)
        let preset = TunnelPreset(
            id: original?.id ?? "", name: name.trimmingCharacters(in: .whitespaces),
            viaHostId: via?.id ?? original?.viaHostId ?? "", method: method, localPort: local,
            remoteHost: trimmed.isEmpty ? nil : trimmed, remotePort: remote,
            autoReconnect: autoReconnect, startOnLaunch: startOnLaunch)
        do {
            _ = try await tunnels.save(preset)
            return true
        } catch {
            self.error = errorMessage(error)
            return false
        }
    }

    static func port(_ text: String) -> UInt16? {
        guard let n = UInt16(text.trimmingCharacters(in: .whitespaces)), n > 0 else { return nil }
        return n
    }

    /// Checks the local port after a short pause in typing.
    private func checkPort() {
        portTask?.cancel()
        guard let port = localPortValue, !(running && port == original?.localPort) else {
            portOwner = nil
            return
        }
        portTask = Task {
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled else { return }
            let owner = await tunnels.portOwner(port)
            if !Task.isCancelled { portOwner = owner }
        }
    }

    private func searchHosts() {
        searchTask?.cancel()
        let query = hostQuery
        searchTask = Task {
            if let found = await tunnels.hostSearch(query), !Task.isCancelled { hostResults = found }
        }
    }
}

#if DEBUG
extension TunnelEditorModel {
    /// Editor for the first sample tunnel with a port conflict on 5433.
    static func sample() -> TunnelEditorModel {
        let tunnels = TunnelsModel.sample()
        var view = SampleData.tunnels[0]
        view.status = .stopped
        let m = TunnelEditorModel(tunnels: tunnels, editing: view)
        m.portOwner = PortOwner(pid: 4120, name: "postgres")
        m.hostResults = Array(SampleData.hosts.prefix(4))
        return m
    }
}
#endif
