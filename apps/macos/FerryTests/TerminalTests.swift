import Foundation
import Testing
@testable import Ferry

struct TerminalTests {
    @Test func environmentSetsProfileAndTerminal() {
        let env = TerminalModel.environment(
            base: ["PATH": "/usr/bin", "AWS_PROFILE": "old", "FERRY_DATA_DIR": "/tmp/x", "__CF_USER_TEXT_ENCODING": "0x1"],
            profile: "work")
        #expect(env.contains("AWS_PROFILE=work"))
        #expect(env.contains("TERM=xterm-256color"))
        #expect(env.contains("PATH=/usr/bin"))
        #expect(env.contains("LANG=en_US.UTF-8"))
        #expect(!env.contains { $0.hasPrefix("FERRY_DATA_DIR=") || $0.hasPrefix("__CF") })
    }

    @Test func noProfileClearsInheritedOne() {
        let env = TerminalModel.environment(base: ["AWS_PROFILE": "old"], profile: nil)
        #expect(!env.contains { $0.hasPrefix("AWS_PROFILE=") })
    }

    @Test func loginShellFallsBackToZsh() {
        #expect(TerminalModel.loginShell(["SHELL": "/opt/homebrew/bin/fish"]) == "/opt/homebrew/bin/fish")
        #expect(TerminalModel.loginShell(["SHELL": "fish"]) == "/bin/zsh")
        #expect(TerminalModel.loginShell([:]) == "/bin/zsh")
    }

    @MainActor @Test func profileFormNeedsFieldsPerKind() {
        let form = ProfileEditorModel(bridge: nil)
        form.name = "dev"
        #expect(!form.canCreate)
        form.startURL = "https://example.awsapps.com/start"
        form.accountID = "111111111111"
        form.roleName = "Dev"
        #expect(form.canCreate)
        form.kind = .accessKey
        #expect(!form.canCreate)
        form.accessKeyID = "AKIAIOSFODNN7EXAMPLE"
        form.secretAccessKey = "secret"
        #expect(form.canCreate)
        form.name = "  "
        #expect(!form.canCreate)
    }
}

/// Real processes in the terminal view (PTY), no UI.
@MainActor
struct TerminalSessionTests {
    private func text(_ s: TerminalSession) -> String {
        String(decoding: s.view.getBufferAsData(), as: UTF8.self)
    }

    private func wait(for needle: String, in s: TerminalSession, seconds: Double) async -> Bool {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline {
            if text(s).contains(needle) { return true }
            try? await Task.sleep(for: .milliseconds(100))
        }
        return false
    }

    @Test func childSeesProfileEnvironment() async {
        let s = TerminalSession(title: "sh", isShell: true, profile: "work")
        s.start(argv: ["/bin/sh", "-c", "echo \"P=$AWS_PROFILE T=$TERM\"; sleep 5"],
                environment: TerminalModel.environment(base: ["PATH": "/usr/bin:/bin"], profile: "work"))
        #expect(await wait(for: "P=work T=xterm-256color", in: s, seconds: 5))
        s.terminate()
    }

    @Test func typedSwitchChangesProfileInRunningShell() async throws {
        let s = TerminalSession(title: "sh", isShell: true, profile: nil)
        s.start(argv: ["/bin/sh"], environment: TerminalModel.environment(base: ["PATH": "/usr/bin:/bin", "PS1": "$ "], profile: nil))
        let model = TerminalModel(bridge: .shared)
        let line = try await CoreBridge.shared.profileSwitchCommand("prod-admin", shell: .posix)
        s.type(line)
        s.type("echo \"NOW=$AWS_PROFILE\"")
        #expect(await wait(for: "NOW=prod-admin", in: s, seconds: 5))
        _ = model
        s.terminate()
    }

    /// Opt-in: `TEST_RUNNER_FERRY_E2E_HOST=<host id> TEST_RUNNER_FERRY_E2E_DATA=<data dir> xcodebuild test`
    /// opens a real SSM shell through `ferry connect` in the terminal view and runs `hostname`.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["FERRY_E2E_HOST"] != nil))
    func realSsmShellInTerminalView() async {
        let env = ProcessInfo.processInfo.environment
        let ferry = Bundle.main.bundleURL.appending(path: "Contents/Helpers/ferry").path
        var childEnv = TerminalModel.environment(base: env, profile: nil)
        childEnv.append("FERRY_DATA_DIR=\(env["FERRY_E2E_DATA"] ?? "")")
        for key in ["AWS_CONFIG_FILE", "AWS_SHARED_CREDENTIALS_FILE"] { if let v = env[key] { childEnv.append("\(key)=\(v)") } }
        let s = TerminalSession(title: "e2e", isShell: false, profile: nil)
        s.start(argv: [ferry, "connect", env["FERRY_E2E_HOST"]!, "--method", "ssm"], environment: childEnv)
        #expect(await wait(for: "Starting session with SessionId", in: s, seconds: 30), "\(text(s))")
        try? await Task.sleep(for: .seconds(2))
        s.type("echo FERRY_E2E_$(hostname)")
        #expect(await wait(for: "FERRY_E2E_ip-", in: s, seconds: 20), "\(text(s))")
        s.type("exit")
        _ = await wait(for: "Exiting session", in: s, seconds: 15)
        s.terminate()
    }
}
