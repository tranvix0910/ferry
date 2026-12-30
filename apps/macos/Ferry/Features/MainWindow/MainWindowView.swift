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
        .navigationSubtitle(subtitle)
        .frame(minWidth: 820, minHeight: 440)
        .focusedSceneValue(\.mainWindow, model)
        .task { await model.start() }
        .onChange(of: model.panel.revision) { Task { await model.reload() } }
        .sheet(item: Bindable(model.panel).hostEditor) { ManualHostEditor(model: $0) }
        .sheet(item: Bindable(model.panel).sshSetup) { SshSetupSheet(model: $0) }
        .sheet(isPresented: Binding(get: { model.panel.powerRequest != nil },
                                    set: { if !$0 { model.panel.powerRequest = nil } })) {
            PowerConfirmSheet(model: model.panel)
        }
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
                    .inspector(isPresented: Binding(get: { model.showInspector && model.sidebar.showsHosts },
                                                    set: { if model.sidebar.showsHosts { model.showInspector = $0 } })) {
                        HostInspector(model: model)
                            .inspectorColumnWidth(min: 300, ideal: 320, max: 420)
                    }
            }
        }
    }

    @ViewBuilder private var detail: some View {
        switch model.sidebar {
        case .tunnels: TunnelsView(model: model.panel.tunnels)
        case .terminal: TerminalWindowView(model: .shared)
        case .files: FilesView(model: model.files, main: model)
        default: HostTable(model: model)
        }
    }

    private var subtitle: Text {
        switch model.sidebar {
        case .terminal: Text("\(TerminalModel.shared.sessions.count) Sessions")
        case .files: Text(verbatim: model.files.host?.name ?? "")
        default: Text("\(model.rows.count) Hosts")
        }
    }

    private var title: String {
        switch model.sidebar {
        case .all: String(localized: "All Hosts")
        case .recent: String(localized: "Recent")
        case .favorites: String(localized: "Favorites")
        case .tunnels: String(localized: "Tunnels")
        case .terminal: String(localized: "Terminal")
        case .files: String(localized: "Files")
        case let .group(id): model.panel.groups.first { $0.id == id }?.name ?? String(localized: "Group")
        case let .aws(profile): profile
        case .ssh: String(localized: "SSH Config")
        case .manual: String(localized: "Manual Hosts")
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
                row("Favorites", .favorite, .favorites, count: model.panel.favorites.count, filled: true)
                row("Tunnels", .tunnel, .tunnels, count: model.panel.tunnels.active.count)
                row("Terminal", .terminal, .terminal, count: TerminalModel.shared.sessions.count)
                row("Files", .files, .files, count: nil)
            }
            Section {
                ForEach(model.panel.groups, id: \.id) { group in
                    GroupSidebarRow(model: model, group: group)
                        .tag(SidebarItem.group(id: group.id))
                        .listRowBackground(highlight(.group(id: group.id)))
                }
            } header: {
                HStack {
                    Text("Groups")
                    Spacer()
                    Button("New Group", systemImage: "plus") { model.newGroup() }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                        .help("New Group")
                }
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

    private func row(_ title: LocalizedStringKey, _ icon: IconKey, _ item: SidebarItem, count: Int?,
                     filled: Bool = false) -> some View {
        Label {
            Text(title)
        } icon: {
            Image(icon: icon, filled: filled).symbolRenderingMode(.hierarchical)
        }
        .badge(count ?? 0)
        .tag(item)
        .listRowBackground(highlight(item))
    }

    private func highlight(_ item: SidebarItem) -> some View {
        SwiftUI.Group {
            if snapshot && model.sidebar == item {
                RoundedRectangle(cornerRadius: Theme.rowRadius).fill(.quaternary).padding(.horizontal, Theme.spacing)
            }
        }
    }
}

/// A user group: drop hosts on it, rename inline, delete from the context menu.
private struct GroupSidebarRow: View {
    @Bindable var model: MainWindowModel
    let group: Group
    @FocusState private var editing: Bool
    @State private var targeted = false

    var body: some View {
        Label {
            if model.renamingGroup == group.id {
                TextField("Group Name", text: $model.groupDraft)
                    .focused($editing)
                    .onSubmit { model.commitRename() }
                    .onExitCommand { model.renamingGroup = nil }
                    .onAppear { editing = true }
            } else {
                Text(group.name).lineLimit(1)
            }
        } icon: {
            Image(icon: .group, filled: targeted).symbolRenderingMode(.hierarchical)
        }
        .badge(group.hostIds.count)
        .dropDestination(for: String.self) { ids, _ in model.drop(ids, on: group.id) } isTargeted: { targeted = $0 }
        .contextMenu {
            Button("Rename…", systemImage: "pencil") { model.startRename(group) }
            Divider()
            Button("Delete Group", systemImage: "trash", role: .destructive) { model.deleteGroup(group.id) }
        }
        .accessibilityElement(children: .combine)
        .accessibilityValue(Text("\(group.hostIds.count) hosts"))
        .accessibilityAction(named: Text("Rename")) { model.startRename(group) }
        .accessibilityAction(named: Text("Delete Group")) { model.deleteGroup(group.id) }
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
            Image(icon: source.item == .ssh ? .hostSsh : source.item == .manual ? .hostManual : .hostEc2)
                .symbolRenderingMode(.hierarchical)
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
                HStack(spacing: 4) {
                    Label {
                        Text(host.name).fontWeight(.medium)
                    } icon: {
                        Image(icon: host.icon)
                            .symbolRenderingMode(.hierarchical)
                            .foregroundStyle(host.kind == .ec2 ? Theme.teal : .secondary)
                    }
                    if model.panel.isFavorite(host.id) {
                        Image(icon: .favorite, filled: true)
                            .font(.caption)
                            .foregroundStyle(.yellow)
                            .accessibilityLabel(Text("Favorite"))
                    }
                }
                .draggable(host.id)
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
            if let id = ids.first, let host = model.rows.first(where: { $0.id == id }) {
                HostMenu(model: model, host: host)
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
    let host: HostSummary
    private var id: HostSummary.ID { host.id }

    var body: some View {
        Button("Connect", systemImage: IconKey.terminal.symbol()) {
            model.selection = id
            model.connect()
        }
        Menu("Connect With") {
            ConnectMethodButtons(kind: host.kind) { model.selection = id; model.connect(method: $0) }
        }
        Button("Browse Files", systemImage: IconKey.files.symbol()) { model.browseFiles(host) }
        Divider()
        Button("Copy Connect Command", systemImage: IconKey.copy.symbol()) {
            model.selection = id
            model.copyCommand()
        }
        Divider()
        LibraryMenuItems(panel: model.panel, host: host, edit: { model.editHost(id) })
    }
}

/// Favorite, Add to Group, power and console items shared by the panel and main window menus.
struct LibraryMenuItems: View {
    let panel: PanelModel
    let host: HostSummary
    /// The panel leaves power out: its confirmation sheet lives in the main window.
    var power = true
    var edit: (() -> Void)?

    var body: some View {
        let favorite = panel.isFavorite(host.id)
        Button(favorite ? "Remove from Favorites" : "Add to Favorites",
               systemImage: IconKey.favorite.symbol(filled: !favorite)) { panel.toggleFavorite(host.id) }
        Menu("Add to Group") {
            ForEach(panel.groups, id: \.id) { g in
                let member = g.hostIds.contains(host.id)
                Toggle(g.name, isOn: Binding(get: { member }, set: { panel.setMember(g.id, host.id, $0) }))
            }
            if !panel.groups.isEmpty { Divider() }
            Button("New Group") { panel.createGroup(String(localized: "New Group"), adding: host.id) }
        }
        if host.kind == .ec2 {
            Divider()
            Button("SSH Settings…", systemImage: IconKey.hostSsh.symbol()) { panel.editSsh(host.id, title: host.name) }
            if power, !panel.readOnly {
                PowerMenuItems(panel: panel, host: host)
            }
            Button("Open in AWS Console", systemImage: IconKey.console.symbol()) { panel.openConsole(host.id) }
        }
        if host.kind == .manual, let edit {
            Divider()
            Button("Edit Host…", systemImage: "pencil", action: edit)
            Button("Delete Host", systemImage: "trash", role: .destructive) { panel.deleteManualHost(host.id) }
        }
    }
}

/// Start for stopped instances, Stop and Reboot for running ones. Hidden in read-only mode by the caller.
struct PowerMenuItems: View {
    let panel: PanelModel
    let host: HostSummary
    /// Runs after a request, e.g. the panel opens the main window where the confirmation sheet shows.
    var then: () -> Void = {}

    var body: some View {
        if host.state != .running {
            Button("Start…", systemImage: PowerAction.start.symbol) { panel.requestPower(host.id, .start); then() }
        }
        if host.state != .stopped {
            Button("Stop…", systemImage: PowerAction.stop.symbol, role: .destructive) { panel.requestPower(host.id, .stop); then() }
            Button("Reboot…", systemImage: PowerAction.reboot.symbol, role: .destructive) {
                panel.requestPower(host.id, .reboot)
                then()
            }
        }
    }
}

private struct ConnectWithButtons: View {
    let model: MainWindowModel

    var body: some View {
        ConnectMethodButtons(kind: model.selectedHost?.kind ?? .ec2) { model.connect(method: $0) }
    }
}

/// The Connect With choices for a host kind: EC2 offers SSH over SSM, SSM Shell and SSH (config alias).
struct ConnectMethodButtons: View {
    let kind: HostKind
    let connect: (ConnectMethod) -> Void

    var body: some View {
        if kind == .ec2 {
            Button("SSH over SSM") { connect(.sshOverSsm) }
            Button("SSM Shell") { connect(.ssmShell) }
        }
        Button("SSH") { connect(.ssh) }
    }
}

// MARK: Toolbar

/// Toolbar actions; their keyboard shortcuts implement PLAN §5.1 for the window.
private struct MainToolbar: ToolbarContent {
    @Bindable var model: MainWindowModel

    var body: some ToolbarContent {
        // Terminal and Files have their own toolbar items; host actions there have nothing to act on.
        if model.sidebar.showsHosts {
            hostItems
        }
    }

    @ToolbarContentBuilder private var hostItems: some ToolbarContent {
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
        if model.sidebar != .tunnels {
            // Tunnels has its own ⌘N (New Tunnel).
            ToolbarItem(placement: .primaryAction) {
                Button("Add Host", systemImage: "plus") { model.addHost() }
                    .keyboardShortcut("n")
                    .help("Add Host (⌘N)")
            }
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
                HostHeader(host: host, favorite: model.panel.isFavorite(host.id)) { model.panel.toggleFavorite(host.id) }
                ActionButtons(model: model)
                if host.kind == .ec2 {
                    AwsActionButtons(panel: model.panel, host: host)
                }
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
    let favorite: Bool
    let toggleFavorite: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            Image(icon: host.icon)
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
            Spacer(minLength: 0)
            Button(favorite ? "Remove from Favorites" : "Add to Favorites",
                   systemImage: IconKey.favorite.symbol(filled: favorite), action: toggleFavorite)
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .font(.title3)
                .foregroundStyle(favorite ? .yellow : .secondary)
                .contentTransition(.symbolEffect(.replace))
                .help(favorite ? "Remove from Favorites (⌘D)" : "Add to Favorites (⌘D)")
                .accessibilityValue(favorite ? Text("Favorite") : Text("Not Favorite"))
        }
    }
}

/// EC2-only inspector actions: power (hidden in read-only mode) and the AWS Console link.
private struct AwsActionButtons: View {
    let panel: PanelModel
    let host: HostSummary

    var body: some View {
        HStack(spacing: Theme.spacing) {
            if !panel.readOnly {
                if host.state != .running {
                    button(.start)
                }
                if host.state != .stopped {
                    button(.stop)
                    button(.reboot)
                }
            }
            Spacer(minLength: 0)
            Button("Open in AWS Console", systemImage: IconKey.console.symbol()) { panel.openConsole(host.id) }
                .labelStyle(.iconOnly)
                .buttonStyle(.bordered)
                .help("Open in AWS Console")
        }
        .controlSize(.small)
    }

    private func button(_ action: PowerAction) -> some View {
        Button(role: action.isDestructive ? .destructive : nil) { panel.requestPower(host.id, action) } label: {
            Label(action.title, systemImage: action.symbol)
        }
        .buttonStyle(.bordered)
        .fixedSize()
        .help(Text("\(action.title) Instance…"))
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
                ?? (detail.summary.kind == .manual ? String(localized: "Added Manually") : String(localized: "SSH Config")))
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
            Button("Toggle Favorite") { model?.toggleFavorite() }
                .keyboardShortcut("d")
                .disabled(model?.selection == nil)
        }
    }
}

#if DEBUG
#Preview("Main Window") {
    MainWindowView(model: .sample())
        .frame(width: 1000, height: 560)
}

#Preview("Main Window, Inspector") {
    MainWindowView(model: .sample(inspector: true))
        .frame(width: 1200, height: 640)
}
#endif
