import SwiftUI

struct PanelView: View {
    @Bindable var model: PanelModel

    var body: some View {
        VStack(spacing: Theme.spacing) {
            SearchField(text: $model.query)
            EmptyStateView(greeting: model.coreGreeting)
            PanelFooter()
        }
        .padding(Theme.spacing)
        .frame(width: Theme.panelWidth)
        .task { await model.loadGreeting() }
    }
}

private struct SearchField: View {
    @Binding var text: String
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            TextField("Search hosts", text: $text)
                .textFieldStyle(.plain)
                .focused($focused)
            if !text.isEmpty {
                Button("Clear search", systemImage: "xmark.circle.fill") { text = "" }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .foregroundStyle(.secondary)
                    .help("Clear search")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .glassControl()
        .onAppear { focused = true }
    }
}

private struct EmptyStateView: View {
    let greeting: String

    var body: some View {
        ContentUnavailableView {
            Label("No hosts yet", systemImage: IconKey.host.symbol())
        } description: {
            Text("Add an AWS profile or an SSH config to see your hosts here.")
        } actions: {
            if !greeting.isEmpty {
                Text(greeting)
                    .font(.caption)
                    .foregroundStyle(.tertiary)
            }
        }
        .frame(minHeight: 220)
    }
}

private struct PanelFooter: View {
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        GlassGroup {
            HStack {
                Button("Settings", systemImage: IconKey.settings.symbol()) {
                    NSApp.activate()
                    openSettings()
                }
                .keyboardShortcut(",")
                Spacer()
                Button("Quit Ferry", systemImage: IconKey.power.symbol()) {
                    NSApp.terminate(nil)
                }
                .keyboardShortcut("q")
            }
            .buttonStyle(.glass)
            .controlSize(.large)
        }
    }
}

#Preview {
    PanelView(model: PanelModel())
}
