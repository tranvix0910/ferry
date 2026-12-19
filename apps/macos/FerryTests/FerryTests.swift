import Foundation
import Testing
@testable import Ferry

struct FerryTests {
    @Test func doctorOutputParses() {
        let out = Doctor.parse("data dir: /Users/me/Library/Application Support/Ferry\nSsh: /usr/bin/ssh\nAwsCli: not found\n")
        #expect(out["data dir"] == "/Users/me/Library/Application Support/Ferry")
        #expect(out["Ssh"] == "/usr/bin/ssh")
        #expect(out["AwsCli"] == "not found")
    }

    @Test func awsHostIdGivesAccountAndInstance() {
        let host = SampleData.hosts[0]
        #expect(host.accountId == "123456789012")
        #expect(host.instanceId == "i-0a1b2c3d4e5f67890")
        #expect(host.detailLine == "i-0a1b2c3d4e5f67890 · 10.0.12.34")
        #expect(SampleData.hosts.last?.accountId == nil)
    }

    @MainActor @Test func sectionsGroupBySourceWithRecentFirst() {
        let model = PanelModel.sample()
        #expect(model.sections.map(\.id) == ["recent", "favorites", "group:g1", "group:g2", "prod/us-east-1",
                                              "prod/eu-west-1", "dev/ap-southeast-1", "ssh", "manual"])
        #expect(model.expiredProfiles == ["staging"])
        model.move(1)
        #expect(model.selection == model.rows[1])
        model.move(-5)
        #expect(model.selection == model.rows[0])
    }

    @Test func quickSearchFrameIsCenteredAndOnScreen() {
        let size = CGSize(width: 640, height: 440)
        let visible = CGRect(x: 0, y: 0, width: 1440, height: 875)
        let frame = QuickSearchController.frame(size: size, in: visible)
        #expect(frame.midX == visible.midX)
        #expect(frame.midY > visible.midY)
        #expect(visible.contains(frame))
        // A short screen clamps the panel inside instead of pushing it off the top.
        let short = CGRect(x: 100, y: 50, width: 800, height: 460)
        #expect(short.contains(QuickSearchController.frame(size: size, in: short)))
    }

    @MainActor @Test func mainWindowFiltersBySidebarAndSorts() {
        let model = MainWindowModel.sample()
        #expect(model.rows.count == SampleData.hosts.count)
        #expect(model.rows.map(\.name) == model.rows.map(\.name).sorted())
        model.sidebar = .aws(profile: "dev")
        #expect(model.rows.map(\.name) == ["dev-sandbox"])
        model.sidebar = .ssh
        #expect(model.rows.allSatisfy { $0.kind == .ssh })
        model.sidebar = .recent
        #expect(model.rows.count == 2)
        model.sidebar = .all
        model.sortOrder = [KeyPathComparator(\HostSummary.stateRank)]
        #expect(model.rows.first?.state == .running)
        #expect(model.rows.last?.state == .unknown)
    }

    @MainActor @Test func mainWindowSourcesShowAccountsCountsAndErrors() {
        let sources = MainWindowModel.sample().sources
        #expect(sources.map(\.title) == ["dev", "prod", "staging", "SSH Config", "Manual Hosts"])
        #expect(sources[1].caption == "123456789012")
        #expect(sources[1].count == 4)
        #expect(sources[2].error?.isSsoExpired == true)
        #expect(sources[3].count == 2)
    }

    @MainActor @Test func tunnelAlertsFireOnFailureAndRecovery() {
        let model = TunnelsModel(bridge: nil)
        var view = SampleData.tunnels[3]
        view.status = .starting
        #expect(model.apply(view) == nil)
        view.status = .up(sinceUnix: 0)
        #expect(model.apply(view) == nil) // first Up is not a reconnect
        view.status = .reconnecting(attempt: 1, nextInSecs: 2)
        #expect(model.apply(view) == nil)
        view.status = .up(sinceUnix: 10)
        #expect(model.apply(view) == .reconnected)
        view.status = .failed(kind: "Auth", detail: "")
        #expect(model.apply(view) == .failed(kind: "Auth", detail: ""))
        #expect(model.apply(view) == nil) // repeated failure does not notify twice
        #expect(model.menuBarIcon == "MenuBarIcon-error")
        view.status = .stopped
        model.apply(view)
        #expect(model.menuBarIcon == "MenuBarIcon")
        #expect(model.active.isEmpty)
    }

    @Test func tunnelStatusCopy() {
        let now = Date(timeIntervalSince1970: 10_000)
        #expect(TunnelStatus.up(sinceUnix: 10_000 - 8040).title(now: now) == "Up for 2h 14m")
        #expect(TunnelStatus.reconnecting(attempt: 3, nextInSecs: 4).title() == "Reconnecting in 4s (attempt 3)")
        #expect(TunnelStatus.failed(kind: "PortInUse", detail: "").title() == "Failed: local port in use")
        #expect(SampleData.tunnels[1].preset.route(via: "bastion") == "localhost:3000 → bastion:3000 via bastion")
    }

    @MainActor @Test func tunnelEditorValidatesAndDefaultsMethod() {
        let editor = TunnelEditorModel(tunnels: .sample())
        #expect(!editor.canSave)
        editor.name = "DB"
        editor.choose(SampleData.hosts[5]) // ssh host
        #expect(editor.method == .ssh)
        editor.choose(SampleData.hosts[0]) // SSM online
        #expect(editor.method == .ssm)
        editor.localPort = "70000"
        editor.remotePort = "5432"
        #expect(!editor.canSave)
        editor.localPort = "5433"
        #expect(editor.canSave)
        #expect(TunnelEditorModel.port("0") == nil)
    }

    @MainActor @Test func favoritesAndGroupsFilterSidebarAndSections() {
        let model = MainWindowModel.sample(sidebar: .favorites)
        #expect(Set(model.rows.map(\.id)) == [SampleData.hosts[0].id, SampleData.hosts[5].id])
        model.sidebar = .group(id: "g1")
        #expect(model.rows.map(\.name) == ["api-gateway-prod", "payments-worker"])
        model.sidebar = .manual
        #expect(model.rows.map(\.kind) == [.manual])
        #expect(model.sources.last?.item == .manual)
        // Sections for favorites and groups hide while searching.
        let panel = PanelModel.sample(query: "api", ssoExpired: false)
        #expect(!panel.sections.contains { $0.kind == .favorites || $0.kind == .group })
        // Toggling flips at once, before the core answers.
        panel.toggleFavorite(SampleData.hosts[3].id)
        #expect(panel.isFavorite(SampleData.hosts[3].id))
        panel.toggleFavorite(SampleData.hosts[3].id)
        #expect(!panel.isFavorite(SampleData.hosts[3].id))
    }

    @MainActor @Test func manualHostEditorValidates() async {
        let saved = Box()
        let editor = ManualHostEditorModel { saved.host = $0 }
        #expect(editor.isNew && editor.port == "22")
        #expect(editor.message(.name) != nil && editor.message(.hostname) != nil)
        #expect(editor.visibleMessage(.name) == nil) // untouched fields stay quiet
        editor.name = " lab-box "
        editor.hostname = "-oProxyCommand=x"
        #expect(editor.message(.hostname) == "Cannot start with a dash.")
        editor.hostname = "10.0.0.9"
        editor.user = "me@host"
        #expect(editor.message(.user) != nil)
        editor.user = ""
        editor.port = "70000"
        #expect(!editor.isValid)
        editor.port = "2200"
        editor.identity = "~/.ssh/id"
        #expect(editor.message(.identity) != nil)
        editor.identity = ""
        #expect(await editor.commit())
        #expect(saved.host == ManualHost(id: "", name: "lab-box", hostname: "10.0.0.9", user: "", port: 2200, identity: ""))
    }

    @Test func powerRequestNeedsTypedNameForProduction() {
        var prod = PowerRequest(plan: SampleData.powerPlan(.stop, production: true))
        #expect(!prod.canConfirm)
        prod.typedName = "api-gateway"
        #expect(!prod.canConfirm)
        prod.typedName = "api-gateway-prod "
        #expect(prod.canConfirm)
        prod.running = true
        #expect(!prod.canConfirm)
        #expect(PowerRequest(plan: SampleData.powerPlan(.start, production: false)).canConfirm)
        #expect(PowerAction.stop.isDestructive && !PowerAction.start.isDestructive)
    }

    @MainActor @Test func deviceCodeEventShowsSheetAndRowReadsAsOnePhrase() {
        let model = PanelModel(bridge: nil)
        var shown: [Bool] = []
        model.onDeviceCodeChange = { shown.append($0) }
        model.handle(.deviceCode(profile: "dev", userCode: "ABCD-EFGH", verificationUri: "https://x.awsapps.com/start"))
        #expect(model.deviceCode?.userCode == "ABCD-EFGH")
        model.deviceCode = nil
        #expect(shown == [true, false])
        #expect(SampleData.hosts[3].accessibilityDescription
            == "analytics-api, EC2, Running, SSM Lost, i-0aa11bb22cc33dd44 · 10.8.3.15")
    }
}

@MainActor private final class Box {
    var host: ManualHost?
}
