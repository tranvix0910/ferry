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
        #expect(model.sections.map(\.id) == ["recent", "prod/us-east-1", "prod/eu-west-1", "dev/ap-southeast-1", "ssh"])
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
        #expect(sources.map(\.title) == ["dev", "prod", "staging", "SSH Config"])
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
}
