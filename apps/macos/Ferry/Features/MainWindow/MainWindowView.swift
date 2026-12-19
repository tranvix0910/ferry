import SwiftUI

/// Main window (PLAN §5.1): sidebar of sources, sortable host table, host inspector.
struct MainWindowView: View {
    static let id = "main"

    @Bindable var model: MainWindowModel
    @Environment(\.glassSnapshot) private var snapshot

    var body: some View {
        columns
        .searchable(text: $model.query, placement: .toolbar, prompt: Text("Search hosts, instance IDs, IPs"))
        .toolbar { MainToolbar(model: model) }
        .navigationTitle(title)
        .navigationSubtitle(Text("\(model.rows.count) Hosts"))
        .frame(minWidth: 820, minHeight: 440)
        .focusedSceneValue(\.mainWindow, model)
        .task { await model.start() }
        .onChange(of: model.panel.revision) { Task { await model.reload() } }
    }

    @ViewBuilder private var columns: some View {
        if snapshot {
            // Offscreen renders cannot draw split view column materials, so lay the same columns out flat.
            HStack(spacing: 0) {
                Sidebar(model: model).frame(width: 230)
                Divider()
                detail
                if model.showInspector {
                    Divider()
                    HostInspector(model: model).frame(width: 320)
                }
            }
        } else {
            NavigationSplitView {
                Sidebar(model: model)
                    .navigationSplitViewColumnWidth(min: 200, ideal: 230, max: 320)
            } detail: {
                detail
                    .inspector(isPresented: $model.showInspector) {
                        HostInspector(model: model)
                            .inspectorColumnWidth(min: 300, ideal: 320, max: 420)
                    }
            }
        }
    }

    @ViewBuilder private var detail: some View {
        if model.sidebar == .tunnels { TunnelsView(model: model.panel.tunnels) } else { HostTable(model: model) }
    }

    private var title: String {
        switch model.sidebar {
        case .all: String(localized: "All Hosts")
        case .recent: String(localized: "Recent")
        case .tunnels: String(localized: "Tunnels")
        case let .aws(profile): profile
        case .ssh: String(localized: "SSH Config")
        }
    }
}

// MARK: Sidebar

private struct Sidebar: View {
    @Bindable var model: MainWindowModel
    @Environment(\.glassSnapshot) private var snapshot

    var body: some View {
        // Offscreen renders draw the sidebar selection material as a black bar, so snapshots highlight by hand.
        List(selection: snapshot ? .constant(nil) : Binding($model.sidebar)) {
            Section {
                row("All Hosts", .host, .all, count: model.panel.isScanning ? nil : allCount)
                row("Recent", .recent, .recent, count: nil)
                row("Tunnels", .tunnel, .tunnels, count: model.panel.tunnels.active.count)
            }
            Section("Sources") {
                ForEach(model.sources) { source in
                    SourceSidebarRow(source: source)
                        .tag(source.item)
                }
            }
        }
        .listStyle(.sidebar)
    }

    private var allCount: Int { model.sources.reduce(0) { $0 + $1.count } }

    private func row(_ title: LocalizedStringKey, _ icon: IconKey, _ item: SidebarItem, count: Int?) -> some View {
        Label {
            Text(title)
        } icon: {
            Image(icon: icon).symbolRenderingMode(.hierarchical)
        }
        .badge(count ?? 0)
        .tag(item)
        .listRowBackground(snapshot && model.sidebar == item
            ? RoundedRectangle(cornerRadius: Theme.rowRadius).fill(.quaternary).padding(.horizontal, Theme.spacing)
            : nil)
    }
}

private struct SourceSidebarRow: View {
    let source: SourceRow

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 0) {
                Text(source.title).lineLimit(1)
                if let caption = source.caption {
                    Text(caption)
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
        } icon: {
            Image(icon: source.item == .ssh ? .hostSsh : .hostEc2).symbolRenderingMode(.hierarchical)
        }
        .badge(badge)
        .help(source.error?.summary ?? "")
        .accessibilityElement(children: .combine)
        .accessibilityValue(source.error.map { Text($0.summary) } ?? Text("\(source.count) hosts"))
    }

    /// Error badge (icon plus count, never color alone) or the host count.
    private var badge: Text? {
        if source.error != nil {
            return Text("\(Image(systemName: IconKey.warning.symbol())) \(source.count)").foregroundStyle(.orange)
        }
        return Text("\(source.count)")
    }
}

// MARK: Table

private struct HostTable: View {
    @Bindable var model: MainWindowModel

    var body: some View {
        Table(model.rows, selection: $model.selection, sortOrder: $model.sortOrder) {
            TableColumn("Name", value: \.name) { host in
                Label {
                    Text(host.name).fontWeight(.medium)
                } icon: {
                    Image(icon: host.kind == .ec2 ? .hostEc2 : host.kind == .ssh ? .hostSsh : .hostManual)
                        .symbolRenderingMode(.hierarchical)
                        .foregroundStyle(host.kind == .ec2 ? Theme.teal : .secondary)
                }
            }
            .width(min: 140, ideal: 170)
            TableColumn("Kind", value: \.kindTitle)
                .width(min: 40, ideal: 50)
            TableColumn("Instance/Host", value: \.instanceOrHost) { host in
                Text(host.instanceOrHost).font(.body.monospaced()).lineLimit(1)
            }
            .width(min: 110, ideal: 160)
            TableColumn("Private IP", value: \.privateIp) { host in
                Text(host.privateIp).font(.body.monospacedDigit())
            }
            .width(min: 80, ideal: 96)
            TableColumn("Region", value: \.regionText)
                .width(min: 80, ideal: 104)
            TableColumn("State", value: \.stateRank) { host in
                StateLabel(state: host.state)
            }
            .width(min: 70, ideal: 80)
            TableColumn("SSM", value: \.ssmRank) { host in
                if host.kind == .ec2 { SsmCapsule(status: host.ssm) }
            }
            .width(min: 96, ideal: 104)
        }
        .contextMenu(forSelectionType: HostSummary.ID.self) { ids in
            if let id = ids.first {
                HostMenu(model: model, id: id)
            }
        } primaryAction: { ids in
            if let id = ids.first {
                model.selection = id
                model.connect()
            }
        }
        // Return runs `primaryAction`, Cmd-Return is `HostCommands`. Cmd-C is handled here, not as a menu
        // shortcut, so the search field keeps Copy.
        .onKeyPress(characters: ["c"], phases: .down) { press in
            guard press.modifiers == .command else { return .ignored }
            model.copyCommand()
            return .handled
        }
        .confirmationDialog("Connect With", isPresented: $model.showConnectWith, presenting: model.selectedHost) { host in
            ConnectWithButtons(model: model)
        } message: { host in
            Text(host.name)
        }
        .overlay { emptyState }
    }

    @ViewBuilder private var emptyState: some View {
        if model.rows.isEmpty, !model.panel.isScanning {
            if model.query.isEmpty {
                ContentUnavailableView {
                    Label("No Hosts Yet", systemImage: IconKey.host.symbol())
                } description: {
                    Text("Add an AWS profile in ~/.aws/config or a host in ~/.ssh/config, then refresh.")
                }
            } else {
                ContentUnavailableView.search(text: model.query)
            }
        }
    }
}

private struct HostMenu: View {
    let model: MainWindowModel
    let id: HostSummary.ID

    var body: some View {
        Button("Connect", systemImage: IconKey.terminal.symbol()) {
            model.selection = id
            model.connect()
        }
        Menu("Connect With") {
            Button("SSM Shell") { model.selection = id; model.connect(method: .ssmShell) }
            Button("SSH") { model.selection = id; model.connect(method: .ssh) }
        }
        Divider()
        Button("Copy Connect Command", systemImage: IconKey.copy.symbol()) {
            model.selection = id
            model.copyCommand()
        }
    }
}

private struct ConnectWithButtons: View {
    let model: MainWindowModel

    var body: some View {
        Button("SSM Shell") { model.connect(method: .ssmShell) }
        Button("SSH") { model.connect(method: .ssh) }
    }
}

// MARK: Toolbar

/// Toolbar actions; their keyboard shortcuts implement PLAN §5.1 for the window.
private struct MainToolbar: ToolbarContent {
    @Bindable var model: MainWindowModel

    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Button("Refresh", systemImage: IconKey.refresh.symbol()) {
                Task { await model.refresh() }
            }
            .symbolEffect(.rotate, isActive: model.panel.isScanning)
            .keyboardShortcut("r")
            .disabled(model.panel.isScanning)
            .help("Refresh (⌘R)")
            Button("Copy Connect Command", systemImage: IconKey.copy.symbol()) { model.copyCommand() }
                .disabled(model.selection == nil)
                .help("Copy Connect Command (⌘C)")
            Button("Connect", systemImage: IconKey.terminal.symbol()) { model.connect() }
                .disabled(model.selection == nil)
                .help("Connect (↩)")
        }
        ToolbarItem(placement: .primaryAction) {
            Button("Show Details", systemImage: "sidebar.trailing") { model.showInspector.toggle() }
                .keyboardShortcut("i")
                .help("Show Details (⌘I)")
        }
    }
}

// MARK: Inspector

private struct HostInspector: View {
    let model: MainWindowModel

    var body: some View {
        VStack(spacing: 0) { content }
    }

    @ViewBuilder private var content: some View {
        if let host = model.selectedHost {
            VStack(alignment: .leading, spacing: 12) {
                HostHeader(host: host)
                ActionButtons(model: model)
            }
            .padding(Theme.spacing * 2)
            Divider()
            Form {
                Section("Status") {
                    LabeledContent("State") { StateLabel(state: host.state) }
                    if host.kind == .ec2 {
                        LabeledContent("SSM") { SsmCapsule(status: host.ssm) }
                    }
                }
                if let d = model.detail {
                    DetailSections(detail: d)
                }
            }
            .formStyle(.grouped)
            .frame(maxHeight: .infinity)
        } else {
            ContentUnavailableView("No Host Selected", systemImage: IconKey.host.symbol())
        }
    }
}

private struct HostHeader: View {
    let host: HostSummary

    var body: some View {
        HStack(spacing: 12) {
            Image(icon: host.kind == .ec2 ? .hostEc2 : .hostSsh)
                .symbolRenderingMode(.hierarchical)
                .font(.title2)
                .foregroundStyle(host.kind == .ec2 ? Theme.teal : .secondary)
                .frame(width: 40, height: 40)
                .background(.quaternary.opacity(0.6), in: .rect(cornerRadius: Theme.rowRadius))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(host.name).font(.headline).lineLimit(1)
                Text(host.detailLine)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .textSelection(.enabled)
            }
        }
    }
}

private struct ActionButtons: View {
    let model: MainWindowModel
    @Environment(\.glassSnapshot) private var snapshot

    var body: some View {
        HStack(spacing: Theme.spacing) {
            Button("Connect", systemImage: IconKey.terminal.symbol()) { model.connect() }
                .modifier(ProminentButton(glass: !snapshot))
                .fixedSize()
            Menu("Connect With") { ConnectWithButtons(model: model) }
                .menuStyle(.button)
                .fixedSize()
            Spacer(minLength: 0)
            Button("Copy Connect Command", systemImage: IconKey.copy.symbol()) { model.copyCommand() }
                .labelStyle(.iconOnly)
                .buttonStyle(.bordered)
                .fixedSize()
                .help("Copy Connect Command")
        }
    }
}

private struct DetailSections: View {
    let detail: HostDetail

    var body: some View {
        Section("Addresses") {
            field("Private IP", detail.privateIp)
            field("Public IP", detail.publicIp)
            field("Public DNS", detail.publicDns)
            field("Hostname", detail.hostname)
            field("User", detail.user)
            field("Port", detail.port.map { String($0) })
        }
        if detail.summary.kind == .ec2 {
            Section("AWS") {
                field("Account", detail.accountId)
                field("Region", detail.summary.region)
                field("Instance", detail.instanceId)
                field("VPC", detail.vpcId)
                field("Subnet", detail.subnetId)
            }
        }
        Section("Source") {
            LabeledContent("Source", value: detail.summary.profile.map { String(localized: "AWS Profile \($0)") }
                ?? String(localized: "SSH Config"))
            LabeledContent("Last Seen") {
                Text(Date(timeIntervalSince1970: TimeInterval(detail.lastSeenUnix)), format: .relative(presentation: .named))
            }
        }
        if !detail.tags.isEmpty {
            Section("Tags") {
                ForEach(detail.tags, id: \.key) { tag in
                    LabeledContent { value(tag.value) } label: { Text(verbatim: tag.key) }
                }
            }
        }
    }

    @ViewBuilder
    private func field(_ title: LocalizedStringKey, _ text: String?) -> some View {
        if let text, !text.isEmpty {
            LabeledContent { value(text) } label: { Text(title) }
        }
    }

    private func value(_ text: String) -> some View {
        Text(text).font(.body.monospaced()).textSelection(.enabled).lineLimit(1).truncationMode(.middle)
    }
}

extension FocusedValues {
    @Entry var mainWindow: MainWindowModel?
}

/// Menu commands that act on the focused main window only (Quick Search and the panel keep their own keys).
struct HostCommands: Commands {
    @FocusedValue(\.mainWindow) private var model

    var body: some Commands {
        CommandGroup(after: .pasteboard) {
            Divider()
            Button("Connect With…") { model?.showConnectWith = true }
                .keyboardShortcut(.return, modifiers: .command)
                .disabled(model?.selection == nil)
        }
    }
}

#Preview("Main Window") {
    MainWindowView(model: .sample())
        .frame(width: 1000, height: 560)
}

#Preview("Main Window, Inspector") {
    MainWindowView(model: .sample(inspector: true))
        .frame(width: 1200, height: 640)
}
