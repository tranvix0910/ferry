import Foundation
import Observation
import SwiftUI

/// Notifications worth sending for a tunnel status change (#31).
enum TunnelAlert: Equatable {
    case failed(kind: String, detail: String)
    case reconnected
}

/// Tunnel presets and their live status. `PanelModel` feeds it core events; views never call the core.
@MainActor @Observable
final class TunnelsModel {
    private(set) var tunnels: [TunnelView] = []
    /// Short-lived error from the last action, shown under the list.
    private(set) var notice: String?
    /// Ids of tunnels toggled on or off and not yet confirmed by the core.
    private(set) var pending: Set<String> = []
    /// Host id -> host, for "via <host>" and the editor's method default.
    private(set) var hosts: [String: HostSummary] = [:]

    private let bridge: CoreBridge?
    /// Tunnels that failed or retried since they were last up, so the next Up counts as "reconnected".
    private var troubled: Set<String> = []

    init(bridge: CoreBridge?) {
        self.bridge = bridge
    }

    /// Running or failed tunnels, for the panel's Active Tunnels section.
    var active: [TunnelView] { tunnels.filter { $0.status != .stopped } }

    var menuBarIcon: String {
        if tunnels.contains(where: { if case .failed = $0.status { true } else { false } }) { return "MenuBarIcon-error" }
        return tunnels.contains { $0.status.isRunning } ? "MenuBarIcon-active" : "MenuBarIcon"
    }

    func load() async {
        guard let bridge else { return }
        tunnels = await bridge.tunnels()
        hosts = Dictionary(await bridge.search("").map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
    }

    /// Display name of a tunnel's via host; the raw id's last part if the host left the cache.
    func hostName(_ id: String) -> String {
        hosts[id]?.name ?? String(id.split(separator: ":").last ?? Substring(id))
    }

    /// Applies a `TunnelChanged` event and returns the notification it deserves, if any.
    @discardableResult
    func apply(_ view: TunnelView) -> TunnelAlert? {
        let id = view.preset.id
        pending.remove(id)
        let previous = tunnel(id)?.status
        if let i = tunnels.firstIndex(where: { $0.preset.id == id }) {
            tunnels[i] = view
        } else {
            tunnels.append(view)
        }
        switch view.status {
        case let .failed(kind, detail):
            troubled.insert(id)
            if case .failed = previous { return nil } // same failure re-sent
            return .failed(kind: kind, detail: detail)
        case .reconnecting:
            troubled.insert(id)
        case .up:
            if troubled.remove(id) != nil { return .reconnected }
        case .stopped:
            troubled.remove(id)
        case .starting:
            break
        }
        return nil
    }

    func tunnel(_ id: String) -> TunnelView? { tunnels.first { $0.preset.id == id } }

    // MARK: Actions

    func setRunning(_ id: String, _ on: Bool) {
        guard let bridge else { return }
        pending.insert(id)
        Task {
            do {
                if on { try await bridge.startTunnel(id) } else { try await bridge.stopTunnel(id) }
            } catch {
                pending.remove(id)
                show(errorMessage(error))
            }
        }
    }

    /// Saves the preset and returns it with its id, or throws the core's validation error.
    func save(_ preset: TunnelPreset) async throws -> TunnelPreset {
        guard let bridge else { return preset }
        let saved = try await bridge.saveTunnel(preset)
        await load()
        return saved
    }

    func delete(_ id: String) async {
        guard let bridge else { return }
        do {
            try await bridge.deleteTunnel(id)
            tunnels.removeAll { $0.preset.id == id }
        } catch {
            show(errorMessage(error))
        }
    }

    /// The process that owns `port`, or nil when it is free.
    func portOwner(_ port: UInt16) async -> PortOwner? {
        await bridge?.checkPort(port)
    }

    /// Nil without a core (previews), so sample results stay.
    func hostSearch(_ query: String) async -> [HostSummary]? {
        await bridge?.search(query, limit: 8)
    }

    private func show(_ message: String) {
        notice = message
        Task {
            try? await Task.sleep(for: .seconds(5))
            if notice == message { notice = nil }
        }
    }
}

// MARK: Copy

extension TunnelPreset {
    /// `localhost:5433 → db.internal:5432 via bastion`.
    func route(via host: String) -> String {
        String(localized: "localhost:\(String(localPort)) → \(remoteHost ?? host):\(String(remotePort)) via \(host)")
    }
}

extension TunnelStatus {
    /// Starting, up or retrying: the toggle shows on.
    var isRunning: Bool {
        switch self {
        case .starting, .up, .reconnecting: true
        case .stopped, .failed: false
        }
    }

    func title(now: Date = .now) -> String {
        switch self {
        case .stopped: String(localized: "Stopped")
        case .starting: String(localized: "Starting")
        case let .up(since):
            Self.upTitle(seconds: max(0, Int(now.timeIntervalSince1970) - Int(since)))
        case let .reconnecting(attempt, next):
            String(localized: "Reconnecting in \(next)s (attempt \(attempt))")
        case let .failed(kind, detail):
            String(localized: "Failed: \(Self.reason(kind: kind, detail: detail))")
        }
    }

    private static func upTitle(seconds: Int) -> String {
        guard seconds >= 60 else { return String(localized: "Up") }
        let units: Set<Duration.UnitsFormatStyle.Unit> = [.days, .hours, .minutes]
        let span = Duration.seconds(seconds).formatted(.units(allowed: units, width: .narrow, maximumUnitCount: 2))
        return String(localized: "Up for \(span)")
    }

    var symbol: String {
        switch self {
        case .stopped: IconKey.tunnelDown.symbol()
        case .starting: "circle.dotted"
        case .up: IconKey.tunnelUp.symbol()
        case .reconnecting: "arrow.triangle.2.circlepath"
        case .failed: "exclamationmark.triangle.fill"
        }
    }

    var tint: Color {
        switch self {
        case .stopped: .secondary
        case .starting, .reconnecting: .orange
        case .up: .green
        case .failed: .red
        }
    }

    /// Short English reason for a failure kind from the core.
    static func reason(kind: String, detail: String) -> String {
        switch kind {
        case "PortInUse": String(localized: "local port in use")
        case "SsoExpired": String(localized: "SSO session expired")
        case "Auth": String(localized: "SSH authentication failed")
        case "HostKey": String(localized: "host key changed")
        case "AccessDenied", "AccessDeniedException": String(localized: "access denied")
        case "TargetNotConnected": String(localized: "host not connected to SSM")
        case "MissingBinary": String(localized: "\(detail) not found")
        case "Invalid": String(localized: "invalid preset")
        case "Exited": String(localized: "connection closed")
        default: String(localized: "AWS error \(kind)")
        }
    }
}

#if DEBUG
extension TunnelsModel {
    static func sample() -> TunnelsModel {
        let m = TunnelsModel(bridge: nil)
        m.replace(with: SampleData.tunnels)
        return m
    }

    func replace(with tunnels: [TunnelView]) {
        self.tunnels = tunnels
        hosts = Dictionary(SampleData.hosts.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
    }
}
#endif
