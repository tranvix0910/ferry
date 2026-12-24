import KeyboardShortcuts
import SwiftUI
import UniformTypeIdentifiers

/// Settings window: macOS tabbed style (PLAN §5.1).
struct SettingsView: View {
    @Bindable var model: SettingsModel

    var body: some View {
        TabView {
            Tab("General", systemImage: IconKey.settings.symbol()) { GeneralSettings(model: model) }
            Tab("AWS", systemImage: IconKey.hostEc2.symbol()) { AwsSettings(model: model) }
            Tab("SSH", systemImage: IconKey.hostSsh.symbol()) { SshSettingsTab(model: model) }
            Tab("Advanced", systemImage: "wrench.and.screwdriver") { AdvancedSettings(model: model) }
        }
        .scenePadding()
        .frame(width: 560, height: 460)
        .task { await model.load() }
    }
}

struct GeneralSettings: View {
    @Bindable var model: SettingsModel

    var body: some View {
        Form {
            Section {
                Toggle("Launch at Login", isOn: Binding(get: { model.launchAtLogin }, set: { model.setLaunchAtLogin($0) }))
                if let error = model.launchError {
                    Label(error, systemImage: IconKey.warning.symbol())
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }
            Section {
                KeyboardShortcuts.Recorder("Quick Search", name: .quickSearch)
            } footer: {
                Text("Opens Quick Search from any app.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Section {
                Picker("Default Terminal", selection: Binding(get: { model.terminal }, set: { model.setTerminal($0) })) {
                    Label("Built-in", systemImage: "rectangle.on.rectangle").tag(TerminalModel.builtin)
                    Label("Terminal", systemImage: IconKey.terminal.symbol()).tag("TerminalApp")
                    Text("iTerm2").tag("ITerm2")
                    Text("Ghostty").tag("Ghostty")
                    Text("WezTerm").tag("WezTerm")
                }
            } footer: {
                Text(model.terminal == TerminalModel.builtin
                    ? "Connect opens a tab under Terminal in Ferry's main window (⌥⌘T), with an AWS profile picker in its toolbar."
                    : "Ferry opens a new window in that app running `ferry connect`. macOS asks once for permission to control it.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Section {
                Picker("Connect to EC2 with", selection: Binding(get: { model.ec2Method }, set: { model.setEc2Method($0) })) {
                    Text("SSH over SSM").tag("SshOverSsm")
                    Text("SSM Shell").tag("SsmShell")
                }
                Toggle("Detect listening ports", isOn: Binding(get: { model.detectPorts }, set: { model.setDetectPorts($0) }))
            } footer: {
                Text(model.ec2Method == "SshOverSsm"
                    ? "SSH over SSM needs an SSH user and key per instance; Ferry asks the first time. The built-in terminal lists ports listening on the host so you can forward them, over the same connection."
                    : "SSM Shell needs no SSH key. Session Manager may log what you type, depending on your account's settings.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Section {
                LabeledContent("Version", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")
            }
        }
        .formStyle(.grouped)
    }
}

struct AwsSettings: View {
    @Bindable var model: SettingsModel
    @State private var showNewProfile = false
    @State private var deleting: String?

    var body: some View {
        Form {
            Section {
                if let error = model.profilesError {
                    Label(error, systemImage: IconKey.error.symbol()).foregroundStyle(.red)
                } else if model.profiles.isEmpty {
                    Text("No profiles found in ~/.aws/config or ~/.aws/credentials.")
                        .foregroundStyle(.secondary)
                }
                ForEach(model.profiles) { profile in
                    ProfileRow(model: model, profile: profile)
                        .contextMenu {
                            Button("Delete Profile…", systemImage: "trash", role: .destructive) { deleting = profile.name }
                        }
                }
            } header: {
                HStack {
                    Text("Profiles")
                    Spacer()
                    Button("New Profile…", systemImage: "plus") { showNewProfile = true }
                        .buttonStyle(.borderless)
                }
            } footer: {
                Text("Profiles live in ~/.aws; Ferry keeps no copy. Right-click a profile to delete it. Changing regions rescans that profile.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .sheet(isPresented: $showNewProfile) {
            ProfileEditorSheet { _ in Task { await model.load() } }
        }
        .confirmationDialog(
            "Delete profile \(deleting ?? "")?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } })
        ) {
            Button("Delete", role: .destructive) {
                if let name = deleting { Task { await model.deleteProfile(name) } }
            }
        } message: {
            Text("Ferry removes it from ~/.aws/config and ~/.aws/credentials. Both files are backed up first.")
        }
    }
}

private struct ProfileRow: View {
    let model: SettingsModel
    let profile: ProfileSetting

    var body: some View {
        let status = model.status(profile.name)
        HStack(spacing: 12) {
            Image(icon: .hostEc2)
                .symbolRenderingMode(.hierarchical)
                .font(.title3)
                .foregroundStyle(profile.scan ? Theme.teal : .secondary)
                .frame(width: 24)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(profile.name).font(.body.weight(.medium))
                HStack(spacing: 4) {
                    Text(status.account.map { "Account \($0)" } ?? String(localized: "Account Unknown"))
                        .monospacedDigit()
                    Text("·")
                    Label(status.text, systemImage: status.ok ? "checkmark.circle" : IconKey.warning.symbol())
                        .foregroundStyle(status.ok ? Color.secondary : .orange)
                }
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            }
            Spacer()
            RegionMenu(model: model, profile: profile)
                .disabled(!profile.scan)
            Toggle("Scan \(profile.name)", isOn: Binding(get: { profile.scan }, set: { model.setScan(profile.name, $0) }))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .help("Include this profile in scans")
        }
        .padding(.vertical, 2)
    }
}

private struct RegionMenu: View {
    let model: SettingsModel
    let profile: ProfileSetting

    var body: some View {
        Menu {
            Button {
                model.clearRegions(profile.name)
            } label: {
                if profile.regions.isEmpty { Label("All Enabled Regions", systemImage: "checkmark") } else { Text("All Enabled Regions") }
            }
            Divider()
            ForEach(SettingsModel.regions, id: \.self) { region in
                Button {
                    model.toggleRegion(profile.name, region)
                } label: {
                    if profile.regions.contains(region) { Label(region, systemImage: "checkmark") } else { Text(region) }
                }
            }
        } label: {
            Text(title).monospacedDigit()
        }
        .menuStyle(.button)
        .fixedSize()
        .help("Regions to scan")
    }

    private var title: String {
        switch profile.regions.count {
        case 0: String(localized: "All Regions")
        case 1: profile.regions.first ?? ""
        default: String(localized: "\(profile.regions.count) Regions")
        }
    }
}

struct SshSettingsTab: View {
    @Bindable var model: SettingsModel

    var body: some View {
        Form {
            Section {
                LabeledContent("Config File") {
                    Text(model.sshConfigPath).font(.body.monospaced()).textSelection(.enabled)
                }
                Toggle(isOn: Binding(get: { model.resolveOnDemand }, set: { model.setResolveOnDemand($0) })) {
                    Text("Resolve Hosts on Demand")
                    Text("Skips `ssh -G` for every host during scans. Turn on if your config uses `Match exec`, which runs a command on each resolve.")
                }
            }
        }
        .formStyle(.grouped)
    }
}

struct AdvancedSettings: View {
    @Bindable var model: SettingsModel

    var body: some View {
        Form {
            Section("Tools") {
                ForEach($model.tools) { $tool in
                    ToolPathRow(tool: $tool) { model.commitOverride(tool.id) }
                }
            }
            Section {
                LabeledContent("Data Folder") {
                    HStack {
                        Text(model.dataDir.isEmpty ? "—" : model.dataDir)
                            .font(.caption.monospaced())
                            .textSelection(.enabled)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Button("Show in Finder", systemImage: "folder") {
                            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: model.dataDir)])
                        }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                        .help("Show in Finder")
                        .disabled(model.dataDir.isEmpty)
                    }
                }
                Picker("Log Level", selection: Binding(get: { model.logLevel }, set: { model.setLogLevel($0) })) {
                    ForEach(SettingsModel.logLevels, id: \.self) { Text($0.capitalized).tag($0) }
                }
            }
            Section {
                Toggle(isOn: Binding(get: { model.panel.readOnly }, set: { model.setReadOnly($0) })) {
                    Text("Read-Only Mode")
                    Text("Hides Start, Stop and Reboot. Ferry refuses power actions while this is on.")
                }
            }
            Section {
                HStack {
                    Button("Export Settings…") { exportSettings() }
                    Button("Import Settings…") { importSettings() }
                }
                if let notice = model.transferNotice {
                    Label(notice, systemImage: model.transferFailed ? IconKey.error.symbol() : "checkmark.circle")
                        .font(.caption)
                        .foregroundStyle(model.transferFailed ? .red : .secondary)
                        .symbolRenderingMode(.hierarchical)
                }
            } header: {
                Text("Backup")
            } footer: {
                Text("Includes tunnels, favorites, groups, manual hosts and settings. Never credentials or tokens.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
    }

    private func exportSettings() {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.json]
        panel.nameFieldStringValue = "Ferry Settings.json"
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        Task { await model.export(to: url) }
    }

    private func importSettings() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.json]
        panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let alert = NSAlert()
        alert.messageText = String(localized: "Import \(url.lastPathComponent)?")
        alert.informativeText = String(localized: "Merge adds to what you have. Replace removes your tunnels, favorites, groups and manual hosts first and stops running tunnels.")
        alert.addButton(withTitle: String(localized: "Merge"))
        let replace = alert.addButton(withTitle: String(localized: "Replace"))
        replace.hasDestructiveAction = true
        alert.addButton(withTitle: String(localized: "Cancel"))
        switch alert.runModal() {
        case .alertFirstButtonReturn: Task { await model.importConfig(from: url, merge: true) }
        case .alertSecondButtonReturn: Task { await model.importConfig(from: url, merge: false) }
        default: break
        }
    }
}

private struct ToolPathRow: View {
    @Binding var tool: ToolPath
    let commit: () -> Bool
    @State private var invalid = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(tool.title).font(.body.monospaced())
                Spacer()
                if let detected = tool.detected {
                    Label("Found", systemImage: "checkmark.circle.fill")
                        .foregroundStyle(.green)
                        .help(detected)
                } else {
                    Label("Not Found", systemImage: IconKey.warning.symbol())
                        .foregroundStyle(.orange)
                }
            }
            .font(.callout)
            .symbolRenderingMode(.hierarchical)
            TextField(text: $tool.override, prompt: Text(tool.detected ?? "/path/to/\(tool.title)")) {
                Text("Override Path").font(.caption) // only the path itself is monospaced
            }
                .font(.caption.monospaced())
                .onSubmit { invalid = !commit() }
                .accessibilityLabel(Text("Override path for \(tool.title)"))
            if invalid {
                Label("Enter an absolute path to an executable file.", systemImage: IconKey.error.symbol())
                    .font(.caption)
                    .foregroundStyle(.red)
            }
        }
    }
}

#if DEBUG
#Preview("Settings") {
    SettingsView(model: .sample())
}

#Preview("General") { GeneralSettings(model: .sample()).frame(width: 520, height: 400) }
#Preview("AWS") { AwsSettings(model: .sample()).frame(width: 520, height: 400) }
#Preview("SSH") { SshSettingsTab(model: .sample()).frame(width: 520, height: 400) }
#Preview("Advanced") { AdvancedSettings(model: .sample()).frame(width: 520, height: 400) }
#endif
