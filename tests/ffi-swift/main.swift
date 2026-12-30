// FFI proof: hello, async ping, one callback, one typed error, and the v0.1 surface (no network).
import Foundation

final class Listener: EventListener, @unchecked Sendable {
    let got = DispatchSemaphore(value: 0)
    func onEvent(event: CoreEvent) {
        precondition(event == .hostsChanged, "unexpected event \(event)")
        got.signal()
    }
}

let listener = Listener()
let core = try FerryCore(listener: listener)

let greeting = try core.hello(name: "Swift")
precondition(greeting == "Hello, Swift!", greeting)
precondition(listener.got.wait(timeout: .now() + 5) == .success, "no callback")

do {
    _ = try core.hello(name: "")
    preconditionFailure("expected FfiError")
} catch FfiError.Invalid(let field, _) {
    precondition(field == "name")
}

let pong = await core.ping(delayMs: 10)
precondition(pong == "pong after 10 ms", pong)
_ = core.search(query: "", filter: .all, limit: 10)
_ = core.recentHosts(limit: 5)
precondition(core.hostDetail(id: "ssh:ferry-test-missing") == nil)
do {
    _ = try core.connectCommand(id: "ssh:-oProxyCommand=x", method: nil)
    preconditionFailure("expected FfiError.Invalid")
} catch FfiError.Invalid(let field, _) {
    precondition(field == "host id")
}
// Profile editing round trip; run.sh points AWS_CONFIG_FILE and AWS_SHARED_CREDENTIALS_FILE at temp files.
try core.createSsoProfile(input: SsoProfileInput(
    name: "ffi-sso", startUrl: "https://example.awsapps.com/start", ssoRegion: "us-east-1",
    accountId: "111111111111", roleName: "Dev", region: "eu-west-1"))
try core.createKeyProfile(input: KeyProfileInput(
    name: "ffi-key", accessKeyId: "AKIAIOSFODNN7EXAMPLE",
    secretAccessKey: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", sessionToken: nil, region: nil))
var kinds = Dictionary(uniqueKeysWithValues: try await core.profiles().map { ($0.name, $0.kind) })
precondition(kinds["ffi-sso"] == .sso && kinds["ffi-key"] == .static, "\(kinds)")
let deleted = try core.deleteProfile(name: "ffi-key")
let again = try core.deleteProfile(name: "ffi-key")
precondition(deleted && !again)
kinds = Dictionary(uniqueKeysWithValues: try await core.profiles().map { ($0.name, $0.kind) })
precondition(kinds["ffi-key"] == nil && kinds["ffi-sso"] == .sso, "\(kinds)")
let line = try core.profileSwitchCommand(profile: "ffi-sso", shell: .posix)
precondition(line.hasSuffix("; export AWS_PROFILE='ffi-sso'"), line)

print("swift ffi ok: \(greeting) / \(pong) / callback received / typed error")
