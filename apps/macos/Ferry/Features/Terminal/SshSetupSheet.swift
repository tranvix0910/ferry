import AppKit
import Observation
import SwiftUI

/// SSH user and authentication for one EC2 host (SSH over SSM). Passwords are typed in the terminal.
@MainActor @Observable
final class SshSetupModel: Identifiable {
    let id = UUID()
    let hostID: String
    let title: String
    var user = ""
    var auth = SshAuth.default
    var keyFile = ""
    var error: String?
    private let bridge: CoreBridge
    private let then: (() -> Void)?

    init(hostID: String, title: String, bridge: CoreBridge, then: (() -> Void)?) {
        self.hostID = hostID
        self.title = title
        self.bridge = bridge
        self.then = then
    }

    var canSave: Bool {
        !user.trimmingCharacters(in: .whitespaces).isEmpty && (auth != .key || !keyFile.isEmpty)
    }

    func load() async {
        // Never overwrite what was typed while the core was busy.
        guard let s = try? await bridge.sshSettings(hostID), user.isEmpty else { return }
        user = s.user
        auth = s.auth
        keyFile = s.identityFile ?? ""
    }

    /// Saves and runs `then`; false (with `error` set) when the core refuses the values.
    func save() async -> Bool {
        do {
            let path = (keyFile as NSString).expandingTildeInPath
            try await bridge.setSshSettings(hostID, user: user, auth: auth, identityFile: auth == .key ? path : nil)
            then?()
            return true
        } catch {
            self.error = errorMessage(error)
            return false
        }
    }
}

struct SshSetupSheet: View {
    @Bindable var model: SshSetupModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Form {
                Section {
                    TextField("User", text: $model.user, prompt: Text("ec2-user, ubuntu, admin…"))
                    Picker("Authentication", selection: $model.auth) {
                        Text("Key File").tag(SshAuth.key)
                        Text("Password").tag(SshAuth.password)
                        Text("SSH Defaults (agent, ~/.ssh)").tag(SshAuth.default)
                    }
                    if model.auth == .key {
                        LabeledContent("Key File") {
                            HStack {
                                Text(model.keyFile.isEmpty ? String(localized: "None") : (model.keyFile as NSString).abbreviatingWithTildeInPath)
                                    .foregroundStyle(model.keyFile.isEmpty ? .secondary : .primary)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                Button("Choose…", action: chooseKey)
                            }
                        }
                    }
                } header: {
                    Text("SSH Settings for \(model.title)")
                } footer: {
                    Text(footer).font(.caption).foregroundStyle(.secondary)
                }
                if let error = model.error {
                    Label(error, systemImage: IconKey.warning.symbol()).foregroundStyle(.red)
                }
            }
            .formStyle(.grouped)
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Save") {
                    commitEditing()
                    Task { if await model.save() { dismiss() } }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(!model.canSave)
            }
            .padding([.horizontal, .bottom], 20)
        }
        .frame(width: 480)
        .task { await model.load() }
    }

    private var footer: LocalizedStringKey {
        switch model.auth {
        case .key: "The key pair the instance was launched with, e.g. ~/.ssh/my-key.pem. Ferry stores only the path."
        case .password: "ssh asks for the password in the terminal. Ferry never stores it."
        case .default: "ssh tries your agent and ~/.ssh/id_* keys."
        }
    }

    /// Input methods (e.g. Vietnamese Telex) keep the last word as marked text, which has not
    /// reached `model.user` yet: accept it, then end editing so the binding updates before `save`.
    private func commitEditing() {
        let window = NSApp.keyWindow
        (window?.firstResponder as? NSTextView)?.unmarkText()
        window?.makeFirstResponder(nil)
    }

    private func chooseKey() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.showsHiddenFiles = true
        panel.directoryURL = URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".ssh")
        if panel.runModal() == .OK, let url = panel.url { model.keyFile = url.path }
    }
}
