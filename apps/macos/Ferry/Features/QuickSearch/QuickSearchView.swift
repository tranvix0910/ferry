import SwiftUI

/// Quick Search (PLAN §5.1): keyboard-only search over the panel's model, results and actions.
struct QuickSearchView: View {
    @Bindable var model: PanelModel
    let close: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            HostSearchField(model: model, font: .title2, escape: close)
                .padding(.horizontal, Theme.spacing * 2)
                .frame(height: 56)
            Divider()
            PanelContent(model: model)
            Divider()
            KeyHints(notice: model.notice)
        }
        .frame(width: QuickSearchController.size.width, height: QuickSearchController.size.height)
        .glassSurface(in: .rect(cornerRadius: Theme.cornerRadius * 1.5))
        .task { await model.start() }
        .onChange(of: model.connects) { close() }
    }
}

private struct KeyHints: View {
    let notice: String?

    var body: some View {
        HStack(spacing: Theme.spacing * 2) {
            if let notice {
                Text(notice).lineLimit(1)
            } else {
                hint("↩", "Connect")
                hint("⌘↩", "Connect With")
                hint("⌘C", "Copy Command")
                hint("esc", "Close")
            }
            Spacer(minLength: 0)
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .padding(.horizontal, Theme.spacing * 2)
        .frame(height: 32)
    }

    private func hint(_ keys: String, _ title: LocalizedStringKey) -> some View {
        HStack(spacing: 4) {
            Text(keys)
                .font(.caption.monospaced().weight(.medium))
                .padding(.horizontal, 4)
                .background(.quaternary, in: .rect(cornerRadius: 4))
            Text(title)
        }
        .accessibilityElement(children: .combine)
    }
}

#if DEBUG
#Preview("Quick Search") {
    QuickSearchView(model: .sample(ssoExpired: false)) {}
}

#Preview("Quick Search, Query") {
    QuickSearchView(model: .sample(query: "api", ssoExpired: false)) {}
}
#endif
