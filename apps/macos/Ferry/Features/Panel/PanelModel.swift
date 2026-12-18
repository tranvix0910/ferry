import AppKit
import Observation

/// A titled group of hosts in the panel: one AWS profile + region, the SSH config, or Recent.
struct HostSection: Identifiable {
    enum Kind { case recent, aws, ssh }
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

    /// Recent hosts (empty query only), then one section per source.
    var sections: [HostSection] {
        var out: [HostSection] = []
        if query.isEmpty, !recent.isEmpty {
            out.append(HostSection(id: "recent", kind: .recent, title: String(localized: "Recent"), hosts: recent))
        }
        var bySource: [String: Int] = [:]
        for host in hosts {
            let key = host.kind == .ec2 ? "\(host.profile ?? "")/\(host.region ?? "")" : "ssh"
            if let i = bySource[key] {
                out[i].hosts.append(host)
                continue
            }
            bySource[key] = out.count
            out.append(host.kind == .ec2
                ? HostSection(
                    id: key, kind: .aws, title: host.profile ?? String(localized: "AWS"),
                    caption: [host.accountId.map { String(localized: "Account \($0)") }, host.region]
                        .compactMap(\.self).joined(separator: " · "),
                    error: sourceErrors[key] ?? sourceErrors[host.profile ?? ""], hosts: [host])
                : HostSection(id: key, kind: .ssh, title: String(localized: "SSH Config"), caption: "~/.ssh/config",
                              error: sourceErrors["ssh"], hosts: [host]))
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
        guard mine == generation else { return } // a newer keystroke already reloaded
        hosts = found
        self.recent = recent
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
                try await bridge.connect(hostID, method: method)
            } catch {
                show(errorMessage(error))
            }
        }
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

    func signIn(_ profile: String) async {
        guard let bridge, signingIn == nil else { return }
        signingIn = profile
        defer { signingIn = nil }
        do {
            try await bridge.ssoLogin(profile)
            await refresh(profiles: [profile])
        } catch {
            show(errorMessage(error))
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
    static func sample(query: String = "", scanning: Bool = false, ssoExpired: Bool = true, tunnels: Bool = false) -> PanelModel {
        let m = PanelModel(bridge: nil)
        m.hosts = SampleData.hosts.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
        m.recent = query.isEmpty ? Array(SampleData.hosts.prefix(2)) : []
        m.query = query
        m.selection = m.rows.first
        m.progress = scanning ? ScanProgress(done: 2, total: 5) : nil
        if ssoExpired {
            m.sourceErrors = ["staging": ErrorInfo(code: "SsoExpired", message: "")]
        }
        m.accounts = ["prod": "123456789012", "dev": "210987654321"]
        m.hostCounts = ["prod": 3, "dev": 1]
        m.tunnels.replace(with: tunnels ? SampleData.tunnels : [])
        return m
    }
}
#endif
