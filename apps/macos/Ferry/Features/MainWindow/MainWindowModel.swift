import Foundation
import Observation

/// Main window sidebar rows (PLAN §5.1): All Hosts, Recent, Favorites, Tunnels, groups, then one row per source.
enum SidebarItem: Hashable {
    case all, recent, favorites, tunnels, terminal, files
    case group(id: String)
    case aws(profile: String)
    case ssh, manual

    /// Terminal and Files have their own toolbar, and no host for the inspector to describe.
    var showsHosts: Bool { self != .terminal && self != .files }
}

/// One Sources row: an AWS profile or the SSH config.
struct SourceRow: Identifiable, Equatable {
    var id: SidebarItem { item }
    let item: SidebarItem
    let title: String
    let caption: String?
    let count: Int
    let error: ErrorInfo?
}

/// State for the main window. Search, connect and copy go through the core and `PanelModel`, never the view.
@MainActor @Observable
final class MainWindowModel {
    var sidebar: SidebarItem = .all
    var query = "" {
        didSet { if query != oldValue { Task { await reload() } } }
    }
    var selection: HostSummary.ID? {
        didSet { if selection != oldValue { Task { await loadDetail() } } }
    }
    var sortOrder = [KeyPathComparator(\HostSummary.name)]
    var showInspector = true
    /// Cmd-Return shows the Connect With dialog for the selected host.
    var showConnectWith = false
    /// Group being renamed in the sidebar, and the draft name.
    var renamingGroup: String?
    var groupDraft = ""
    private(set) var detail: HostDetail?

    let panel: PanelModel
    let files: FilesModel
    private let bridge: CoreBridge?
    private(set) var all: [HostSummary] = []
    private(set) var found: [HostSummary] = []
    private(set) var recent: [HostSummary] = []
    private(set) var profiles: [String] = []
    private var generation = 0

    init(panel: PanelModel, bridge: CoreBridge? = .shared, files: FilesModel? = nil) {
        self.panel = panel
        self.bridge = bridge
        self.files = files ?? FilesModel(bridge: bridge)
    }

    /// Hosts for the selected sidebar row and query, sorted by the table's sort order.
    var rows: [HostSummary] {
        let ids = Set(found.map(\.id))
        let rows: [HostSummary] = switch sidebar {
        case .all: found
        case .recent: query.isEmpty ? recent : recent.filter { ids.contains($0.id) }
        case .favorites: found.filter { panel.isFavorite($0.id) }
        case .tunnels, .terminal, .files: []
        case let .group(id):
            found.filter { [members = Set(panel.groups.first { $0.id == id }?.hostIds ?? [])] in members.contains($0.id) }
        case let .aws(profile): found.filter { $0.kind == .ec2 && $0.profile == profile }
        case .ssh: found.filter { $0.kind == .ssh }
        case .manual: found.filter { $0.kind == .manual }
        }
        return rows.sorted(using: sortOrder)
    }

    var selectedHost: HostSummary? {
        selection.flatMap { id in all.first { $0.id == id } ?? recent.first { $0.id == id } }
    }

    /// One row per AWS profile (with account id), then the SSH config, with counts and scan errors.
    var sources: [SourceRow] {
        let errors = panel.sourceErrors
        let names = profiles.isEmpty ? Array(Set(all.compactMap(\.profile))).sorted() : profiles
        let aws = names.map { name in
            SourceRow(
                item: .aws(profile: name), title: name,
                caption: panel.accounts[name] ?? all.first { $0.profile == name }?.accountId,
                count: all.count { $0.kind == .ec2 && $0.profile == name },
                error: errors[name] ?? errors.first { $0.key.hasPrefix(name + "/") }?.value)
        }
        let ssh = SourceRow(item: .ssh, title: String(localized: "SSH Config"), caption: "~/.ssh/config",
                            count: all.count { $0.kind == .ssh }, error: errors["ssh"])
        let manual = all.count { $0.kind == .manual }
        return aws + [ssh] + (manual == 0 ? [] : [
            SourceRow(item: .manual, title: String(localized: "Manual Hosts"), caption: nil, count: manual, error: nil),
        ])
    }

    // MARK: Loading

    func start() async {
        await panel.start()
        if let bridge, let list = try? await bridge.profiles() {
            profiles = list.map(\.name).sorted()
        }
        await reload()
    }

    func reload() async {
        guard let bridge else { return }
        generation += 1
        let mine = generation
        let query = query
        let all = await bridge.search("")
        let found = query.isEmpty ? all : await bridge.search(query)
        let recent = await bridge.recentHosts(limit: 50)
        guard mine == generation else { return } // a newer keystroke already reloaded
        self.all = all
        self.found = found
        self.recent = recent
        if selection.map({ id in !rows.contains { $0.id == id } }) ?? true {
            selection = rows.first?.id
        }
        await loadDetail()
    }

    private func loadDetail() async {
        guard let bridge, let id = selection else {
            if bridge != nil { detail = nil }
            return
        }
        let detail = await bridge.hostDetail(id)
        if selection == id { self.detail = detail }
    }

    // MARK: Actions

    func connect(method: ConnectMethod? = nil) {
        showConnectWith = false
        guard let id = selection else { return }
        panel.connect(hostID: id, method: method)
    }

    /// Opens the host in Files. SSH over SSM needs a user and key for the instance: ask once, like Connect.
    func browseFiles(_ host: HostSummary) {
        sidebar = .files
        Task {
            if let bridge, host.kind == .ec2, host.ssm == .online,
               (try? await bridge.sshSettings(host.id).saved) == false {
                panel.editSsh(host.id, title: host.name) { [files] in Task { await files.connect(host) } }
                return
            }
            await files.connect(host)
        }
    }

    func copyCommand() {
        guard let id = selection else { return }
        panel.copyCommand(hostID: id)
    }

    func refresh() async {
        await panel.refresh()
    }

    func toggleFavorite() {
        if let id = selection { panel.toggleFavorite(id) }
    }

    func addHost() {
        Task { panel.hostEditor = await panel.manualHostEditor() }
    }

    func editHost(_ id: String) {
        Task { panel.hostEditor = await panel.manualHostEditor(editing: id) }
    }

    func newGroup() {
        panel.createGroup(String(localized: "New Group"))
    }

    func startRename(_ group: Group) {
        groupDraft = group.name
        renamingGroup = group.id
    }

    func commitRename() {
        if let id = renamingGroup { panel.renameGroup(id, groupDraft) }
        renamingGroup = nil
    }

    func deleteGroup(_ id: String) {
        if sidebar == .group(id: id) { sidebar = .all }
        panel.deleteGroup(id)
    }

    /// Drop target for host ids dragged from the table.
    func drop(_ hostIDs: [String], on groupID: String) -> Bool {
        let known = Set(all.map(\.id))
        let ids = hostIDs.filter(known.contains)
        for id in ids { panel.setMember(groupID, id, true) }
        return !ids.isEmpty
    }
}

extension HostSummary {
    // Sort keys for the main window table: `KeyPathComparator` needs non-optional Comparable values.
    var kindTitle: String {
        switch kind {
        case .ec2: String(localized: "EC2")
        case .ssh: String(localized: "SSH")
        case .manual: String(localized: "Manual")
        }
    }

    /// Instance id for EC2, hostname or IP for SSH.
    var instanceOrHost: String { instanceId ?? address ?? "" }
    /// The core puts the private IP first in `address` for EC2; SSH hosts have none.
    var privateIp: String { kind == .ec2 ? address ?? "" : "" }
    var regionText: String { region ?? "" }

    var stateRank: Int {
        switch state {
        case .running: 0
        case .pending: 1
        case .stopped: 2
        case .unknown: 3
        }
    }

    var ssmRank: Int {
        guard kind == .ec2 else { return 3 }
        return switch ssm {
        case .online: 0
        case .connectionLost: 1
        case .notManaged: 2
        }
    }
}

#if DEBUG
extension MainWindowModel {
    /// Preview and screenshot model: sample data, no core.
    static func sample(sidebar: SidebarItem = .all, inspector: Bool = false, files: FilesModel? = nil,
                       tunnels: [TunnelView] = []) -> MainWindowModel {
        let panel = PanelModel.sample(ssoExpired: true)
        panel.tunnels.replace(with: tunnels)
        let m = MainWindowModel(panel: panel, bridge: nil, files: files)
        m.all = SampleData.hosts
        m.found = SampleData.hosts
        m.recent = Array(SampleData.hosts.prefix(2))
        m.profiles = SampleData.profiles.map(\.name)
        m.sidebar = sidebar
        m.showInspector = inspector
        m.selection = SampleData.hosts[0].id
        m.detail = SampleData.detail(SampleData.hosts[0])
        return m
    }
}
#endif
