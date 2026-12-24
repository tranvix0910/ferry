import SwiftUI

@main
struct FerryApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    @State private var model: PanelModel
    @State private var settings: SettingsModel
    @State private var main: MainWindowModel
    private let quickSearch: QuickSearchController
    private let deviceCode: DeviceCodeController
    private let updater = Updater()

    init() {
        let panel = PanelModel()
        _model = State(initialValue: panel)
        _settings = State(initialValue: SettingsModel(panel: panel))
        _main = State(initialValue: MainWindowModel(panel: panel))
        quickSearch = QuickSearchController(model: panel)
        deviceCode = DeviceCodeController(model: panel)
        #if DEBUG
        DispatchQueue.main.async { ScreenshotRenderer.runIfRequested() }
        #endif
    }

    var body: some Scene {
        MenuBarExtra {
            PanelView(model: model)
        } label: {
            MenuBarLabel(model: model, main: main, terminal: .shared)
        }
        .menuBarExtraStyle(.window)

        Window("Ferry", id: MainWindowView.id) {
            MainWindowView(model: main)
        }
        .defaultSize(width: 1200, height: 640)
        .defaultLaunchBehavior(.presented)
        .keyboardShortcut("0")
        .commands {
            CommandGroup(after: .appInfo) {
                Button("Check for Updates…") { updater.check() }
                    .disabled(!updater.enabled)
                Button("Quick Search") { quickSearch.toggle() }
                Button("Terminal") { TerminalModel.shared.requestWindow() }
                    .keyboardShortcut("t", modifiers: [.command, .option])
            }
            HostCommands()
        }

        Settings {
            SettingsView(model: settings)
        }
    }
}

/// The menu bar icon. It lives as long as the app, so it also brings up the main window's Terminal
/// section when a connect lands there from the panel or Quick Search.
private struct MenuBarLabel: View {
    let model: PanelModel
    let main: MainWindowModel
    let terminal: TerminalModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Image(model.tunnels.menuBarIcon)
            .accessibilityLabel("Ferry")
            .onChange(of: terminal.openRequests) {
                main.sidebar = .terminal
                openWindow(id: MainWindowView.id)
                NSApp.activate()
            }
            .onChange(of: model.windowRequests) {
                openWindow(id: MainWindowView.id)
                NSApp.activate()
            }
    }
}

/// Stops tunnels on quit, and shows a Dock icon only while the main window is open.
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var observers: [NSObjectProtocol] = []

    func applicationDidFinishLaunching(_ notification: Notification) {
        let center = NotificationCenter.default
        for name in [NSWindow.didBecomeKeyNotification, NSWindow.willCloseNotification] {
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated { Self.updateActivationPolicy() }
            })
        }
        Self.updateActivationPolicy()
    }

    /// Tunnel children run in their own process group, so quitting must stop them (PLAN §2: no orphans on quit).
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        TerminalModel.shared.closeAll()
        Task {
            await CoreBridge.shared.shutdown()
            await MainActor.run { sender.reply(toApplicationShouldTerminate: true) }
        }
        return .terminateLater
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        !flag // let SwiftUI reopen the main window when none is visible
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    @MainActor
    private static func updateActivationPolicy() {
        // Defer so a closing window is already gone from NSApp.windows.
        DispatchQueue.main.async {
            let hasWindow = NSApp.windows.contains { $0.isVisible && $0.canBecomeMain && $0.styleMask.contains(.titled) }
            let policy: NSApplication.ActivationPolicy = hasWindow ? .regular : .accessory
            if NSApp.activationPolicy() != policy { NSApp.setActivationPolicy(policy) }
        }
    }
}
