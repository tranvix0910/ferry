#if DEBUG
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
    ]

    static let profiles: [AwsProfile] = [
        AwsProfile(name: "dev", kind: .sso, region: "ap-southeast-1"),
        AwsProfile(name: "prod", kind: .ssoSession, region: "us-east-1"),
        AwsProfile(name: "staging", kind: .sso, region: "us-west-2"),
    ]

    private static func ec2(_ name: String, _ account: String, _ region: String, _ instance: String, _ ip: String,
                            _ profile: String, _ state: HostState, _ ssm: SsmStatus) -> HostSummary {
        HostSummary(id: "aws:\(account):\(region):\(instance)", name: name, kind: .ec2, state: state, ssm: ssm,
                    os: .linux, address: ip, profile: profile, region: region)
    }
}
#endif
