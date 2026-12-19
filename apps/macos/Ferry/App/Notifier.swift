import AppKit
import Network
import os
import UserNotifications

/// Local notifications for tunnels and SSO (#31). Authorization is requested on the first notification.
@MainActor
final class Notifier: NSObject, UNUserNotificationCenterDelegate {
    nonisolated static let signInAction = "SIGN_IN"
    nonisolated static let ssoCategory = "SSO_EXPIRING"

    /// Runs when the user picks Sign In on an SSO notification.
    var onSignIn: ((String) -> Void)?
    private var asked = false
    private var allowed = false

    private var center: UNUserNotificationCenter? {
        // Unit tests and previews run without a bundle-registered app; the center traps there.
        Bundle.main.bundleIdentifier == nil ? nil : .current()
    }

    override init() {
        super.init()
        guard let center else { return }
        center.delegate = self
        let signIn = UNNotificationAction(identifier: Self.signInAction, title: String(localized: "Sign In"),
                                          options: [.foreground])
        center.setNotificationCategories([
            UNNotificationCategory(identifier: Self.ssoCategory, actions: [signIn], intentIdentifiers: []),
        ])
    }

    func tunnel(_ alert: TunnelAlert, name: String) {
        switch alert {
        case let .failed(kind, detail):
            post(id: "tunnel.\(name)", title: String(localized: "Tunnel \(name) Failed"),
                 body: TunnelStatus.reason(kind: kind, detail: detail).capitalizedFirst)
        case .reconnected:
            post(id: "tunnel.\(name)", title: String(localized: "Tunnel \(name) Reconnected"),
                 body: String(localized: "The tunnel is up again."))
        }
    }

    func ssoExpiring(profile: String, minutesLeft: UInt32) {
        post(id: "sso.\(profile)", title: String(localized: "SSO Session Expiring"),
             body: String(localized: "Profile \(profile) signs out in \(minutesLeft) minutes. Sign in to keep tunnels up."),
             category: Self.ssoCategory, info: ["profile": profile])
    }

    private func post(id: String, title: String, body: String, category: String? = nil, info: [String: String] = [:]) {
        guard let center else { return }
        Task {
            if !asked {
                asked = true
                allowed = (try? await center.requestAuthorization(options: [.alert, .sound])) ?? false
            }
            guard allowed else { return }
            let content = UNMutableNotificationContent()
            content.title = title
            content.body = body
            content.userInfo = info
            if let category { content.categoryIdentifier = category }
            // Same id replaces the previous notice for that tunnel or profile.
            try? await center.add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
        }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            didReceive response: UNNotificationResponse) async {
        guard response.actionIdentifier == Self.signInAction,
              let profile = response.notification.request.content.userInfo["profile"] as? String else { return }
        await MainActor.run { onSignIn?(profile) }
    }

    /// Show banners while Ferry is frontmost too (it is a menu bar app, so it often is).
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification)
        async -> UNNotificationPresentationOptions { [.banner, .sound] }
}

/// Tells the core when the Mac wakes or the network path changes, so tunnels reconnect at once.
@MainActor
final class NetworkWatcher {
    private let monitor = NWPathMonitor()
    private var observer: NSObjectProtocol?

    init(onChange: @escaping @Sendable () -> Void) {
        observer = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didWakeNotification, object: nil, queue: nil) { _ in onChange() }
        let first = OSAllocatedUnfairLock(initialState: true)
        monitor.pathUpdateHandler = { _ in
            // The first update is the current path, not a change.
            let initial = first.withLock { value in defer { value = false }; return value }
            if !initial { onChange() }
        }
        monitor.start(queue: DispatchQueue(label: "ferry.network"))
    }
}

private extension String {
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}
