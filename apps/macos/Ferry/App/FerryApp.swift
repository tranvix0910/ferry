import SwiftUI

@main
struct FerryApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @State private var model: PanelModel
    @State private var settings: SettingsModel
    @State private var main: MainWindowModel
    private let quickSearch: QuickSearchController

    init() {
        let panel = PanelModel()
        _model = State(initialValue: panel)
        _settings = State(initialValue: SettingsModel(panel: panel))
        _main = State(initialValue: MainWindowModel(panel: panel))
        quickSearch = QuickSearchController(model: panel)
        #if DEBUG
        DispatchQueue.main.async { ScreenshotRenderer.runIfRequested() }
        #endif
    }

    var body: some Scene {
        MenuBarExtra {
            PanelView(model: model)
        } label: {
            Image(model.tunnels.menuBarIcon)
                .accessibilityLabel("Ferry")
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
                Button("Quick Search") { quickSearch.toggle() }
            }
            HostCommands()
        }

        Settings {
            SettingsView(model: settings)
        }
    }
}

/// Ferry lives in the menu bar but shows a Dock icon while the main window is open,
/// and reopens the window when the Dock icon is clicked.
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
