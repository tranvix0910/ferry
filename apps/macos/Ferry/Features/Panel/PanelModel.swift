import AppKit
import Observation

/// A titled group of hosts in the panel: Recent, Favorites, a user group, one AWS profile + region, or the SSH config.
struct HostSection: Identifiable {
    enum Kind { case recent, favorites, group, aws, ssh, manual }
    let id: String
    let kind: Kind
    let title: String
    var caption: String?
    var error: ErrorInfo?
    var hosts: [HostSummary]
}

/// A row is unique per section: a recent host also appears under its source.
struct RowID: Hashable {
    let section: String
    let host: String
}

struct ScanProgress: Equatable {
    var done: UInt32
    var total: UInt32
}

/// Native SSO sign-in in progress: the code the user confirms in the browser, or why it failed.
struct DeviceCodeState: Equatable {
    var profile: String
    var userCode: String
    var verificationUri: String
    var error: String?
}

/// A power action waiting for the user's confirmation. `plan` comes from the core's two-step check.
struct PowerRequest: Identifiable {
    var id: String { plan.planToken }
    let plan: PowerPlan
    /// AWS profile to rescan afterwards, so the new state shows.
    var profile: String?
    var typedName = ""
    var error: String?
    var running = false

    var canConfirm: Bool {
        !running && (!plan.requiresTypedName || typedName.trimmingCharacters(in: .whitespaces) == plan.hostName)
    }
}

@MainActor @Observable
final class PanelModel {
    var query = "" {
        didSet { if query != oldValue { Task { await reload() } } }
    }
    var selection: RowID?
    /// Row showing the Connect With menu (⌘↩).
    var connectWithRow: RowID?
    /// Short-lived feedback such as "Copied" or a connect error.
    private(set) var notice: String?
    private(set) var hosts: [HostSummary] = []
    private(set) var recent: [HostSummary] = []
    private(set) var progress: ScanProgress?
    /// Failing sources from the last scan, keyed `<profile>`, `<profile>/<region>` or `ssh`.
    private(set) var sourceErrors: [String: ErrorInfo] = [:]
    private(set) var signingIn: String?
    /// Shown by `DeviceCodeController` while native sign-in waits for the browser.
    var deviceCode: DeviceCodeState? {
        didSet { if (deviceCode == nil) != (oldValue == nil) { onDeviceCodeChange?(deviceCode != nil) } }
    }
    var onDeviceCodeChange: ((Bool) -> Void)?
    private(set) var favorites: Set<String> = []
    private(set) var groups: [Group] = []
    /// Settings > Advanced > Read-Only Mode hides power actions; the core refuses them too.
    var readOnly = false
    /// Presented by the main window as a confirmation sheet.
    var powerRequest: PowerRequest?
    /// Add Host / Edit Host sheet, presented by the main window.
    var hostEditor: ManualHostEditorModel?
    /// SSH Settings sheet for an EC2 host, presented by the main window.
    var sshSetup: SshSetupModel?
    /// Bumped to ask the app to show the main window (for sheets the panel cannot host).
    private(set) var windowRequests = 0
    /// Profile -> account id and instance count, from the cache. Settings shows these.
    private(set) var accounts: [String: String] = [:]
    private(set) var hostCounts: [String: Int] = [:]
    /// Bumped on every `hostsChanged` event, so other views (main window) know to reload.
    private(set) var revision = 0
    /// Bumped on every connect, so Quick Search can close.
    private(set) var connects = 0

    let tunnels: TunnelsModel
    /// Nil in previews and tests: no notifications, no network watching.
    private let notifier: Notifier?
    private var watcher: NetworkWatcher?
    private let bridge: CoreBridge?
    private var started = false
    private var generation = 0

    init(bridge: CoreBridge? = .shared) {
        self.bridge = bridge
        tunnels = TunnelsModel(bridge: bridge)
        notifier = bridge == nil ? nil : Notifier()
        notifier?.onSignIn = { [weak self] profile in Task { await self?.signIn(profile) } }
    }

    var isScanning: Bool { progress != nil }

    /// Recent, Favorites and groups (empty query only), then one section per source.
    var sections: [HostSection] {
        var out: [HostSection] = []
        if query.isEmpty {
            if !recent.isEmpty {
                out.append(HostSection(id: "recent", kind: .recent, title: String(localized: "Recent"), hosts: recent))
            }
            let favs = hosts.filter { favorites.contains($0.id) }
            if !favs.isEmpty {
                out.append(HostSection(id: "favorites", kind: .favorites, title: String(localized: "Favorites"), hosts: favs))
            }
            for g in groups {
                let members = Set(g.hostIds)
                let list = hosts.filter { members.contains($0.id) }
                if !list.isEmpty { out.append(HostSection(id: "group:\(g.id)", kind: .group, title: g.name, hosts: list)) }
            }
        }
        var bySource: [String: Int] = [:]
        for host in hosts {
            let key = switch host.kind {
            case .ec2: "\(host.profile ?? "")/\(host.region ?? "")"
            case .ssh: "ssh"
            case .manual: "manual"
            }
            if let i = bySource[key] {
                out[i].hosts.append(host)
                continue
            }
            bySource[key] = out.count
            let section = switch host.kind {
            case .ec2:
                HostSection(
                    id: key, kind: .aws, title: host.profile ?? String(localized: "AWS"),
                    caption: [host.accountId.map { String(localized: "Account \($0)") }, host.region]
                        .compactMap(\.self).joined(separator: " · "),
                    error: sourceErrors[key] ?? sourceErrors[host.profile ?? ""], hosts: [host])
            case .ssh:
                HostSection(id: key, kind: .ssh, title: String(localized: "SSH Config"), caption: "~/.ssh/config",
                            error: sourceErrors["ssh"], hosts: [host])
            case .manual:
                HostSection(id: key, kind: .manual, title: String(localized: "Manual Hosts"), hosts: [host])
            }
            out.append(section)
        }
        return out
    }

    var rows: [RowID] {
        sections.flatMap { s in s.hosts.map { RowID(section: s.id, host: $0.id) } }
    }

    /// Profiles whose SSO session expired, for the Sign In banner.
    var expiredProfiles: [String] {
        Set(sourceErrors.filter { $0.value.isSsoExpired }.keys.map(profileName)).sorted()
    }

    /// Other failing sources, for the error badge.
    var failedSources: [(source: String, error: ErrorInfo)] {
        sourceErrors.filter { !$0.value.isSsoExpired }.sorted { $0.key < $1.key }.map { ($0.key, $0.value) }
    }

    func host(_ row: RowID) -> HostSummary? {
        hosts.first { $0.id == row.host } ?? recent.first { $0.id == row.host }
    }

    // MARK: Lifecycle

    /// Loads the cache, starts listening for core events, then scans in the background.
    func start() async {
        guard !started, let bridge else { return }
        started = true
        Task { [weak self] in
            for await event in bridge.events {
                self?.handle(event)
            }
        }
        watcher = NetworkWatcher { Task { await bridge.networkChanged() } }
        await tunnels.load()
        await reload()
        await refresh()
    }

    func handle(_ event: CoreEvent) {
        switch event {
        case .hostsChanged:
            revision += 1
            Task { await reload() }
        case let .scanProgress(done, total):
            progress = ScanProgress(done: done, total: total)
        case let .error(source, error):
            sourceErrors[source] = error
        case let .tunnelChanged(view):
            tunnelChanged(view)
        case let .ssoExpiring(profile, minutesLeft):
            ssoExpiring(profile, minutesLeft)
        case let .deviceCode(profile, userCode, verificationUri):
            deviceCode = DeviceCodeState(profile: profile, userCode: userCode, verificationUri: verificationUri)
        }
    }

    func tunnelChanged(_ view: TunnelView) {
        if let alert = tunnels.apply(view) { notifier?.tunnel(alert, name: view.preset.name) }
    }

    func ssoExpiring(_ profile: String, _ minutesLeft: UInt32) {
        notifier?.ssoExpiring(profile: profile, minutesLeft: minutesLeft)
    }

    func reload() async {
        guard let bridge else { return }
        generation += 1
        let mine = generation
        let query = query
        let all = await bridge.search("")
        let found = query.isEmpty ? all : await bridge.search(query)
        let recent = query.isEmpty ? await bridge.recentHosts() : []
        let favorites = await bridge.favorites()
        let groups = await bridge.groups()
        let readOnly = await bridge.setting(SettingKey.readOnly) == "true"
        guard mine == generation else { return } // a newer keystroke already reloaded
        hosts = found
        self.recent = recent
        self.favorites = Set(favorites)
        self.groups = groups
        self.readOnly = readOnly
        accounts = Dictionary(all.compactMap { h in h.profile.flatMap { p in h.accountId.map { (p, $0) } } },
                              uniquingKeysWith: { a, _ in a })
        hostCounts = Dictionary(grouping: all.compactMap(\.profile), by: \.self).mapValues(\.count)
        if let selection, rows.contains(selection) { return }
        selection = rows.first
    }

    // MARK: Actions

    /// Scans every enabled source. `profiles` limits the AWS part to those profiles.
    func refresh(profiles only: [String]? = nil) async {
        guard let bridge, !isScanning else { return }
        progress = ScanProgress(done: 0, total: 0)
        defer { progress = nil }
        do {
            let scopes: [RefreshScope]
            if let only {
                scopes = only.isEmpty ? [] : [.aws(profiles: only)]
                sourceErrors = sourceErrors.filter { !only.contains(profileName($0.key)) }
            } else {
                let all = try await bridge.profiles().map(\.name)
                var enabled: [String] = []
                for p in all where await bridge.setting(SettingKey.scan(p)) != "false" {
                    enabled.append(p)
                }
                // `.aws(profiles: [])` means every profile, so an empty selection scans SSH only.
                scopes = enabled.count == all.count ? [.all] : [.ssh] + (enabled.isEmpty ? [] : [.aws(profiles: enabled)])
                sourceErrors = [:]
            }
            for scope in scopes {
                let summary = try await bridge.refresh(scope)
                for s in summary.sources {
                    sourceErrors[s.source] = s.error
                }
            }
        } catch {
            show(errorMessage(error))
        }
    }

    func refreshSsh() async {
        guard let bridge else { return }
        do { _ = try await bridge.refresh(.ssh) } catch { show(errorMessage(error)) }
    }

    func move(_ delta: Int) {
        let rows = rows
        guard !rows.isEmpty else { return }
        let i = selection.flatMap(rows.firstIndex(of:)) ?? -delta
        selection = rows[min(max(i + delta, 0), rows.count - 1)]
    }

    func connect(_ row: RowID? = nil, method: ConnectMethod? = nil) {
        guard let row = row ?? selection, let host = host(row) else { return }
        connect(hostID: host.id, method: method)
    }

    func connect(hostID: String, method: ConnectMethod? = nil) {
        connectWithRow = nil
        connects += 1
        guard let bridge else { return }
        Task {
            do {
                // SSH over SSM needs a user and key for this instance: ask once, then connect.
                if let detail = await bridge.hostDetail(hostID), detail.summary.kind == .ec2,
                   (method ?? detail.defaultMethod) == .sshOverSsm,
                   (try? await bridge.sshSettings(hostID).saved) == false {
                    editSsh(hostID, title: detail.summary.name) { [weak self] in
                        self?.connect(hostID: hostID, method: .sshOverSsm)
                    }
                    return
                }
                if await bridge.setting(SettingKey.terminal) == TerminalModel.builtin {
                    let title = await bridge.hostDetail(hostID)?.summary.name ?? hostID
                    try await TerminalModel.shared.openConnect(hostID: hostID, title: title, method: method)
                } else {
                    try await bridge.connect(hostID, method: method)
                }
            } catch {
                show(errorMessage(error))
            }
        }
    }

    /// Shows the SSH Settings sheet in the main window; `then` runs after Save.
    func editSsh(_ hostID: String, title: String? = nil, then: (() -> Void)? = nil) {
        guard let bridge else { return }
        sshSetup = SshSetupModel(hostID: hostID, title: title ?? hosts.first { $0.id == hostID }?.name ?? hostID, bridge: bridge, then: then)
        windowRequests += 1
    }

    func copyCommand(_ row: RowID? = nil) {
        guard let row = row ?? selection, let host = host(row) else { return }
        copyCommand(hostID: host.id)
    }

    func copyCommand(hostID: String) {
        guard let bridge else { return }
        Task {
            do {
                // Redacted by the core: no session tokens reach the pasteboard.
                let command = try await bridge.connectCommand(hostID, method: nil)
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(command, forType: .string)
                show(String(localized: "Copied connect command"))
            } catch {
                show(errorMessage(error))
            }
        }
    }

    /// Native device flow; the core falls back to `aws sso login` itself when that fails.
    func signIn(_ profile: String) async {
        guard let bridge, signingIn == nil else { return }
        signingIn = profile
        defer { signingIn = nil }
        do {
            try await bridge.ssoLoginNative(profile)
            deviceCode = nil
            await refresh(profiles: [profile])
        } catch {
            let message = Self.signInFailure(profile, error)
            if deviceCode != nil { deviceCode?.error = message } else { show(message) }
        }
    }

    static func signInFailure(_ profile: String, _ error: Error) -> String {
        String(localized: "Sign-in failed: \(errorMessage(error)) Try `aws sso login --profile \(profile)` in Terminal.")
    }

    func copyDeviceCode() {
        guard let code = deviceCode?.userCode else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(code, forType: .string)
    }

    func openVerificationPage() {
        if let uri = deviceCode?.verificationUri, let url = URL(string: uri), url.scheme == "https" {
            NSWorkspace.shared.open(url)
        }
    }

    // MARK: Favorites and groups

    func isFavorite(_ id: String) -> Bool { favorites.contains(id) }

    func toggleFavorite(_ id: String) {
        // Optimistic, so the star flips at once; the core's HostsChanged reload confirms it.
        if favorites.remove(id) == nil { favorites.insert(id) }
        perform { _ = try await $0.toggleFavorite(id) }
    }

    func toggleFavoriteSelection() {
        if let row = selection { toggleFavorite(row.host) }
    }

    func createGroup(_ name: String, adding hostID: String? = nil) {
        let name = name.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else { return }
        perform {
            let g = try await $0.createGroup(name)
            if let hostID { try await $0.setMember(g.id, hostID, true) }
        }
    }

    func renameGroup(_ id: String, _ name: String) {
        let name = name.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else { return }
        perform { try await $0.renameGroup(id, name) }
    }

    func deleteGroup(_ id: String) {
        groups.removeAll { $0.id == id }
        perform { try await $0.deleteGroup(id) }
    }

    func setMember(_ groupID: String, _ hostID: String, _ member: Bool) {
        perform { try await $0.setMember(groupID, hostID, member) }
    }

    /// Runs a library change, then reloads (group calls do not send HostsChanged).
    private func perform(_ change: @escaping (CoreBridge) async throws -> Void) {
        guard let bridge else { return }
        Task {
            do { try await change(bridge) } catch { show(errorMessage(error)) }
            revision += 1
            await reload()
        }
    }

    // MARK: Manual hosts

    /// Editor for a new host, or for an existing manual host (nil when `id` is not one).
    func manualHostEditor(editing id: String? = nil) async -> ManualHostEditorModel? {
        var existing: ManualHost?
        if let id {
            guard let bridge, let found = await bridge.manualHosts().first(where: { $0.id == id }) else { return nil }
            existing = found
        }
        return ManualHostEditorModel(editing: existing) { [weak self] host in
            guard let bridge = self?.bridge else { return }
            _ = try await bridge.saveManualHost(host)
        }
    }

    func deleteManualHost(_ id: String) {
        perform { try await $0.deleteManualHost(id) }
    }

    // MARK: Power and console

    /// Asks the core for a plan; the main window shows it as a confirmation sheet.
    func requestPower(_ hostID: String, _ action: PowerAction) {
        guard let bridge, !readOnly else { return }
        Task {
            do {
                let plan = try await bridge.powerPlan(hostID, action)
                powerRequest = PowerRequest(plan: plan, profile: hosts.first { $0.id == hostID }?.profile)
            } catch {
                show(errorMessage(error))
            }
        }
    }

    func confirmPower() async {
        guard let bridge, var request = powerRequest, request.canConfirm else { return }
        request.running = true
        powerRequest = request
        let typed = request.plan.requiresTypedName ? request.typedName.trimmingCharacters(in: .whitespaces) : nil
        do {
            try await bridge.powerExecute(request.plan.planToken, typedName: typed)
            powerRequest = nil
            show(request.plan.action.doneMessage(request.plan.hostName))
            if let profile = request.profile { await refresh(profiles: [profile]) }
        } catch {
            // Plans are single use: a failed confirm needs a fresh plan.
            request.running = false
            request.error = errorMessage(error)
            powerRequest = request
        }
    }

    func openConsole(_ hostID: String) {
        guard let bridge else { return }
        Task {
            if let s = await bridge.consoleUrl(hostID), let url = URL(string: s), url.scheme == "https" {
                NSWorkspace.shared.open(url)
            }
        }
    }

    private func show(_ message: String) {
        notice = message
        Task {
            try? await Task.sleep(for: .seconds(4))
            if notice == message { notice = nil }
        }
    }

    private func profileName(_ source: String) -> String {
        String(source.split(separator: "/").first ?? "")
    }
}

#if DEBUG
extension PanelModel {
    /// Preview and screenshot model: sample data, no core.
    static func sample(query: String = "", scanning: Bool = false, ssoExpired: Bool = true, tunnels: Bool = false,
                       deviceCode: Bool = false, power: PowerPlan? = nil) -> PanelModel {
        let m = PanelModel(bridge: nil)
        m.hosts = SampleData.hosts.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
        m.recent = query.isEmpty ? Array(SampleData.hosts.prefix(2)) : []
        m.query = query
        m.selection = m.rows.first
        m.progress = scanning ? ScanProgress(done: 2, total: 5) : nil
        if ssoExpired {
            m.sourceErrors = ["staging": ErrorInfo(code: "SsoExpired", message: "")]
        }
        m.favorites = [SampleData.hosts[0].id, SampleData.hosts[5].id]
        m.groups = SampleData.groups
        m.accounts = ["prod": "123456789012", "dev": "210987654321"]
        m.hostCounts = ["prod": 3, "dev": 1]
        m.tunnels.replace(with: tunnels ? SampleData.tunnels : [])
        if deviceCode {
            m.deviceCode = DeviceCodeState(profile: "staging", userCode: "WDJB-MJHT",
                                           verificationUri: "https://my-sso.awsapps.com/start/#/device")
        }
        if let power { m.powerRequest = PowerRequest(plan: power, typedName: "api-gateway") }
        return m
    }
}
#endif
