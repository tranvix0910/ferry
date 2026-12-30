import AppKit
import SwiftUI

/// The main window's Files section: browse one host over SFTP, download and upload files.
struct FilesView: View {
    @Bindable var model: FilesModel
    let main: MainWindowModel

    var body: some View {
        VStack(spacing: 0) {
            if model.connected {
                PathBar(model: model)
                Divider()
                FileTable(model: model, download: download)
            } else {
                disconnected
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            if let transfer = model.transfer {
                Divider()
                TransferBar(transfer: transfer) { model.cancelTransfer() }
            }
        }
        .toolbar { toolbar }
        .alert("Files", isPresented: Binding(get: { model.error != nil }, set: { if !$0 { model.error = nil } })) {
            Button("OK") { model.error = nil }
        } message: {
            Text(model.error ?? "")
        }
        .confirmationDialog(
            "Replace existing files?",
            isPresented: Binding(get: { !model.conflicts.isEmpty }, set: { if !$0 { model.conflicts = [] } }),
            presenting: model.conflicts
        ) { urls in
            Button("Replace", role: .destructive) { Task { await model.upload(urls, replace: true) } }
        } message: { urls in
            Text("Already on the host: \(urls.map(\.lastPathComponent).joined(separator: ", "))")
        }
    }

    @ViewBuilder private var disconnected: some View {
        if model.loading {
            ProgressView("Connecting to \(model.host?.name ?? "")…")
        } else {
            ContentUnavailableView {
                Label("No Host Open", systemImage: IconKey.files.symbol())
            } description: {
                Text("Browse, download and upload files over SFTP, with the host's SSH settings.")
            } actions: {
                if let host = model.host {
                    Button("Reconnect to \(host.name)") { main.browseFiles(host) }
                }
                hostMenu.fixedSize()
            }
        }
    }

    private var hostMenu: some View {
        Menu {
            // SFTP needs SSH: EC2 hosts without SSM are reachable through their SSH config entry, if any.
            ForEach(main.all.filter { $0.kind != .ec2 || $0.ssm == .online }.sorted { $0.name < $1.name }) { host in
                Button(host.name, systemImage: host.icon.symbol()) { main.browseFiles(host) }
            }
            if model.host != nil {
                Divider()
                Button("Disconnect", systemImage: "eject") { model.disconnect() }
            }
        } label: {
            Label(model.host?.name ?? String(localized: "Choose Host"), systemImage: IconKey.host.symbol())
                .labelStyle(.titleAndIcon)
        }
        .help("Host to browse")
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Button("Reload", systemImage: IconKey.refresh.symbol()) { Task { await model.reload() } }
                .keyboardShortcut("r")
                .disabled(!model.connected || model.loading)
                .help("Reload (⌘R)")
            Button("Download…", systemImage: "square.and.arrow.down") {
                if let entry = model.selected { download(entry) }
            }
            .disabled(!model.canTransfer || model.selected?.kind != .file)
            .help("Download the selected file")
            Button("Upload…", systemImage: "square.and.arrow.up", action: upload)
                .keyboardShortcut("u")
                .disabled(!model.canTransfer)
                .help("Upload files to this folder (⌘U)")
        }
        ToolbarItem(placement: .primaryAction) { hostMenu }
    }

    private func download(_ entry: SftpEntry) {
        guard model.canTransfer else { return }
        let panel = NSSavePanel() // asks before replacing a local file
        panel.nameFieldStringValue = entry.name
        if panel.runModal() == .OK, let url = panel.url {
            Task { await model.download(entry, to: url) }
        }
    }

    private func upload() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        panel.prompt = String(localized: "Upload")
        if panel.runModal() == .OK {
            let urls = panel.urls
            Task { await model.upload(urls) }
        }
    }
}

private struct PathBar: View {
    let model: FilesModel
    @State private var typed = ""

    var body: some View {
        HStack(spacing: Theme.spacing) {
            Button("Enclosing Folder", systemImage: "chevron.up") { Task { await model.up() } }
                .keyboardShortcut(.upArrow, modifiers: .command)
                .disabled(model.path == "/")
                .help("Enclosing Folder (⌘↑)")
            Button("Home", systemImage: "house") { Task { await model.go(".") } }
                .help("Home")
            TextField("Path", text: $typed)
                .textFieldStyle(.roundedBorder)
                .font(.body.monospaced())
                .autocorrectionDisabled()
                .onSubmit { Task { await model.go(FilesModel.target(typed, in: model.path)) } }
            ProgressView()
                .controlSize(.small)
                .opacity(model.loading ? 1 : 0)
        }
        .labelStyle(.iconOnly)
        .buttonStyle(.borderless)
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .onChange(of: model.path, initial: true) { typed = model.path }
    }
}

private struct FileTable: View {
    @Bindable var model: FilesModel
    let download: (SftpEntry) -> Void

    var body: some View {
        Table(model.entries, selection: $model.selection) {
            TableColumn("Name") { entry in
                Label {
                    Text(entry.name).lineLimit(1).truncationMode(.middle)
                } icon: {
                    Image(systemName: entry.symbol)
                        .foregroundStyle(entry.kind == .dir ? Theme.teal : .secondary)
                }
                .help(entry.link ? Text("Link") : Text(entry.name))
            }
            .width(min: 200, ideal: 360)
            TableColumn("Size") { entry in
                if entry.kind == .file {
                    Text(Int64(clamping: entry.size), format: .byteCount(style: .file)).monospacedDigit()
                }
            }
            .width(min: 70, ideal: 90)
            TableColumn("Modified") { entry in
                if let time = entry.modifiedUnix {
                    Text(Date(timeIntervalSince1970: TimeInterval(time)), format: .dateTime)
                }
            }
            .width(min: 120, ideal: 170)
        }
        .contextMenu(forSelectionType: SftpEntry.ID.self) { ids in
            if let entry = entry(ids) {
                switch entry.kind {
                case .dir: Button("Open", systemImage: "folder") { Task { await model.go(entry.path) } }
                case .file:
                    Button("Download…", systemImage: "square.and.arrow.down") { download(entry) }
                        .disabled(!model.canTransfer)
                case .other: EmptyView()
                }
                Button("Copy Path", systemImage: IconKey.copy.symbol()) {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(entry.path, forType: .string)
                }
            }
        } primaryAction: { ids in
            guard let entry = entry(ids) else { return }
            switch entry.kind {
            case .dir: Task { await model.go(entry.path) }
            case .file: download(entry)
            case .other: break
            }
        }
        .dropDestination(for: URL.self) { urls, _ in
            let files = urls.filter(\.isFileURL)
            guard model.canTransfer, !files.isEmpty else { return false }
            Task { await model.upload(files) }
            return true
        }
        .overlay {
            if model.entries.isEmpty, !model.loading {
                ContentUnavailableView("Empty Folder", systemImage: "folder",
                                       description: Text("Drop files here to upload them."))
            }
        }
    }

    private func entry(_ ids: Set<SftpEntry.ID>) -> SftpEntry? {
        model.entries.first { ids.contains($0.id) }
    }
}

private struct TransferBar: View {
    let transfer: Transfer
    let cancel: () -> Void

    var body: some View {
        HStack(spacing: Theme.spacing) {
            Image(systemName: transfer.isUpload ? "arrow.up.circle" : "arrow.down.circle")
                .foregroundStyle(Theme.teal)
                .accessibilityLabel(transfer.isUpload ? Text("Uploading") : Text("Downloading"))
            Text(transfer.name).lineLimit(1).truncationMode(.middle)
            ProgressView(value: transfer.fraction)
            Text(transfer.fraction, format: .percent.precision(.fractionLength(0)))
                .monospacedDigit()
                .foregroundStyle(.secondary)
            Button("Cancel", action: cancel)
                .controlSize(.small)
        }
        .font(.callout)
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
    }
}
