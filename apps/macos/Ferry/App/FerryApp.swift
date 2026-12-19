import SwiftUI

@main
struct FerryApp: App {
    @State private var model = PanelModel()

    var body: some Scene {
        MenuBarExtra {
            PanelView(model: model)
        } label: {
            Image("MenuBarIcon")
                .accessibilityLabel("Ferry")
        }
        .menuBarExtraStyle(.window)

        Settings {
            SettingsView()
        }
    }
}
