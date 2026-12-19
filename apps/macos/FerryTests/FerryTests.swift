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
}
