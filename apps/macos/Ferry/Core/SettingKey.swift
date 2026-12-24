/// Keys in the core's settings table. The core reads `terminal` and `ssh.resolve_on_demand` today.
enum SettingKey {
    static let terminal = "terminal"
    static let resolveOnDemand = "ssh.resolve_on_demand"
    static let logLevel = "log_level"
    /// `"true"` hides and blocks EC2 power actions (core: ferry_core::aws::power::READ_ONLY_SETTING).
    static let readOnly = "read_only"
    /// How Connect reaches online EC2 hosts: `SshOverSsm` (default) or `SsmShell` (core: connect::EC2_METHOD_SETTING).
    static let ec2Method = "connect.ec2"
    /// `"false"` stops the built-in terminal from listing ports listening on SSH-over-SSM hosts.
    static let detectPorts = "ports.detect"

    /// `"true"` forwards every port detected on the host automatically.
    static func autoForward(_ hostID: String) -> String { "ports.auto.\(hostID)" }

    /// `"false"` skips the profile during refresh.
    static func scan(_ profile: String) -> String { "aws.scan.\(profile)" }
    /// Comma-separated regions; empty means every enabled region.
    static func regions(_ profile: String) -> String { "aws.regions.\(profile)" }
    /// Absolute path that overrides the detected binary.
    static func path(_ tool: String) -> String { "path.\(tool)" }
}
