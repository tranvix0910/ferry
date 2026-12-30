import AppKit
import Observation
import SwiftTerm

/// One tab in the Terminal window: a login shell, or `ferry connect` for a host.
@MainActor @Observable
final class TerminalSession: NSObject, Identifiable, LocalProcessTerminalViewDelegate {
    let id = UUID()
    var title: String
    /// Plain shells can switch `AWS_PROFILE`; connect tabs use the host's own profile.
    let isShell: Bool
    private(set) var running = true
    /// The profile last typed into this shell, or the host's profile for a connect tab.
    var profile: String?
    /// The EC2 host of an SSH-over-SSM tab, whose ports Ferry lists.
    let hostID: String?
    /// Ports listening on the host, from the probe.
    var ports: [DetectedPort] = []
    /// Remote port -> local port forwarded over this tab's connection.
    var forwards: [UInt16: UInt16] = [:]
    var autoForward = false
    @ObservationIgnored var probe: Process?
    @ObservationIgnored var probeBuffer = ""
    @ObservationIgnored let view: LocalProcessTerminalView

    init(title: String, isShell: Bool, profile: String?, hostID: String? = nil) {
        self.title = title
        self.isShell = isShell
        self.profile = profile
        self.hostID = hostID
        view = LocalProcessTerminalView(frame: CGRect(x: 0, y: 0, width: 800, height: 480))
        view.font = NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)
        // Fixed dark colors, like most terminals: readable in light and dark mode alike.
        view.nativeBackgroundColor = NSColor(white: 0.11, alpha: 1)
        view.nativeForegroundColor = NSColor(white: 0.9, alpha: 1)
        view.caretColor = NSColor(red: 0.18, green: 0.77, blue: 0.71, alpha: 1)
        super.init()
        view.processDelegate = self
    }

    func start(argv: [String], environment: [String]) {
        guard let exe = argv.first else { return }
        view.startProcess(executable: exe, args: Array(argv.dropFirst()), environment: environment)
    }

    func type(_ line: String) {
        view.send(txt: line + "\r")
    }

    func terminate() {
        probe?.terminate()
        if running { view.terminate() }
        running = false
    }

    // MARK: LocalProcessTerminalViewDelegate

    func sizeChanged(source: LocalProcessTerminalView, newCols: Int, newRows: Int) {}
    func setTerminalTitle(source: LocalProcessTerminalView, title: String) {}
    func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {}

    func processTerminated(source: TerminalView, exitCode: Int32?) {
        running = false
        probe?.terminate()
        forwards = [:]
    }

    func processFailedToStart(source: TerminalView, error: LocalProcessError) {
        running = false
    }
}

/// The in-app terminal: tabs, the AWS profile picker and profile create/delete.
@MainActor @Observable
final class TerminalModel {
    static let shared = TerminalModel()
    /// `terminal` setting value that routes Connect into this window.
    static let builtin = "Builtin"

    private(set) var sessions: [TerminalSession] = []
    var selection: TerminalSession.ID?
    private(set) var profiles: [AwsProfile] = []
    /// Profile for new shell tabs; the last one picked.
    private(set) var defaultProfile: String?
    /// Bumped to ask the app to show the main window's Terminal section.
    private(set) var openRequests = 0
    var error: String?

    private let bridge: CoreBridge?

    init(bridge: CoreBridge? = .shared) {
        self.bridge = bridge
    }

    var current: TerminalSession? {
        sessions.first { $0.id == selection } ?? sessions.last
    }

    /// The child's environment: Ferry's own, plus a color terminal, UTF-8 and `AWS_PROFILE` when set.
    nonisolated static func environment(base: [String: String], profile: String?) -> [String] {
        var env = base
        env["TERM"] = "xterm-256color"
        env["COLORTERM"] = "truecolor"
        if env["LANG"] == nil { env["LANG"] = "en_US.UTF-8" }
        env["AWS_PROFILE"] = profile
        if profile != nil {
            // Exported keys would win over AWS_PROFILE.
            for key in ["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN"] { env[key] = nil }
        }
        // Variables Xcode or the app runtime set for Ferry itself.
        for key in env.keys where key.hasPrefix("__CF") || key.hasPrefix("XPC_") || key == "FERRY_DATA_DIR" {
            env[key] = nil
        }
        return env.map { "\($0.key)=\($0.value)" }.sorted()
    }

    nonisolated static func loginShell(_ env: [String: String]) -> String {
        if let shell = env["SHELL"], shell.hasPrefix("/") { return shell }
        return "/bin/zsh"
    }

    func requestWindow() {
        openRequests += 1
    }

    func openShell(profile: String? = nil) {
        let profile = profile ?? defaultProfile
        let env = ProcessInfo.processInfo.environment
        let shell = Self.loginShell(env)
        let session = TerminalSession(title: (shell as NSString).lastPathComponent, isShell: true, profile: profile)
        add(session)
        session.start(argv: [shell, "-l"], environment: Self.environment(base: env, profile: profile))
    }

    /// Runs `ferry connect` (or ssh itself, for SSH over SSM) for the host in a new tab.
    func openConnect(hostID: String, title: String, method: ConnectMethod?) async throws {
        guard let bridge else { return }
        let detail = await bridge.hostDetail(hostID)
        let method = method ?? detail?.defaultMethod
        let ssh = method == .sshOverSsm
        let session = TerminalSession(title: title, isShell: false, profile: detail?.summary.profile,
                                      hostID: ssh ? hostID : nil)
        let argv = try await bridge.connectArgv(hostID, method: method, tab: session.id.uuidString)
        add(session)
        session.start(argv: argv, environment: Self.environment(base: ProcessInfo.processInfo.environment, profile: nil))
        if ssh { Task { await watchPorts(session, hostID: hostID) } }
    }

    // MARK: Ports

    /// Waits for the tab's ssh to become the connection master, then runs the port probe over it.
    /// Nothing here opens another SSM session or authenticates again.
    private func watchPorts(_ session: TerminalSession, hostID: String) async {
        guard let bridge, await bridge.setting(SettingKey.detectPorts) != "false",
              let check = try? await bridge.muxArgv(hostID, tab: session.id.uuidString, .check),
              let probeArgv = try? await bridge.muxArgv(hostID, tab: session.id.uuidString, .probe) else { return }
        // Typing a password or passphrase can take a while.
        while session.running, await Self.run(check) != 0 {
            try? await Task.sleep(for: .seconds(2))
        }
        guard session.running else { return }
        session.autoForward = await bridge.setting(SettingKey.autoForward(hostID)) == "true"
        let process = Process()
        process.executableURL = URL(fileURLWithPath: probeArgv[0])
        process.arguments = Array(probeArgv.dropFirst())
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        process.standardInput = FileHandle.nullDevice
        pipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            if data.isEmpty { handle.readabilityHandler = nil; return }
            let text = String(decoding: data, as: UTF8.self)
            Task { @MainActor in self?.received(text, session) }
        }
        session.probe = process
        try? process.run()
    }

    private func received(_ text: String, _ session: TerminalSession) {
        session.probeBuffer += text
        var lines = session.probeBuffer.components(separatedBy: "\n")
        session.probeBuffer = lines.removeLast()
        for line in lines {
            guard let ports = parsePorts(line: line) else { continue }
            if ports.map(\.port) != session.ports.map(\.port) { session.ports = ports }
            if session.autoForward {
                for p in ports where session.forwards[p.port] == nil { Task { await forward(p.port, in: session) } }
            }
        }
    }

    /// Forwards `remote` to a free local port (the same one when free) over the tab's connection.
    func forward(_ remote: UInt16, in session: TerminalSession) async {
        guard let bridge, let hostID = session.hostID, session.forwards[remote] == nil else { return }
        guard let local = freeLocalPort(preferred: remote) else {
            error = String(localized: "No free local port near \(remote).")
            return
        }
        session.forwards[remote] = local // claims the port while ssh sets it up
        do {
            let argv = try await bridge.muxArgv(hostID, tab: session.id.uuidString, .forward(local: local, remote: remote))
            if await Self.run(argv) != 0 {
                session.forwards[remote] = nil
                error = String(localized: "Could not forward port \(remote).")
            }
        } catch {
            session.forwards[remote] = nil
            self.error = errorMessage(error)
        }
    }

    func stopForward(_ remote: UInt16, in session: TerminalSession) async {
        guard let bridge, let hostID = session.hostID, let local = session.forwards[remote] else { return }
        session.forwards[remote] = nil
        if let argv = try? await bridge.muxArgv(hostID, tab: session.id.uuidString, .cancel(local: local, remote: remote)) {
            _ = await Self.run(argv)
        }
    }

    func setAutoForward(_ on: Bool, in session: TerminalSession) async {
        guard let bridge, let hostID = session.hostID else { return }
        session.autoForward = on
        try? await bridge.setSetting(SettingKey.autoForward(hostID), on ? "true" : "false")
        if on {
            for p in session.ports { await forward(p.port, in: session) }
        }
    }

    /// Runs a short helper command (ssh -O ...) and returns its exit status, -1 if it cannot start.
    nonisolated static func run(_ argv: [String]) async -> Int32 {
        guard let exe = argv.first else { return -1 }
        return await withCheckedContinuation { done in
            let p = Process()
            p.executableURL = URL(fileURLWithPath: exe)
            p.arguments = Array(argv.dropFirst())
            p.standardInput = FileHandle.nullDevice
            p.standardOutput = FileHandle.nullDevice
            p.standardError = FileHandle.nullDevice
            p.terminationHandler = { done.resume(returning: $0.terminationStatus) }
            do { try p.run() } catch { done.resume(returning: -1) }
        }
    }

    func close(_ id: TerminalSession.ID) {
        guard let i = sessions.firstIndex(where: { $0.id == id }) else { return }
        sessions[i].terminate()
        sessions.remove(at: i)
        if selection == id { selection = sessions.last?.id }
    }

    func closeAll() {
        for s in sessions { s.terminate() }
        sessions = []
        selection = nil
    }

    /// Types the `AWS_PROFILE` line into the current shell tab and uses the profile for new tabs.
    func switchProfile(_ name: String?) async {
        defaultProfile = name
        guard let bridge, let session = current, session.isShell, session.running else { return }
        do {
            session.type(try await bridge.profileSwitchCommand(name, shell: .posix))
            session.profile = name
        } catch {
            self.error = errorMessage(error)
        }
    }

    func loadProfiles() async {
        guard let bridge else { return }
        do {
            profiles = try await bridge.profiles()
        } catch {
            self.error = errorMessage(error)
        }
    }

    func deleteProfile(_ name: String) async {
        guard let bridge else { return }
        do {
            _ = try await bridge.deleteProfile(name)
            if defaultProfile == name { defaultProfile = nil }
            await loadProfiles()
        } catch {
            self.error = errorMessage(error)
        }
    }

    private func add(_ session: TerminalSession) {
        sessions.append(session)
        selection = session.id
        requestWindow()
    }
}
