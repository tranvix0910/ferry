import SwiftUI

/// Menu bar panel: glass search field, grouped results, glass footer (PLAN §5.1, §5.2).
struct PanelView: View {
    @Bindable var model: PanelModel

    var body: some View {
        VStack(spacing: 0) {
            PanelHeader(model: model)
            Divider()
            PanelContent(model: model)
            Divider()
            PanelFooter(model: model)
        }
        .frame(width: Theme.panelWidth, height: Theme.panelHeight)
        .task { await model.start() }
    }
}

// MARK: Header

private struct PanelHeader: View {
    @Bindable var model: PanelModel
    @Namespace private var glass
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: Theme.spacing) {
            GlassGroup(spacing: Theme.spacing) {
                HStack(spacing: Theme.spacing) {
                    HostSearchField(model: model) {
                        if model.query.isEmpty { dismiss() } else { model.query = "" }
                    }
                    .padding(.horizontal, 12)
                    .frame(height: 36)
                    .glassControl()
                    .glassEffectID("search", in: glass)
                    if !model.query.isEmpty {
                        Text("\(model.hosts.count) Results")
                            .font(.callout.monospacedDigit())
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, 12)
                            .frame(height: 36)
                            .glassControl()
                            .glassEffectID("results", in: glass)
                            .accessibilityLabel(Text("\(model.hosts.count) results"))
                    }
                }
                .animation(.smooth(duration: 0.25), value: model.query.isEmpty)
            }
            if let progress = model.progress {
                ScanProgressView(progress: progress)
            }
        }
        .padding(Theme.spacing * 2)
    }
}

/// Search field with the keyboard model shared by the panel and Quick Search:
/// type, Up/Down, Return connects, Cmd-Return Connect With, Cmd-C copies the command.
struct HostSearchField: View {
    @Bindable var model: PanelModel
    var font: Font = .title3
    let escape: () -> Void
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: Theme.spacing) {
            Image(systemName: "magnifyingglass")
                .font(font)
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            TextField("Search Hosts", text: $model.query, prompt: Text("Search hosts, instance IDs, IPs"))
                .textFieldStyle(.plain)
                .font(font)
                .focused($focused)
                .onSubmit { model.connect() }
                .onKeyPress(.upArrow) { model.move(-1); return .handled }
                .onKeyPress(.downArrow) { model.move(1); return .handled }
                .onKeyPress(.return, phases: .down) { press in
                    guard press.modifiers.contains(.command) else { return .ignored }
                    model.connectWithRow = model.selection
                    return .handled
                }
                .onKeyPress(characters: ["c", "d"], phases: .down) { press in
                    guard press.modifiers == .command else { return .ignored }
                    if press.characters == "d" { model.toggleFavoriteSelection() } else { model.copyCommand() }
                    return .handled
                }
                .onKeyPress(.escape) { escape(); return .handled }
            if !model.query.isEmpty {
                Button("Clear Search", systemImage: "xmark.circle.fill") { model.query = "" }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .foregroundStyle(.secondary)
                    .help("Clear Search")
            }
        }
        .onAppear { focused = true }
    }
}

private struct ScanProgressView: View {
    let progress: ScanProgress

    var body: some View {
        HStack(spacing: Theme.spacing) {
            if progress.total > 0 {
                ProgressView(value: Double(progress.done), total: Double(progress.total))
                    .progressViewStyle(.linear)
                Text("Scanning \(progress.done) of \(progress.total)")
            } else {
                ProgressView().controlSize(.mini)
                Text("Scanning Sources")
                Spacer()
            }
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .accessibilityElement(children: .combine)
    }
}

// MARK: Content

struct PanelContent: View {
    @Bindable var model: PanelModel

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2, pinnedViews: .sectionHeaders) {
                    ForEach(model.expiredProfiles, id: \.self) { profile in
                        SsoBanner(profile: profile, signingIn: model.signingIn == profile) {
                            Task { await model.signIn(profile) }
                        }
                        .padding(.bottom, Theme.spacing)
                    }
                    if !model.failedSources.isEmpty {
                        SourceErrorsBadge(errors: model.failedSources)
                            .padding(.bottom, Theme.spacing)
                    }
                    if !model.tunnels.active.isEmpty, model.query.isEmpty {
                        Section {
                            ForEach(model.tunnels.active, id: \.preset.id) { view in
                                ActiveTunnelRow(tunnels: model.tunnels, view: view)
                            }
                        } header: {
                            PanelSectionHeader(title: "Active Tunnels", icon: .tunnel, count: model.tunnels.active.count)
                        }
                    }
                    ForEach(model.sections) { section in
                        Section {
                            ForEach(section.hosts) { host in
                                let row = RowID(section: section.id, host: host.id)
                                HostRow(host: host, selected: model.selection == row,
                                        favorite: model.isFavorite(host.id)) { model.toggleFavorite(host.id) }
                                    .id(row)
                                    .onTapGesture(count: 2) { model.connect(row) }
                                    .onTapGesture { model.selection = row }
                                    .contextMenu { HostActions(model: model, row: row) }
                                    .popover(isPresented: Binding(
                                        get: { model.connectWithRow == row },
                                        set: { if !$0 { model.connectWithRow = nil } }
                                    ), arrowEdge: .trailing) {
                                        ConnectWithMenu(model: model, row: row)
                                    }
                            }
                        } header: {
                            SectionHeader(section: section)
                        }
                    }
                }
                .padding(.horizontal, Theme.spacing)
                .padding(.vertical, Theme.spacing)
            }
            .scrollIndicators(.automatic)
            .overlay { emptyState }
            .onChange(of: model.selection) { _, row in
                if let row { proxy.scrollTo(row) }
            }
        }
        .frame(maxHeight: .infinity)
    }

    @ViewBuilder private var emptyState: some View {
        if model.sections.isEmpty, !model.isScanning {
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

private struct SectionHeader: View {
    let section: HostSection

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Image(icon: icon)
                .symbolRenderingMode(.hierarchical)
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            Text(section.title)
                .font(.subheadline.weight(.semibold))
            if let caption = section.caption, !caption.isEmpty {
                Text(caption)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: Theme.spacing)
            if let error = section.error {
                Label("Scan Failed", systemImage: IconKey.warning.symbol())
                    .font(.caption)
                    .foregroundStyle(.orange)
                    .help(error.summary)
            } else {
                Text("\(section.hosts.count)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.tertiary)
                    .accessibilityLabel(Text("\(section.hosts.count) hosts"))
            }
        }
        .padding(.horizontal, Theme.spacing)
        .padding(.top, Theme.spacing)
        .padding(.bottom, 4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.bar)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private var icon: IconKey {
        switch section.kind {
        case .recent: .recent
        case .favorites: .favorite
        case .group: .group
        case .aws: .hostEc2
        case .ssh: .hostSsh
        case .manual: .hostManual
        }
    }
}

/// Section header without a source: Active Tunnels.
private struct PanelSectionHeader: View {
    let title: LocalizedStringKey
    let icon: IconKey
    let count: Int

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Image(icon: icon)
                .symbolRenderingMode(.hierarchical)
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            Text(title).font(.subheadline.weight(.semibold))
            Spacer(minLength: Theme.spacing)
            Text("\(count)")
                .font(.caption.monospacedDigit())
                .foregroundStyle(.tertiary)
                .accessibilityHidden(true)
        }
        .padding(.horizontal, Theme.spacing)
        .padding(.top, Theme.spacing)
        .padding(.bottom, 4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.bar)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

/// Compact tunnel row for the panel: name, route, status and a start/stop switch.
private struct ActiveTunnelRow: View {
    let tunnels: TunnelsModel
    let view: TunnelView

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: view.status.symbol)
                .symbolRenderingMode(.hierarchical)
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(view.status.tint)
                .frame(width: 32, height: 32)
                .background(.quaternary.opacity(0.6), in: .rect(cornerRadius: Theme.rowRadius))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(view.preset.name).font(.body.weight(.medium)).lineLimit(1)
                Text(view.preset.route(via: tunnels.hostName(view.preset.viaHostId)))
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(view.preset.route(via: tunnels.hostName(view.preset.viaHostId)))
                TunnelStatusLabel(status: view.status, retry: { tunnels.setRunning(view.preset.id, true) })
            }
            .layoutPriority(1)
            Spacer(minLength: 4)
            TunnelToggle(model: tunnels, view: view)
        }
        .padding(.horizontal, Theme.spacing)
        .padding(.vertical, 6)
        .accessibilityElement(children: .contain)
    }
}

struct HostRow: View {
    let host: HostSummary
    let selected: Bool
    var favorite = false
    var toggleFavorite: (() -> Void)?
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 12) {
            Image(icon: host.icon)
                .symbolRenderingMode(.hierarchical)
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(host.kind == .ec2 ? Theme.teal : .secondary)
                .frame(width: 32, height: 32)
                .background(.quaternary.opacity(0.6), in: .rect(cornerRadius: Theme.rowRadius))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(host.name)
                    .font(.body.weight(.medium))
                    .lineLimit(1)
                Text(host.detailLine)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
            }
            .layoutPriority(1)
            Spacer(minLength: 4)
            VStack(alignment: .trailing, spacing: 4) {
                if host.kind == .ec2 {
                    SsmCapsule(status: host.ssm)
                }
                StateLabel(state: host.state)
            }
            .fixedSize()
            if let toggleFavorite {
                Button(favorite ? "Remove from Favorites" : "Add to Favorites",
                       systemImage: IconKey.favorite.symbol(filled: favorite), action: toggleFavorite)
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .foregroundStyle(favorite ? .yellow : .secondary)
                    .contentTransition(.symbolEffect(.replace))
                    .help(favorite ? "Remove from Favorites (⌘D)" : "Add to Favorites (⌘D)")
                    .accessibilityHidden(true) // exposed as a row action below
                    .opacity(favorite || hovering || selected ? 1 : 0) // fixed slot so badges never shift on hover
                    .allowsHitTesting(favorite || hovering || selected)
            }
        }
        .onHover { hovering = $0 }
        .padding(.horizontal, Theme.spacing)
        .padding(.vertical, 6)
        .background {
            if selected {
                RoundedRectangle(cornerRadius: Theme.rowRadius).fill(.tint.opacity(0.16))
                    .overlay(RoundedRectangle(cornerRadius: Theme.rowRadius).strokeBorder(.tint.opacity(0.35)))
            }
        }
        .contentShape(.rect(cornerRadius: Theme.rowRadius))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(host.accessibilityDescription))
        .accessibilityValue(favorite ? Text("Favorite") : Text(verbatim: ""))
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityHint(Text("Press Return to connect"))
        .accessibilityAction(named: favorite ? Text("Remove from Favorites") : Text("Add to Favorites")) {
            toggleFavorite?()
        }
    }
}

struct SsmCapsule: View {
    let status: SsmStatus

    var body: some View {
        let (title, symbol, tint): (LocalizedStringKey, String, Color) = switch status {
        case .online: ("SSM Online", "checkmark.circle.fill", .green)
        case .connectionLost: ("SSM Lost", "exclamationmark.circle.fill", .orange)
        case .notManaged: ("No SSM", "minus.circle", .secondary)
        }
        Label(title, systemImage: symbol)
            .symbolRenderingMode(.hierarchical)
            .font(.caption2.weight(.medium))
            .lineLimit(1)
            .fixedSize()
            .foregroundStyle(tint)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(tint.opacity(0.12), in: .capsule)
            .overlay(Capsule().strokeBorder(tint.opacity(0.25)))
    }
}

struct StateLabel: View {
    let state: HostState

    var body: some View {
        let (title, symbol, tint): (LocalizedStringKey?, String, Color) = switch state {
        case .running: ("Running", "play.circle", .green)
        case .stopped: ("Stopped", "stop.circle", .secondary)
        case .pending: ("Pending", "clock", .orange)
        case .unknown: (nil, "", .secondary)
        }
        if let title {
            Label(title, systemImage: symbol)
                .labelStyle(.titleAndIcon)
                .font(.caption2)
                .foregroundStyle(tint)
        }
    }
}

private struct SsoBanner: View {
    let profile: String
    let signingIn: Bool
    let signIn: () -> Void
    @Environment(\.glassSnapshot) private var snapshot

    var body: some View {
        HStack(spacing: 12) {
            Image(icon: .key)
                .symbolRenderingMode(.hierarchical)
                .font(.title3)
                .foregroundStyle(.orange)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text("SSO Session Expired")
                    .font(.callout.weight(.semibold))
                Text("Profile \(Text(profile).bold()) needs to sign in again.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: Theme.spacing)
            Button(action: signIn) {
                if signingIn { ProgressView().controlSize(.small) } else { Text("Sign In") }
            }
            .modifier(ProminentButton(glass: !snapshot))
            .tint(.orange)
            .disabled(signingIn)
        }
        .padding(12)
        .background(.orange.opacity(0.1), in: .rect(cornerRadius: Theme.rowRadius * 1.5))
        .overlay(RoundedRectangle(cornerRadius: Theme.rowRadius * 1.5).strokeBorder(.orange.opacity(0.3)))
        .accessibilityElement(children: .contain)
    }
}

/// Glass prominent button; offscreen snapshots fall back to bordered prominent, which they can draw.
struct ProminentButton: ViewModifier {
    let glass: Bool

    func body(content: Content) -> some View {
        if glass { content.buttonStyle(.glassProminent) } else { content.buttonStyle(.borderedProminent) }
    }
}

private struct SourceErrorsBadge: View {
    let errors: [(source: String, error: ErrorInfo)]

    var body: some View {
        Label {
            Text(errors.count == 1 ? "1 source failed to scan" : "\(errors.count) sources failed to scan")
        } icon: {
            Image(icon: .warning).symbolRenderingMode(.hierarchical)
        }
        .font(.caption)
        .foregroundStyle(.orange)
        .padding(.horizontal, Theme.spacing)
        .help(errors.map { "\($0.source): \($0.error.summary)" }.joined(separator: "\n"))
    }
}

private struct HostActions: View {
    let model: PanelModel
    let row: RowID
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button("Connect", systemImage: IconKey.terminal.symbol()) { model.connect(row) }
        Menu("Connect With") { methodButtons }
        Divider()
        Button("Copy Connect Command", systemImage: IconKey.copy.symbol()) { model.copyCommand(row) }
        if let host = model.host(row) {
            Divider()
            LibraryMenuItems(panel: model, host: host, power: false)
            if host.kind == .ec2, !model.readOnly {
                PowerMenuItems(panel: model, host: host) {
                    NSApp.activate()
                    openWindow(id: MainWindowView.id)
                }
            }
        }
    }

    @ViewBuilder private var methodButtons: some View {
        ConnectMethodButtons(kind: model.host(row)?.kind ?? .ec2) { model.connect(row, method: $0) }
    }
}

private struct ConnectWithMenu: View {
    let model: PanelModel
    let row: RowID

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Connect With")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
                .padding(.horizontal, Theme.spacing)
            if model.host(row)?.kind ?? .ec2 == .ec2 {
                Button { model.connect(row, method: .sshOverSsm) } label: {
                    Label("SSH over SSM", systemImage: IconKey.hostSsh.symbol()).frame(maxWidth: .infinity, alignment: .leading)
                }
                .keyboardShortcut("1", modifiers: [])
                Button { model.connect(row, method: .ssmShell) } label: {
                    Label("SSM Shell", systemImage: "lock.shield").frame(maxWidth: .infinity, alignment: .leading)
                }
                .keyboardShortcut("2", modifiers: [])
            }
            Button { model.connect(row, method: .ssh) } label: {
                Label("SSH", systemImage: "terminal").frame(maxWidth: .infinity, alignment: .leading)
            }
            .keyboardShortcut("3", modifiers: [])
        }
        .buttonStyle(.borderless)
        .symbolRenderingMode(.hierarchical)
        .padding(Theme.spacing)
        .frame(width: 180)
    }
}

// MARK: Footer

private struct PanelFooter: View {
    let model: PanelModel
    @Environment(\.openSettings) private var openSettings
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        GlassGroup(spacing: Theme.spacing) {
            HStack(spacing: Theme.spacing) {
                GlassIconButton(title: "Refresh", icon: .refresh, shortcut: "r", spinning: model.isScanning) {
                    Task { await model.refresh() }
                }
                .disabled(model.isScanning)
                Spacer()
                Text(model.notice ?? String(localized: "\(model.hosts.count) Hosts"))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
                    .multilineTextAlignment(.center)
                    .contentTransition(.opacity)
                    .accessibilityAddTraits(.updatesFrequently)
                Spacer()
                GlassIconButton(title: "Open Ferry", icon: .host, shortcut: "0") {
                    NSApp.activate()
                    openWindow(id: MainWindowView.id)
                }
                GlassIconButton(title: "Settings", icon: .settings, shortcut: ",") {
                    NSApp.activate()
                    openSettings()
                }
                GlassIconButton(title: "Quit Ferry", icon: .power, shortcut: "q") {
                    NSApp.terminate(nil)
                }
            }
        }
        .padding(.horizontal, Theme.spacing * 2)
        .padding(.vertical, 12)
    }
}

#if DEBUG
#Preview("Panel") {
    PanelView(model: .sample())
}

#Preview("Panel, Tunnels") {
    PanelView(model: .sample(ssoExpired: false, tunnels: true))
}

#Preview("Panel, Searching") {
    PanelView(model: .sample(query: "api", scanning: true, ssoExpired: false))
}

#Preview("Panel, Empty") {
    PanelView(model: PanelModel(bridge: nil))
}

#Preview("Host Row") {
    VStack {
        ForEach(SampleData.hosts.prefix(3)) {
            HostRow(host: $0, selected: $0.id == SampleData.hosts[0].id, favorite: $0.id == SampleData.hosts[0].id) {}
        }
    }
    .padding()
    .frame(width: Theme.panelWidth)
}
#endif
