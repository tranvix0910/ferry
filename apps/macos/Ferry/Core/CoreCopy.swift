import Foundation

// The core returns error kinds; the shell owns the English copy (PLAN §7).

extension FfiError {
    var message: String {
        switch self {
        case let .SsoExpired(profile):
            String(localized: "SSO session for \(profile) expired. Sign in again.")
        case let .Aws(code, message):
            String(localized: "AWS error \(code): \(message)")
        case let .AwsConfig(message):
            String(localized: "AWS config problem: \(message)")
        case let .Storage(message):
            String(localized: "Ferry could not read its cache: \(message)")
        case .UnknownHost:
            String(localized: "This host is no longer in the cache. Refresh and try again.")
        case .NotReachableViaSsm:
            String(localized: "Not reachable via SSM. Use Connect With > SSH.")
        case let .MissingBinary(binary):
            String(localized: "\(binary) was not found. Install it or set its path in Settings > Advanced.")
        case let .Invalid(field, value):
            String(localized: "Invalid \(field): \(value)")
        case let .Io(message):
            message
        case let .Sftp(kind, detail):
            sftpMessage(kind, detail)
        case let .PortInUse(port, by, pid):
            by.isEmpty
                ? String(localized: "Port \(String(port)) is already in use.")
                : String(localized: "Port \(String(port)) is in use by \(by) (PID \(String(pid))).")
        }
    }
}

/// Copy for `FfiError.Sftp` kinds (core: ferry_core::sftp::SftpError, tunnel::classify).
private func sftpMessage(_ kind: String, _ detail: String) -> String {
    switch kind {
    case "Password":
        String(localized: "Files needs a key: ssh cannot ask for a password here. Choose a key file in the host's SSH Settings.")
    case "Auth":
        String(localized: "The host refused the SSH user or key. Check the host's SSH Settings; a key with a passphrase must be in ssh-agent. (\(detail))")
    case "HostKey":
        String(localized: "The host's key is not known yet, or it changed. Connect once with SSH in a terminal to check it, then try again.")
    case "Denied": String(localized: "Permission denied on the host.")
    case "NotFound": String(localized: "No such file or folder on the host.")
    case "NotAFile": String(localized: "Only regular files can be transferred, not folders.")
    case "Exists": String(localized: "The file already exists on the host.")
    case "Cancelled": String(localized: "Transfer cancelled.")
    case "Closed": String(localized: "The connection to the host was lost.")
    default: detail.isEmpty ? String(localized: "SFTP failed.") : String(localized: "SFTP failed: \(detail)")
    }
}

extension ErrorInfo {
    var isSsoExpired: Bool { code == "SsoExpired" }

    var summary: String {
        switch code {
        case "SsoExpired": String(localized: "SSO session expired. Sign in again.")
        case "AwsConfig": String(localized: "AWS config problem")
        case "AccessDenied", "UnauthorizedOperation": String(localized: "Access denied. Check the profile's IAM permissions.")
        default: String(localized: "Scan failed (\(code))")
        }
    }
}

/// Copy for any error thrown by `CoreBridge`.
func errorMessage(_ error: Error) -> String {
    (error as? FfiError)?.message ?? error.localizedDescription
}

extension HostSummary: Identifiable {
    /// `aws:<account>:<region>:<instance-id>` ids carry the account and instance id.
    private var awsParts: [Substring] { id.split(separator: ":") }

    var accountId: String? { kind == .ec2 && awsParts.count == 4 ? String(awsParts[1]) : nil }
    var instanceId: String? { kind == .ec2 && awsParts.count == 4 ? String(awsParts[3]) : nil }

    /// Secondary line: instance id or hostname, then private IP.
    var detailLine: String {
        [instanceId, address].compactMap(\.self).joined(separator: " · ")
    }
}

extension PowerAction {
    var title: String {
        switch self {
        case .start: String(localized: "Start")
        case .stop: String(localized: "Stop")
        case .reboot: String(localized: "Reboot")
        }
    }

    var symbol: String {
        switch self {
        case .start: "play.circle"
        case .stop: "stop.circle"
        case .reboot: "arrow.clockwise.circle"
        }
    }

    /// Stop and Reboot interrupt sessions, so their buttons use the destructive style.
    var isDestructive: Bool { self != .start }

    func confirmTitle(_ host: String) -> String {
        switch self {
        case .start: String(localized: "Start \(host)?")
        case .stop: String(localized: "Stop \(host)?")
        case .reboot: String(localized: "Reboot \(host)?")
        }
    }

    func doneMessage(_ host: String) -> String {
        switch self {
        case .start: String(localized: "Starting \(host)")
        case .stop: String(localized: "Stopping \(host)")
        case .reboot: String(localized: "Rebooting \(host)")
        }
    }
}

extension HostSummary {
    var icon: IconKey {
        switch kind {
        case .ec2: .hostEc2
        case .ssh: .hostSsh
        case .manual: .hostManual
        }
    }

    /// One VoiceOver phrase for a row: name, kind, state and SSM status (never color alone).
    var accessibilityDescription: String {
        var parts = [name, kindTitle]
        switch state {
        case .running: parts.append(String(localized: "Running"))
        case .stopped: parts.append(String(localized: "Stopped"))
        case .pending: parts.append(String(localized: "Pending"))
        case .unknown: break
        }
        if kind == .ec2 {
            let ssmText = switch ssm {
            case .online: String(localized: "SSM Online")
            case .connectionLost: String(localized: "SSM Lost")
            case .notManaged: String(localized: "No SSM")
            }
            parts.append(ssmText)
        }
        if !detailLine.isEmpty { parts.append(detailLine) }
        return parts.joined(separator: ", ")
    }
}
