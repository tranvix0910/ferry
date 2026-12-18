import AppKit
import Sparkle

/// Sparkle 2 updater. Feed and public key come from Info.plist (SUFeedURL, SUPublicEDKey).
@MainActor
final class Updater {
    private let controller: SPUStandardUpdaterController
    /// Dev builds have no EdDSA key: Sparkle would alert "updater failed to start", so it stays off.
    let enabled: Bool

    init() {
        let enabled = !(Bundle.main.object(forInfoDictionaryKey: "SUPublicEDKey") as? String ?? "").isEmpty
        self.enabled = enabled
        controller = SPUStandardUpdaterController(startingUpdater: enabled, updaterDelegate: nil, userDriverDelegate: nil)
    }

    func check() {
        NSApp.activate()
        controller.checkForUpdates(nil)
    }
}
