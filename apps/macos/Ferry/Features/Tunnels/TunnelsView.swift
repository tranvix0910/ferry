import SwiftUI

/// Tunnels screen (PLAN §5.1): presets with live status, start/stop toggles, create, edit and delete.
struct TunnelsView: View {
    let model: TunnelsModel
    @State private var editor: TunnelEditorModel?
    @State private var deleting: TunnelView?

    var body: some View {
        List {
            ForEach(model.tunnels, id: \.preset.id) { view in
                TunnelRow(model: model, view: view, edit: { editor = .init(tunnels: model, editing: view) },
                          delete: { deleting = view })
                    .contextMenu {
                        Button("Edit…", systemImage: "pencil") { editor = .init(tunnels: model, editing: view) }
                        Divider()
                        Button("Delete…", systemImage: "trash", role: .destructive) { deleting = view }
                    }
            }
        }
        .listStyle(.inset)
        .alternatingRowBackgrounds(.disabled)
        .safeAreaInset(edge: .bottom) {
            if let notice = model.notice {
                Label(notice, systemImage: IconKey.warning.symbol())
                    .font(.callout)
                    .foregroundStyle(.orange)
                    .padding(Theme.spacing)
                    .frame(maxWidth: .infinity)
                    .background(.bar)
            }
        }
        .overlay {
            if model.tunnels.isEmpty {
                ContentUnavailableView {
                    Label("No Tunnels Yet", systemImage: IconKey.tunnel.symbol())
                } description: {
                    Text("Forward a local port to a database or service through an EC2 or SSH host.")
                } actions: {
                    Button("New Tunnel…") { editor = .init(tunnels: model) }
                }
            }
        }
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("New Tunnel", systemImage: "plus") { editor = .init(tunnels: model) }
                    .help("New Tunnel (⌘N)")
                    .keyboardShortcut("n")
            }
        }
        .sheet(item: $editor) { TunnelEditor(model: $0) }
        .confirmationDialog(
            Text("Delete \(deleting?.preset.name ?? "")?"), isPresented: Binding(
                get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            presenting: deleting
        ) { view in
            Button("Delete Tunnel", role: .destructive) { Task { await model.delete(view.preset.id) } }
        } message: { view in
            Text(view.status.isRunning ? "The tunnel stops and its preset is removed." : "The preset is removed.")
        }
        .task { await model.load() }
    }
}

extension TunnelEditorModel: Identifiable {}

private struct TunnelRow: View {
    let model: TunnelsModel
    let view: TunnelView
    let edit: () -> Void
    let delete: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            Image(icon: .tunnel)
                .symbolRenderingMode(.hierarchical)
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(view.status.isRunning ? Theme.teal : .secondary)
                .frame(width: 32, height: 32)
                .background(.quaternary.opacity(0.6), in: .rect(cornerRadius: Theme.rowRadius))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(view.preset.name).font(.body.weight(.medium)).lineLimit(1)
                    Text(view.preset.method == .ssm ? "SSM" : "SSH")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 4)
                        .background(.quaternary, in: .rect(cornerRadius: 4))
                }
                Text(view.preset.route(via: model.hostName(view.preset.viaHostId)))
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                TunnelStatusLabel(status: view.status, retry: { model.setRunning(view.preset.id, true) })
            }
            .layoutPriority(1)
            Spacer(minLength: Theme.spacing)
            Button("Edit Tunnel", systemImage: "pencil", action: edit)
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help("Edit Tunnel")
            Button("Delete Tunnel", systemImage: "trash", action: delete)
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help("Delete Tunnel")
            TunnelToggle(model: model, view: view)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .contain)
    }
}

/// Start/stop switch for one tunnel. On while starting, up or reconnecting.
struct TunnelToggle: View {
    let model: TunnelsModel
    let view: TunnelView

    var body: some View {
        Toggle(isOn: Binding(get: { view.status.isRunning }, set: { model.setRunning(view.preset.id, $0) })) {
            Text(view.status.isRunning ? "Stop \(view.preset.name)" : "Start \(view.preset.name)")
        }
        .toggleStyle(.switch)
        .labelsHidden()
        .controlSize(.small)
        .disabled(model.pending.contains(view.preset.id))
        .help(view.status.isRunning ? "Stop Tunnel" : "Start Tunnel")
    }
}

/// Status as icon plus text, never color alone. Failures offer Retry.
struct TunnelStatusLabel: View {
    let status: TunnelStatus
    var retry: (() -> Void)?

    var body: some View {
        // Ticks once a minute so "Up for 2h 14m" stays current.
        TimelineView(.periodic(from: .now, by: 60)) { context in
            HStack(spacing: 6) {
                Label(status.title(now: context.date), systemImage: status.symbol)
                    .symbolRenderingMode(.hierarchical)
                    .foregroundStyle(status.tint)
                    .lineLimit(1)
                    .help(detail ?? "")
                if case .failed = status, let retry {
                    Button("Retry", action: retry)
                        .buttonStyle(.link)
                }
            }
            .font(.caption)
        }
    }

    private var detail: String? {
        if case let .failed(_, detail) = status, !detail.isEmpty { return detail }
        return nil
    }
}

#if DEBUG
#Preview("Tunnels") {
    TunnelsView(model: .sample()).frame(width: 720, height: 360)
}

#Preview("Tunnels, Empty") {
    TunnelsView(model: TunnelsModel(bridge: nil)).frame(width: 720, height: 360)
}
#endif
