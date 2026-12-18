import SwiftUI

/// Create/Edit Tunnel sheet. All state and validation live in `TunnelEditorModel`.
struct TunnelEditor: View {
    @Bindable var model: TunnelEditorModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Section {
                    TextField("Name", text: $model.name, prompt: Text("Orders DB"))
                    ViaHostPicker(model: model)
                    Picker("Method", selection: $model.method) {
                        Text("SSM").tag(TunnelMethod.ssm)
                        Text("SSH").tag(TunnelMethod.ssh)
                    }
                    .pickerStyle(.segmented)
                }
                Section {
                    TextField("Local Port", text: $model.localPort, prompt: Text("5433"))
                        .font(.body.monospacedDigit())
                    if let owner = model.portOwner, let port = model.localPortValue {
                        Label {
                            Text("Port \(String(port)) is in use by \(owner.name) (PID \(String(owner.pid)))")
                        } icon: {
                            Image(icon: .warning).symbolRenderingMode(.hierarchical)
                        }
                        .font(.callout)
                        .foregroundStyle(.orange)
                    }
                } header: {
                    Text("This Mac")
                } footer: {
                    Text("Bound on 127.0.0.1 only.").foregroundStyle(.secondary)
                }
                Section {
                    TextField("Remote Host", text: $model.remoteHost, prompt: Text("Optional, e.g. db.internal"))
                    TextField("Remote Port", text: $model.remotePort, prompt: Text("5432"))
                        .font(.body.monospacedDigit())
                } header: {
                    Text("Destination")
                } footer: {
                    Text("Leave Remote Host empty to forward to the via host itself.").foregroundStyle(.secondary)
                }
                Section {
                    Toggle("Reconnect Automatically", isOn: $model.autoReconnect)
                    Toggle("Start When Ferry Opens", isOn: $model.startOnLaunch)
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
                Button(model.isNew ? "Create Tunnel" : "Save") {
                    Task { if await model.save() { dismiss() } }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(!model.canSave)
            }
            .padding(Theme.spacing * 2)
        }
        .frame(width: 480)
        .navigationTitle(model.isNew ? "New Tunnel" : "Edit Tunnel")
    }
}

/// Via host: the chosen host, or a search field with matching cached hosts.
private struct ViaHostPicker: View {
    @Bindable var model: TunnelEditorModel

    var body: some View {
        if let name = model.viaName {
            LabeledContent("Via Host") {
                HStack(spacing: Theme.spacing) {
                    Text(name).fontWeight(.medium)
                    Button("Change Host", systemImage: "xmark.circle.fill") { model.clearHost() }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                        .foregroundStyle(.secondary)
                        .help("Change Host")
                }
            }
        } else {
            TextField("Via Host", text: $model.hostQuery, prompt: Text("Search hosts"))
            ForEach(model.hostResults) { host in
                Button { model.choose(host) } label: {
                    HStack(spacing: Theme.spacing) {
                        Image(icon: host.kind == .ec2 ? .hostEc2 : .hostSsh)
                            .symbolRenderingMode(.hierarchical)
                            .foregroundStyle(host.kind == .ec2 ? Theme.teal : .secondary)
                            .frame(width: 16)
                        Text(host.name)
                        Spacer()
                        Text(host.detailLine).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1)
                    }
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
            }
        }
    }
}

#if DEBUG
#Preview("Tunnel Editor, Port Conflict") {
    TunnelEditor(model: .sample())
}
#endif
