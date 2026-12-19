import SwiftUI

@main
struct FerryApp: App {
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
        .defaultLaunchBehavior(.suppressed)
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
