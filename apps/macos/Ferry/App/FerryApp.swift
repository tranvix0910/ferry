import SwiftUI

@main
struct FerryApp: App {
    @State private var model: PanelModel
    @State private var settings: SettingsModel

    init() {
        let panel = PanelModel()
        _model = State(initialValue: panel)
        _settings = State(initialValue: SettingsModel(panel: panel))
        #if DEBUG
        DispatchQueue.main.async { ScreenshotRenderer.runIfRequested() }
        #endif
    }

    var body: some Scene {
        MenuBarExtra {
            PanelView(model: model)
        } label: {
            Image("MenuBarIcon")
                .accessibilityLabel("Ferry")
        }
        .menuBarExtraStyle(.window)

        Settings {
            SettingsView(model: settings)
        }
    }
}
