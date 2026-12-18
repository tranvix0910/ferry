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
            Image(model.tunnels.menuBarIcon)
                .accessibilityLabel("Ferry")
        }
        .menuBarExtraStyle(.window)

        Window("Ferry", id: MainWindowView.id) {
            MainWindowView(model: main)
        }
        .defaultSize(width: 1200, height: 640)
        .defaultLaunchBehavior(.suppressed)
        .keyboardShortcut("0")
        .commands {
            CommandGroup(after: .appInfo) {
                Button("Check for Updates…") { updater.check() }
                    .disabled(!updater.enabled)
                Button("Quick Search") { quickSearch.toggle() }
            }
            HostCommands()
        }

        Settings {
            SettingsView(model: settings)
        }
    }
}

/// Tunnel children run in their own process group, so quitting must stop them (PLAN §2: no orphans on quit).
final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        Task {
            await CoreBridge.shared.shutdown()
            await MainActor.run { sender.reply(toApplicationShouldTerminate: true) }
        }
        return .terminateLater
    }
}
