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
    /// The profile last typed into this shell, if any.
    var profile: String?
    @ObservationIgnored let view: LocalProcessTerminalView

    init(title: String, isShell: Bool, profile: String?) {
        self.title = title
        self.isShell = isShell
        self.profile = profile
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
        if running { view.terminate() }
        running = false
    }

    // MARK: LocalProcessTerminalViewDelegate

    func sizeChanged(source: LocalProcessTerminalView, newCols: Int, newRows: Int) {}
    func setTerminalTitle(source: LocalProcessTerminalView, title: String) {}
    func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {}

    func processTerminated(source: TerminalView, exitCode: Int32?) {
        running = false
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

    func openShell() {
        let env = ProcessInfo.processInfo.environment
        let shell = Self.loginShell(env)
        let session = TerminalSession(title: (shell as NSString).lastPathComponent, isShell: true, profile: defaultProfile)
        add(session)
        session.start(argv: [shell, "-l"], environment: Self.environment(base: env, profile: defaultProfile))
    }

    /// Runs `ferry connect` for the host in a new tab.
    func openConnect(hostID: String, title: String, method: ConnectMethod?) async throws {
        guard let bridge else { return }
        let argv = try await bridge.connectArgv(hostID, method: method)
        let session = TerminalSession(title: title, isShell: false, profile: nil)
        add(session)
        session.start(argv: argv, environment: Self.environment(base: ProcessInfo.processInfo.environment, profile: nil))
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
