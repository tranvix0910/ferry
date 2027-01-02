#if DEBUG
import Foundation
/// Sample hosts for previews and screenshots. Account ids and addresses are fictional.
enum SampleData {
    static let hosts: [HostSummary] = [
        ec2("api-gateway-prod", "123456789012", "us-east-1", "i-0a1b2c3d4e5f67890", "10.0.12.34", "prod", .running, .online),
        ec2("payments-worker", "123456789012", "us-east-1", "i-0f9e8d7c6b5a43210", "10.0.14.7", "prod", .running, .online),
        ec2("batch-reports", "123456789012", "us-east-1", "i-0123456789abcdef0", "10.0.20.91", "prod", .stopped, .notManaged),
        ec2("analytics-api", "123456789012", "eu-west-1", "i-0aa11bb22cc33dd44", "10.8.3.15", "prod", .running, .connectionLost),
        ec2("dev-sandbox", "210987654321", "ap-southeast-1", "i-0fedcba9876543210", "172.31.4.20", "dev", .pending, .online),
        HostSummary(id: "ssh:bastion", name: "bastion", kind: .ssh, state: .unknown, ssm: .notManaged, os: .linux,
                    address: "bastion.example.com", profile: nil, region: nil),
        HostSummary(id: "ssh:homelab", name: "homelab", kind: .ssh, state: .unknown, ssm: .notManaged, os: .linux,
                    address: "192.168.1.20", profile: nil, region: nil),
        HostSummary(id: "manual:5f1c2a", name: "lab-box", kind: .manual, state: .unknown, ssm: .notManaged, os: .linux,
                    address: "10.0.0.9", profile: nil, region: nil),
    ]

    static let groups: [Group] = [
        Group(id: "g1", name: "Payments", hostIds: [hosts[0].id, hosts[1].id]),
        Group(id: "g2", name: "Lab", hostIds: [hosts[6].id, hosts[7].id]),
    ]

    static let manualHost = ManualHost(id: "manual:5f1c2a", name: "lab-box", hostname: "10.0.0.9", user: "admin",
                                       port: 2200, identity: "/Users/me/.ssh/lab_ed25519")

    static func powerPlan(_ action: PowerAction = .stop, production: Bool = true) -> PowerPlan {
        PowerPlan(hostName: hosts[0].name, accountId: "123456789012", region: "us-east-1",
                  instanceId: "i-0a1b2c3d4e5f67890", action: action, requiresTypedName: production,
                  planToken: "sample-token")
    }

    /// Remote listing for the Files screen. Times are fixed, so renders do not change from run to run.
    static func files(_ path: String, uploaded: Bool = false) -> [SftpEntry] {
        func entry(_ name: String, _ kind: EntryKind, _ size: UInt64, _ daysAgo: Int64) -> SftpEntry {
            SftpEntry(name: name, path: path + "/" + name, kind: kind, link: false, size: size,
                      modifiedUnix: 1_798_621_200 - daysAgo * 86_400 - Int64(size % 30_000))
        }
        if path == "/var/www" {
            return [entry("api", .dir, 0, 1), entry("shared", .dir, 0, 12), entry("static", .dir, 0, 30),
                    entry("health.txt", .file, 64, 41), entry("nginx.conf", .file, 2_318, 41)]
        }
        let new = uploaded ? [entry("release-0.6.0.tar.gz", .file, 48_300_000, 0)] : []
        return [entry("config", .dir, 0, 2), entry("logs", .dir, 0, 0), entry("public", .dir, 0, 9),
                entry(".env.example", .file, 412, 60), entry("docker-compose.yml", .file, 1_894, 9),
                entry("package.json", .file, 2_761, 9), entry("README.md", .file, 5_120, 60)]
            + new + [entry("server.js", .file, 18_432, 2)]
    }

    static let profiles: [AwsProfile] = [
        AwsProfile(name: "dev", kind: .sso, region: "ap-southeast-1"),
        AwsProfile(name: "prod", kind: .ssoSession, region: "us-east-1"),
        AwsProfile(name: "staging", kind: .sso, region: "us-west-2"),
    ]

    /// Tunnel presets in each status. "Up for 2h 14m" is relative to now.
    static var tunnels: [TunnelView] {
        let now = Int64(Date.now.timeIntervalSince1970)
        func preset(_ id: String, _ name: String, _ via: Int, _ method: TunnelMethod, _ local: UInt16,
                    _ remote: String?, _ port: UInt16) -> TunnelPreset {
            TunnelPreset(id: id, name: name, viaHostId: hosts[via].id, method: method, localPort: local,
                         remoteHost: remote, remotePort: port, autoReconnect: true, startOnLaunch: id == "t1")
        }
        return [
            TunnelView(preset: preset("t1", "Orders DB", 0, .ssm, 5433, "orders.cluster-abc.rds.amazonaws.com", 5432),
                       status: .up(sinceUnix: now - 8040)),
            TunnelView(preset: preset("t2", "Grafana", 1, .ssm, 3000, nil, 3000),
                       status: .reconnecting(attempt: 3, nextInSecs: 4)),
            TunnelView(preset: preset("t3", "Homelab Redis", 6, .ssh, 6380, "localhost", 6379),
                       status: .failed(kind: "Auth", detail: "Permission denied (publickey)")),
            TunnelView(preset: preset("t4", "Reports API", 2, .ssm, 8081, nil, 8080), status: .stopped),
        ]
    }

    /// Inspector details for a sample host. Ids and addresses are fictional.
    static func detail(_ host: HostSummary) -> HostDetail {
        let ec2 = host.kind == .ec2
        return HostDetail(
            summary: host, accountId: host.accountId, instanceId: host.instanceId,
            vpcId: ec2 ? "vpc-0abc1234def567890" : nil, subnetId: ec2 ? "subnet-0123abcd4567ef890" : nil,
            alias: ec2 ? nil : host.name, hostname: ec2 ? nil : host.address, user: ec2 ? nil : "ubuntu",
            port: ec2 ? nil : 22, privateIp: ec2 ? host.address : nil, publicIp: nil, publicDns: nil,
            tags: ec2 ? [Tag(key: "Name", value: host.name), Tag(key: "env", value: host.profile ?? ""),
                         Tag(key: "team", value: "platform")] : [],
            lastSeenUnix: 1_797_552_000, defaultMethod: ec2 && host.ssm == .online ? .ssmShell : .ssh)
    }

    private static func ec2(_ name: String, _ account: String, _ region: String, _ instance: String, _ ip: String,
                            _ profile: String, _ state: HostState, _ ssm: SsmStatus) -> HostSummary {
        HostSummary(id: "aws:\(account):\(region):\(instance)", name: name, kind: .ec2, state: state, ssm: ssm,
                    os: .linux, address: ip, profile: profile, region: region)
    }
}
#endif
