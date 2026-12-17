import SwiftUI

/// Minimal for M0; tabs (General, AWS, SSH, Terminal, Advanced) arrive in M1.
struct SettingsView: View {
    var body: some View {
        Form {
            LabeledContent("Version", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")
        }
        .formStyle(.grouped)
        .frame(width: 420, height: 160)
    }
}
