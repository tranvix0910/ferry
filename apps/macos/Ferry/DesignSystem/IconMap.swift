import SwiftUI

/// Mirrors ferry_core::icons::IconKey. Source of truth: design/icon-map.md.
enum IconKey: CaseIterable {
    case host, hostEc2, hostSsh, hostManual, terminal, files, tunnel, tunnelUp, tunnelDown
    case favorite, group, recent, refresh, settings, warning, error, power, copy, console, key

    /// SF Symbol name. `filled` selects the active variant where one exists.
    func symbol(filled: Bool = false) -> String {
        switch self {
        case .host: "server.rack"
        case .hostEc2: "cloud"
        case .hostSsh: "terminal"
        case .hostManual: "desktopcomputer"
        case .terminal: "apple.terminal"
        case .files: "externaldrive"
        case .tunnel: "point.3.connected.trianglepath.dotted"
        case .tunnelUp: "bolt.horizontal.circle.fill"
        case .tunnelDown: "bolt.horizontal.circle"
        case .favorite: filled ? "star.fill" : "star"
        case .group: "folder"
        case .recent: "clock.arrow.circlepath"
        case .refresh: "arrow.clockwise"
        case .settings: "gearshape"
        case .warning: "exclamationmark.triangle"
        case .error: "xmark.octagon"
        case .power: "power"
        case .copy: "doc.on.doc"
        case .console: "safari"
        case .key: "key"
        }
    }
}

extension Image {
    init(icon: IconKey, filled: Bool = false) {
        self.init(systemName: icon.symbol(filled: filled))
    }
}
