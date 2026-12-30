import Foundation
import Observation

/// The New Profile sheet: an SSO profile or an access-key profile. The core validates and writes.
@MainActor @Observable
final class ProfileEditorModel {
    enum Kind: String, CaseIterable, Identifiable {
        case sso, accessKey
        var id: Self { self }
        var title: String {
            switch self {
            case .sso: String(localized: "SSO")
            case .accessKey: String(localized: "Access Key")
            }
        }
    }

    var kind: Kind = .sso
    var name = ""
    var region = ""
    var startURL = ""
    var ssoRegion = "us-east-1"
    var accountID = ""
    var roleName = ""
    var accessKeyID = ""
    var secretAccessKey = ""
    /// Only for temporary keys (ASIA…).
    var sessionToken = ""
    private(set) var error: String?
    private(set) var saving = false

    private let bridge: CoreBridge?

    init(bridge: CoreBridge? = .shared) {
        self.bridge = bridge
    }

    private func filled(_ s: String) -> Bool { !s.trimmingCharacters(in: .whitespaces).isEmpty }

    /// Required fields are filled; the core still checks formats.
    var canCreate: Bool {
        guard filled(name), !saving else { return false }
        return switch kind {
        case .sso: [startURL, ssoRegion, accountID, roleName].allSatisfy(filled)
        case .accessKey: [accessKeyID, secretAccessKey].allSatisfy(filled)
        }
    }

    /// Writes the profile; returns its name on success, nil with `error` set otherwise.
    func create() async -> String? {
        guard let bridge, canCreate else { return nil }
        saving = true
        defer { saving = false }
        let region = filled(region) ? region : nil
        do {
            switch kind {
            case .sso:
                try await bridge.createSsoProfile(SsoProfileInput(
                    name: name, startUrl: startURL, ssoRegion: ssoRegion,
                    accountId: accountID, roleName: roleName, region: region))
            case .accessKey:
                try await bridge.createKeyProfile(KeyProfileInput(
                    name: name, accessKeyId: accessKeyID, secretAccessKey: secretAccessKey,
                    sessionToken: filled(sessionToken) ? sessionToken : nil, region: region))
            }
            secretAccessKey = ""
            sessionToken = ""
            error = nil
            return name.trimmingCharacters(in: .whitespaces)
        } catch {
            self.error = errorMessage(error)
            return nil
        }
    }
}
