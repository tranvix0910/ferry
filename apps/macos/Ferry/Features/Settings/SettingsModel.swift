import Foundation
import Observation
import ServiceManagement

/// One AWS profile row in Settings.
struct ProfileSetting: Identifiable, Equatable {
    var id: String { name }
    let name: String
    let kind: ProfileKind
    let defaultRegion: String?
    var scan: Bool
    /// Empty means every enabled region.
    var regions: Set<String>
}

/// A binary Ferry runs, with what `ferry doctor` detected and the user's override.
struct ToolPath: Identifiable, Equatable {
    let id: String // doctor key: Ssh, SessionManagerPlugin, AwsCli
    let title: String
    var detected: String?
    var override: String
}

@MainActor @Observable
final class SettingsModel {
    static let logLevels = ["error", "warn", "info", "debug"]
    // shortcut: static list, the core does not expose DescribeRegions yet; switch when it does.
    static let regions = [
        "us-east-1", "us-east-2", "us-west-1", "us-west-2", "ca-central-1", "sa-east-1",
        "eu-west-1", "eu-west-2", "eu-west-3", "eu-central-1", "eu-north-1", "eu-south-1",
        "ap-southeast-1", "ap-southeast-2", "ap-northeast-1", "ap-northeast-2", "ap-northeast-3",
        "ap-south-1", "ap-east-1", "me-south-1", "af-south-1",
    ]

    let panel: PanelModel
    private let bridge: CoreBridge?

    var launchAtLogin = SMAppService.mainApp.status == .enabled
    private(set) var launchError: String?
    var terminal = "TerminalApp"
    var resolveOnDemand = false
    var ec2Method = "SshOverSsm"
    var detectPorts = true
    var logLevel = "info"
    private(set) var profiles: [ProfileSetting] = []
    private(set) var profilesError: String?
    var tools: [ToolPath] = [
        ToolPath(id: "Ssh", title: "ssh", override: ""),
        ToolPath(id: "SessionManagerPlugin", title: "session-manager-plugin", override: ""),
        ToolPath(id: "AwsCli", title: "aws", override: ""),
    ]
    private(set) var dataDir = ""
    /// Result of the last export or import, shown under the buttons.
    private(set) var transferNotice: String?
    private(set) var transferFailed = false

    init(panel: PanelModel, bridge: CoreBridge? = .shared) {
        self.panel = panel
        self.bridge = bridge
    }

    var sshConfigPath: String { "~/.ssh/config" }

    func load() async {
        guard let bridge else { return }
        terminal = await bridge.setting(SettingKey.terminal) ?? "TerminalApp"
        resolveOnDemand = await bridge.setting(SettingKey.resolveOnDemand) == "true"
        ec2Method = await bridge.setting(SettingKey.ec2Method) ?? "SshOverSsm"
        detectPorts = await bridge.setting(SettingKey.detectPorts) != "false"
        logLevel = await bridge.setting(SettingKey.logLevel) ?? "info"
        panel.readOnly = await bridge.setting(SettingKey.readOnly) == "true"
        for i in tools.indices {
            tools[i].override = await bridge.setting(SettingKey.path(tools[i].title)) ?? ""
        }
        do {
            var out: [ProfileSetting] = []
            for p in try await bridge.profiles() {
                let regions = await bridge.setting(SettingKey.regions(p.name)) ?? ""
                out.append(ProfileSetting(
                    name: p.name, kind: p.kind, defaultRegion: p.region,
                    scan: await bridge.setting(SettingKey.scan(p.name)) != "false",
                    regions: Set(regions.split(separator: ",").map(String.init))))
            }
            profiles = out
        } catch {
            profilesError = errorMessage(error)
        }
        if let doctor = await Doctor.run() {
            dataDir = doctor["data dir"] ?? ""
            for i in tools.indices {
                tools[i].detected = doctor[tools[i].id].flatMap { $0 == "not found" ? nil : $0 }
            }
        }
    }

    // MARK: General

    func setLaunchAtLogin(_ on: Bool) {
        do {
            if on { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            launchError = nil
        } catch {
            launchError = error.localizedDescription
        }
        launchAtLogin = SMAppService.mainApp.status == .enabled
    }

    func setEc2Method(_ value: String) {
        ec2Method = value
        save(SettingKey.ec2Method, value)
    }

    func setDetectPorts(_ on: Bool) {
        detectPorts = on
        save(SettingKey.detectPorts, on ? "true" : "false")
    }

    func setTerminal(_ value: String) {
        terminal = value
        save(SettingKey.terminal, value)
    }

    func deleteProfile(_ name: String) async {
        guard let bridge else { return }
        do {
            _ = try await bridge.deleteProfile(name)
            profilesError = nil
        } catch {
            profilesError = errorMessage(error)
        }
        await load()
    }

    // MARK: AWS

    func setScan(_ profile: String, _ on: Bool) {
        update(profile) { $0.scan = on }
        save(SettingKey.scan(profile), on ? "true" : "false")
        if on { rescan(profile) }
    }

    func toggleRegion(_ profile: String, _ region: String) {
        update(profile) { p in
            if !p.regions.insert(region).inserted { p.regions.remove(region) }
        }
        guard let p = profiles.first(where: { $0.name == profile }) else { return }
        save(SettingKey.regions(profile), p.regions.sorted().joined(separator: ","))
        rescan(profile)
    }

    func clearRegions(_ profile: String) {
        update(profile) { $0.regions = [] }
        save(SettingKey.regions(profile), "")
        rescan(profile)
    }

    /// Account id and status for a profile, from the panel's cache and last scan.
    func status(_ profile: String) -> (account: String?, text: String, ok: Bool) {
        let account = panel.accounts[profile]
        if panel.expiredProfiles.contains(profile) {
            return (account, String(localized: "SSO Expired"), false)
        }
        if let failed = panel.failedSources.first(where: { $0.source == profile || $0.source.hasPrefix(profile + "/") }) {
            return (account, failed.error.summary, false)
        }
        if let n = panel.hostCounts[profile] {
            return (account, String(localized: "\(n) instances"), true)
        }
        return (account, String(localized: "Not Scanned"), true)
    }

    // MARK: SSH

    func setResolveOnDemand(_ on: Bool) {
        resolveOnDemand = on
        save(SettingKey.resolveOnDemand, on ? "true" : "false")
        Task { await panel.refreshSsh() }
    }

    // MARK: Advanced

    /// Saves an override. Must be an absolute path to an executable file, or empty to use the detected one.
    func commitOverride(_ id: String) -> Bool {
        guard let tool = tools.first(where: { $0.id == id }) else { return false }
        let path = tool.override.trimmingCharacters(in: .whitespaces)
        guard path.isEmpty || (path.hasPrefix("/") && FileManager.default.isExecutableFile(atPath: path)) else {
            return false
        }
        save(SettingKey.path(tool.title), path)
        return true
    }

    func setLogLevel(_ level: String) {
        logLevel = level
        save(SettingKey.logLevel, level)
    }

    func setReadOnly(_ on: Bool) {
        panel.readOnly = on
        save(SettingKey.readOnly, on ? "true" : "false")
    }

    // MARK: Export and import

    /// Writes presets, favorites, groups, manual hosts and settings (never credentials) to `url`.
    func export(to url: URL) async {
        guard let bridge else { return }
        do {
            try Data(try await bridge.exportConfig().utf8).write(to: url, options: .atomic)
            report(String(localized: "Exported to \(url.lastPathComponent)."), failed: false)
        } catch {
            report(errorMessage(error), failed: true)
        }
    }

    /// `merge: false` replaces the library; running tunnels stop first, as the core asks.
    func importConfig(from url: URL, merge: Bool) async {
        guard let bridge else { return }
        do {
            let json = try String(contentsOf: url, encoding: .utf8)
            if !merge {
                for t in panel.tunnels.tunnels where t.status.isRunning { try? await bridge.stopTunnel(t.preset.id) }
            }
            try await bridge.importConfig(json, merge: merge)
            await panel.tunnels.load()
            await load()
            report(String(localized: "Imported \(url.lastPathComponent)."), failed: false)
        } catch {
            report(errorMessage(error), failed: true)
        }
    }

    private func report(_ message: String, failed: Bool) {
        transferNotice = message
        transferFailed = failed
    }

    // MARK: Private

    private func update(_ profile: String, _ change: (inout ProfileSetting) -> Void) {
        guard let i = profiles.firstIndex(where: { $0.name == profile }) else { return }
        change(&profiles[i])
    }

    private func save(_ key: String, _ value: String) {
        guard let bridge else { return }
        Task { try? await bridge.setSetting(key, value) }
    }

    private func rescan(_ profile: String) {
        Task { await panel.refresh(profiles: [profile]) }
    }
}

/// Reads binary detection from the bundled `ferry doctor`, so the app and CLI agree on paths.
enum Doctor {
    static func run() async -> [String: String]? {
        guard let url = Bundle.main.url(forAuxiliaryExecutable: "../Helpers/ferry")?.standardizedFileURL,
              FileManager.default.isExecutableFile(atPath: url.path) else { return nil }
        return await Task.detached {
            let process = Process()
            process.executableURL = url
            process.arguments = ["doctor"]
            let pipe = Pipe()
            process.standardOutput = pipe
            process.standardError = FileHandle.nullDevice
            guard (try? process.run()) != nil else { return nil }
            let data = pipe.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            return parse(String(decoding: data, as: UTF8.self))
        }.value
    }

    /// `key: value` lines.
    nonisolated static func parse(_ output: String) -> [String: String] {
        var out: [String: String] = [:]
        for line in output.split(separator: "\n") {
            guard let colon = line.firstIndex(of: ":") else { continue }
            out[String(line[..<colon])] = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
        }
        return out
    }
}

#if DEBUG
extension SettingsModel {
    static func sample() -> SettingsModel {
        let m = SettingsModel(panel: .sample(), bridge: nil)
        m.profiles = SampleData.profiles.map {
            ProfileSetting(name: $0.name, kind: $0.kind, defaultRegion: $0.region, scan: $0.name != "dev",
                           regions: $0.name == "prod" ? ["us-east-1", "eu-west-1"] : [])
        }
        m.tools[0].detected = "/usr/bin/ssh"
        m.tools[1].detected = "/opt/homebrew/bin/session-manager-plugin"
        m.dataDir = "~/Library/Application Support/Ferry"
        return m
    }
}
#endif
