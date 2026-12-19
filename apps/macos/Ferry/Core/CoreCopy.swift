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
        case let .PortInUse(port, by, pid):
            by.isEmpty
                ? String(localized: "Port \(String(port)) is already in use.")
                : String(localized: "Port \(String(port)) is in use by \(by) (PID \(String(pid))).")
        }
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
