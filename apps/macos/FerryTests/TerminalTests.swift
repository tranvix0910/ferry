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

    @Test func profileDropsInheritedKeys() {
        let base = ["AWS_ACCESS_KEY_ID": "a", "AWS_SECRET_ACCESS_KEY": "b", "AWS_SESSION_TOKEN": "c"]
        let env = TerminalModel.environment(base: base, profile: "work")
        #expect(env.filter { $0.hasPrefix("AWS_") } == ["AWS_PROFILE=work"])
        #expect(TerminalModel.environment(base: base, profile: nil).contains("AWS_SESSION_TOKEN=c"))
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

    /// Opt-in: `TEST_RUNNER_FERRY_DATA_DIR=<scanned data dir> TEST_RUNNER_FERRY_E2E_SSH_HOST=<EC2 host id>
    /// TEST_RUNNER_FERRY_E2E_SSH_USER=<user> TEST_RUNNER_FERRY_E2E_SSH_KEY=<key file> xcodebuild test`
    /// runs SSH over SSM in the terminal view, then the port probe and a forward over its connection.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["FERRY_E2E_SSH_HOST"] != nil))
    func realSshOverSsmWithPortForward() async throws {
        let env = ProcessInfo.processInfo.environment
        let id = env["FERRY_E2E_SSH_HOST"]!
        let bridge = CoreBridge.shared
        try await bridge.setSshSettings(id, user: env["FERRY_E2E_SSH_USER"] ?? "ec2-user", auth: .key,
                                        identityFile: env["FERRY_E2E_SSH_KEY"])
        #expect(try await bridge.sshSettings(id).saved)
        let s = TerminalSession(title: "e2e", isShell: false, profile: nil, hostID: id)
        let tab = s.id.uuidString
        let argv = try await bridge.connectArgv(id, method: .sshOverSsm, tab: tab)
        #expect(argv.contains("ControlMaster=auto"))
        s.start(argv: argv, environment: TerminalModel.environment(base: env, profile: nil))
        let check = try await bridge.muxArgv(id, tab: tab, .check)
        var up = false
        for _ in 0..<40 where !up {
            up = await TerminalModel.run(check) == 0
            if !up { try? await Task.sleep(for: .seconds(1)) }
        }
        #expect(up, "\(text(s))")
        s.type("echo FERRY_E2E_$(hostname)")
        #expect(await wait(for: "FERRY_E2E_ip-", in: s, seconds: 20), "\(text(s))")

        // One probe line over the master.
        let probe = try await bridge.muxArgv(id, tab: tab, .probe)
        let p = Process()
        p.executableURL = URL(fileURLWithPath: probe[0])
        p.arguments = Array(probe.dropFirst())
        let pipe = Pipe()
        p.standardOutput = pipe
        try p.run()
        let line = String(decoding: pipe.fileHandleForReading.availableData, as: UTF8.self)
        p.terminate()
        #expect(parsePorts(line: line.trimmingCharacters(in: .newlines)) != nil, "\(line)")

        // Forward the host's sshd and read its banner locally.
        let local = try #require(freeLocalPort(preferred: 18022))
        #expect(await TerminalModel.run(try await bridge.muxArgv(id, tab: tab, .forward(local: local, remote: 22))) == 0)
        #expect(await TerminalModel.run(["/usr/bin/nc", "-z", "-w", "3", "127.0.0.1", "\(local)"]) == 0)
        #expect(await TerminalModel.run(try await bridge.muxArgv(id, tab: tab, .cancel(local: local, remote: 22))) == 0)

        s.type("exit")
        _ = await wait(for: "closed", in: s, seconds: 15)
        s.terminate()
        #expect(await TerminalModel.run(check) != 0)
    }
}

@MainActor
struct SshSetupTests {
    @Test func saveNeedsUserAndKeyFileForKeyAuth() {
        let m = SshSetupModel(hostID: "aws:1:r:i-0", title: "web", bridge: .shared, then: nil)
        #expect(!m.canSave)
        m.user = "ubuntu"
        #expect(m.canSave)
        m.auth = .key
        #expect(!m.canSave)
        m.keyFile = "/tmp/k.pem"
        #expect(m.canSave)
        m.auth = .password
        m.user = "  "
        #expect(!m.canSave)
    }

    @Test func runReportsExitStatus() async {
        #expect(await TerminalModel.run(["/usr/bin/true"]) == 0)
        #expect(await TerminalModel.run(["/usr/bin/false"]) == 1)
        #expect(await TerminalModel.run(["/nonexistent"]) == -1)
    }
}

@MainActor
struct FilesTests {
    @Test func typedPaths() {
        #expect(FilesModel.target("/var/log", in: "/home/me") == "/var/log")
        #expect(FilesModel.target("logs", in: "/home/me") == "/home/me/logs")
        #expect(FilesModel.target("~", in: "/etc") == ".")
        #expect(FilesModel.target("~/app", in: "/etc") == "app")
    }

    @Test func monitorCarriesCancel() {
        let monitor = TransferMonitor { _, _ in }
        #expect(monitor.onProgress(done: 1, total: 2))
        monitor.cancel()
        #expect(!monitor.onProgress(done: 2, total: 2))
    }

    @Test func filesHasNoHostActions() {
        let main = MainWindowModel.sample(sidebar: .files)
        #expect(main.rows.isEmpty && !SidebarItem.files.showsHosts)
        #expect(!main.files.canTransfer)
    }
}
