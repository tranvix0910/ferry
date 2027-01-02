import Foundation
import Observation
import Synchronization

/// Reports a transfer's progress from Rust threads and carries a Cancel click back.
final class TransferMonitor: TransferListener {
    private let cancelled = Mutex(false)
    private let report: @Sendable (UInt64, UInt64) -> Void

    init(report: @escaping @Sendable (UInt64, UInt64) -> Void) {
        self.report = report
    }

    func cancel() {
        cancelled.withLock { $0 = true }
    }

    func onProgress(done: UInt64, total: UInt64) -> Bool {
        report(done, total)
        return !cancelled.withLock { $0 }
    }
}

/// The transfer in the bottom bar. Transfers run one at a time.
struct Transfer: Identifiable {
    let id = UUID()
    let name: String
    let isUpload: Bool
    var done: UInt64 = 0
    var total: UInt64 = 0

    var fraction: Double { total == 0 ? 0 : min(1, Double(done) / Double(total)) }
}

/// The Files screen: one SFTP session to one host. The core does all I/O.
@MainActor @Observable
final class FilesModel {
    private(set) var host: HostSummary?
    private(set) var connected = false
    private(set) var loading = false
    private(set) var path = ""
    private(set) var entries: [SftpEntry] = []
    private(set) var transfer: Transfer?
    var selection: SftpEntry.ID?
    var error: String?
    /// Uploads that would overwrite a remote file, waiting for the Replace confirmation.
    var conflicts: [URL] = []

    @ObservationIgnored private var session: SftpSession?
    @ObservationIgnored private var monitor: TransferMonitor?
    /// Bumped by every connect and navigation, so a slow reply cannot replace a newer one.
    @ObservationIgnored private var generation = 0
    private let bridge: CoreBridge?

    init(bridge: CoreBridge? = .shared) {
        self.bridge = bridge
    }

    var selected: SftpEntry? { entries.first { $0.id == selection } }
    var canTransfer: Bool { connected && transfer == nil }

    // MARK: Session

    func connect(_ host: HostSummary) async {
        disconnect()
        guard let bridge else { return }
        let mine = generation
        self.host = host
        loading = true
        do {
            let session = try await bridge.sftpOpen(host.id)
            guard mine == generation else { return session.close() }
            self.session = session
            connected = true
            await go(".")
        } catch {
            guard mine == generation else { return }
            loading = false
            self.error = errorMessage(error)
        }
    }

    func disconnect() {
        generation += 1
        monitor?.cancel()
        session?.close()
        session = nil
        connected = false
        loading = false
        host = nil
        path = ""
        entries = []
        selection = nil
        conflicts = []
    }

    // MARK: Browsing

    /// What a typed path means in `current`: absolute, `~` for home, else relative.
    nonisolated static func target(_ typed: String, in current: String) -> String {
        if typed.hasPrefix("/") { return typed }
        if typed.isEmpty || typed == "~" { return "." }
        if typed.hasPrefix("~/") { return String(typed.dropFirst(2)) }
        return current + "/" + typed
    }

    func go(_ target: String) async {
        guard let session else { return }
        generation += 1
        let mine = generation
        loading = true
        do {
            let full = try await session.resolve(path: target)
            let list = try await session.list(path: full)
            guard mine == generation else { return }
            if full != path { selection = nil }
            path = full
            entries = list
        } catch {
            guard mine == generation else { return }
            fail(error)
        }
        loading = false
    }

    func reload() async {
        await go(path)
    }

    func up() async {
        await go(path + "/..")
    }

    // MARK: Transfers

    func download(_ entry: SftpEntry, to url: URL) async {
        do {
            try await run(entry.name, isUpload: false) { session, monitor in
                try await session.download(from: entry.path, to: url.path(percentEncoded: false), listener: monitor)
            }
        } catch {
            fail(error)
        }
    }

    /// Uploads into the folder on screen. Files that already exist there end up in `conflicts`.
    func upload(_ urls: [URL], replace: Bool = false) async {
        guard canTransfer else { return }
        let dir = path
        var existing: [URL] = []
        for url in urls {
            do {
                try await run(url.lastPathComponent, isUpload: true) { session, monitor in
                    _ = try await session.upload(from: url.path(percentEncoded: false), dir: dir,
                                                 replace: replace, listener: monitor)
                }
            } catch FfiError.Sftp(kind: "Exists", detail: _) {
                existing.append(url)
            } catch {
                fail(error)
                break
            }
        }
        guard connected else { return }
        conflicts = existing
        if path == dir { await reload() }
    }

    func cancelTransfer() {
        monitor?.cancel()
    }

    private func run(_ name: String, isUpload: Bool,
                     _ work: @MainActor (SftpSession, TransferMonitor) async throws -> Void) async throws {
        guard let session, transfer == nil else { return }
        let transfer = Transfer(name: name, isUpload: isUpload)
        let id = transfer.id
        let monitor = TransferMonitor { [weak self] done, total in
            Task { @MainActor [weak self] in
                guard self?.transfer?.id == id else { return }
                self?.transfer?.done = done
                self?.transfer?.total = total
            }
        }
        self.transfer = transfer
        self.monitor = monitor
        defer {
            self.transfer = nil
            self.monitor = nil
        }
        try await work(session, monitor)
    }

    /// Shows the error, except a cancel or anything after Disconnect. A lost connection keeps the
    /// host, so the screen offers to reconnect.
    private func fail(_ error: Error) {
        guard connected else { return }
        if case let FfiError.Sftp(kind, _) = error {
            if kind == "Cancelled" { return }
            if kind == "Closed" {
                session?.close()
                session = nil
                connected = false
                entries = []
            }
        }
        self.error = errorMessage(error)
    }
}

extension SftpEntry: Identifiable {
    public var id: String { path }

    var symbol: String {
        switch kind {
        case .dir: "folder"
        case .file: "doc"
        case .other: "questionmark.square.dashed"
        }
    }
}

#if DEBUG
extension FilesModel {
    /// Preview and screenshot model: sample data, no core. `uploading` is the progress of a sample upload.
    static func sample(path: String = "/var/www/api", selected: String? = nil, uploaded: Bool = false,
                       uploading: Double? = nil) -> FilesModel {
        let m = FilesModel(bridge: nil)
        m.host = SampleData.hosts[0]
        m.connected = true
        m.path = path
        m.entries = SampleData.files(path, uploaded: uploaded)
        m.selection = selected.map { path + "/" + $0 }
        if let uploading {
            var transfer = Transfer(name: "release-0.6.0.tar.gz", isUpload: true)
            transfer.total = 48_300_000
            transfer.done = UInt64(48_300_000 * uploading)
            m.transfer = transfer
        }
        return m
    }
}
#endif
