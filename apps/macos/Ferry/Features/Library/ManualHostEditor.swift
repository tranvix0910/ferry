import SwiftUI

/// Add Host / Edit Host sheet (⌘N). Validation lives in `ManualHostEditorModel`.
struct ManualHostEditor: View {
    @Bindable var model: ManualHostEditorModel
    @Environment(\.dismiss) private var dismiss
    @FocusState private var focus: ManualHostEditorModel.Field?

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Section {
                    field(.name, "Name", $model.name, prompt: "lab-box")
                    field(.hostname, "Hostname", $model.hostname, prompt: "10.0.0.9 or host.example.com")
                    field(.user, "User", $model.user, prompt: "Optional, e.g. ubuntu")
                    field(.port, "Port", $model.port, prompt: "22")
                } footer: {
                    Text("Ferry connects with `ssh -p <port> [user@]hostname`.").foregroundStyle(.secondary)
                }
                Section {
                    field(.identity, "Private Key", $model.identity, prompt: "Optional, /Users/me/.ssh/id_ed25519")
                } footer: {
                    Text("The key file stays where it is. Ferry stores only its path.").foregroundStyle(.secondary)
                }
                if let error = model.error {
                    Label(error, systemImage: IconKey.error.symbol())
                        .foregroundStyle(.red)
                        .symbolRenderingMode(.hierarchical)
                }
            }
            .formStyle(.grouped)
            Divider()
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button(model.isNew ? "Add Host" : "Save") {
                    Task { if await model.commit() { dismiss() } }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(model.saving)
            }
            .padding(Theme.spacing * 2)
        }
        .frame(width: 480)
        .navigationTitle(model.isNew ? "Add Host" : "Edit Host")
        .onAppear { focus = .name }
        .onChange(of: focus) { old, _ in if let old { model.touched.insert(old) } }
    }

    private func field(_ f: ManualHostEditorModel.Field, _ title: LocalizedStringKey, _ text: Binding<String>,
                       prompt: LocalizedStringKey) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            TextField(title, text: text, prompt: Text(prompt))
                .focused($focus, equals: f)
                .accessibilityHint(model.visibleMessage(f).map { Text($0) } ?? Text(verbatim: ""))
            if let message = model.visibleMessage(f) {
                Label(message, systemImage: IconKey.error.symbol())
                    .font(.caption)
                    .foregroundStyle(.red)
                    .symbolRenderingMode(.hierarchical)
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
    }
}

#if DEBUG
#Preview("Add Host, Invalid") {
    ManualHostEditor(model: .sample())
}

#Preview("Edit Host") {
    ManualHostEditor(model: ManualHostEditorModel(editing: SampleData.manualHost) { _ in })
}
#endif
