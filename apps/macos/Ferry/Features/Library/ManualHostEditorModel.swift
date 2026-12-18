import Foundation
import Observation

/// Draft for the Add Host / Edit Host sheet. Field checks mirror the core's (`check_manual`); the core has the final say.
@MainActor @Observable
final class ManualHostEditorModel: Identifiable {
    enum Field: Hashable { case name, hostname, user, port, identity }

    let isNew: Bool
    var name: String
    var hostname: String
    var user: String
    var port: String
    var identity: String
    /// Fields the user has left at least once; messages show only for those (or after Save).
    var touched: Set<Field> = []
    private(set) var error: String?
    private(set) var saving = false

    private let hostID: String
    private let save: (ManualHost) async throws -> Void

    init(editing host: ManualHost? = nil, save: @escaping (ManualHost) async throws -> Void) {
        isNew = host == nil
        hostID = host?.id ?? ""
        name = host?.name ?? ""
        hostname = host?.hostname ?? ""
        user = host?.user ?? ""
        port = host.map { String($0.port) } ?? "22"
        identity = host?.identity ?? ""
        self.save = save
    }

    /// The validation message for a field, nil when it is fine.
    func message(_ field: Field) -> String? {
        switch field {
        case .name:
            trimmed(name).isEmpty ? String(localized: "Enter a name.") : nil
        case .hostname:
            Self.argProblem(trimmed(hostname), empty: String(localized: "Enter a hostname or IP address."))
        case .user:
            trimmed(user).isEmpty ? nil : Self.argProblem(trimmed(user), empty: nil)
                ?? (trimmed(user).contains("@") ? String(localized: "Leave out the @ and hostname.") : nil)
        case .port:
            TunnelEditorModel.port(port) == nil ? String(localized: "Enter a port from 1 to 65535.") : nil
        case .identity:
            trimmed(identity).isEmpty || trimmed(identity).hasPrefix("/")
                ? nil : String(localized: "Enter an absolute path, e.g. /Users/me/.ssh/id_ed25519.")
        }
    }

    func visibleMessage(_ field: Field) -> String? {
        touched.contains(field) ? message(field) : nil
    }

    var isValid: Bool {
        [Field.name, .hostname, .user, .port, .identity].allSatisfy { message($0) == nil }
    }

    /// Returns true when the sheet can close.
    func commit() async -> Bool {
        touched = [.name, .hostname, .user, .port, .identity]
        guard isValid, !saving, let port = TunnelEditorModel.port(port) else { return false }
        saving = true
        defer { saving = false }
        let host = ManualHost(id: hostID, name: trimmed(name), hostname: trimmed(hostname), user: trimmed(user),
                              port: port, identity: trimmed(identity))
        do {
            try await save(host)
            return true
        } catch {
            self.error = errorMessage(error)
            return false
        }
    }

    private func trimmed(_ s: String) -> String { s.trimmingCharacters(in: .whitespaces) }

    /// A value passed to ssh: no leading dash (option injection) and no spaces or control characters.
    nonisolated static func argProblem(_ value: String, empty: String?) -> String? {
        if value.isEmpty { return empty }
        if value.hasPrefix("-") { return String(localized: "Cannot start with a dash.") }
        if value.unicodeScalars.contains(where: { CharacterSet.whitespacesAndNewlines.union(.controlCharacters).contains($0) }) {
            return String(localized: "Cannot contain spaces.")
        }
        return nil
    }
}

#if DEBUG
extension ManualHostEditorModel {
    /// New host with a bad hostname and port, both touched, for the screenshot.
    static func sample() -> ManualHostEditorModel {
        let m = ManualHostEditorModel { _ in }
        m.name = "lab-box"
        m.hostname = "-oProxyCommand=x"
        m.user = "admin"
        m.port = "70000"
        m.touched = [.name, .hostname, .port]
        return m
    }
}
#endif
