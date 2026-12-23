import SwiftTerm
import SwiftUI

/// The main window's Terminal section: tabs of shells and `ferry connect` sessions, with an AWS profile picker.
struct TerminalWindowView: View {
    @Bindable var model: TerminalModel
    @State private var showNewProfile = false
    @State private var deleting: String?

    var body: some View {
        VStack(spacing: 0) {
            TabStrip(model: model)
            Divider()
            if let session = model.current {
                TerminalHost(session: session)
                    .id(session.id)
                    .padding(6)
                    .background(Color(white: 0.11)) // matches the terminal view's own background
                    .overlay(alignment: .bottom) {
                        if !session.running {
                            Label("Session ended", systemImage: "stop.circle")
                                .font(.callout)
                                .padding(.horizontal, 12)
                                .padding(.vertical, 6)
                                .glassEffect(.regular, in: .capsule)
                                .padding(.bottom, 12)
                        }
                    }
            } else {
                ContentUnavailableView {
                    Label("No Sessions", systemImage: IconKey.terminal.symbol())
                } description: {
                    Text("Open a shell, or set Settings > General > Default Terminal to Built-in to connect here.")
                } actions: {
                    Button("New Shell") { model.openShell() }
                        .keyboardShortcut("t")
                }
            }
        }
        .frame(minWidth: 640, minHeight: 360)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                ProfileMenu(model: model, showNewProfile: $showNewProfile, deleting: $deleting)
            }
        }
        .task { await model.loadProfiles() }
        .sheet(isPresented: $showNewProfile) {
            ProfileEditorSheet { name in
                Task {
                    await model.loadProfiles()
                    await model.switchProfile(name)
                }
            }
        }
        .confirmationDialog(
            "Delete profile \(deleting ?? "")?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } })
        ) {
            Button("Delete", role: .destructive) {
                if let name = deleting { Task { await model.deleteProfile(name) } }
            }
        } message: {
            Text("Ferry removes it from ~/.aws/config and ~/.aws/credentials. Both files are backed up first.")
        }
        .alert("Terminal", isPresented: Binding(get: { model.error != nil }, set: { if !$0 { model.error = nil } })) {
            Button("OK") { model.error = nil }
        } message: {
            Text(model.error ?? "")
        }
    }
}

private struct TabStrip: View {
    @Bindable var model: TerminalModel

    var body: some View {
        HStack(spacing: 4) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 4) {
                    ForEach(model.sessions) { session in
                        TabButton(session: session, selected: session.id == model.current?.id) {
                            model.selection = session.id
                        } close: {
                            model.close(session.id)
                        }
                    }
                }
            }
            Button("New Shell", systemImage: "plus") { model.openShell() }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .keyboardShortcut("t")
                .help("New shell tab (⌘T)")
            if let current = model.current {
                Button("Close Tab") { model.close(current.id) }
                    .keyboardShortcut("w")
                    .hidden()
                    .frame(width: 0)
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
    }
}

private struct TabButton: View {
    let session: TerminalSession
    let selected: Bool
    let select: () -> Void
    let close: () -> Void

    var body: some View {
        HStack(spacing: 6) {
            Image(icon: session.isShell ? .terminal : .hostEc2)
                .foregroundStyle(session.running ? Theme.teal : .secondary)
                .accessibilityHidden(true)
            Text(session.title).lineLimit(1)
            if let profile = session.profile {
                Text(profile)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Button("Close \(session.title)", systemImage: "xmark", action: close)
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .font(.caption)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 4)
        .background(selected ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: .capsule)
        .contentShape(.capsule)
        .onTapGesture(perform: select)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isSelected, .isButton] : .isButton)
    }
}

/// "AWS Profile" toolbar menu: pick the profile for the current shell, create or delete one.
private struct ProfileMenu: View {
    let model: TerminalModel
    @Binding var showNewProfile: Bool
    @Binding var deleting: String?

    var body: some View {
        let shell = model.current.map { $0.isShell && $0.running } ?? false
        let active = model.current?.profile ?? model.defaultProfile
        Menu {
            Section(shell ? "Use in This Shell" : "Use in New Shells") {
                Button {
                    Task { await model.switchProfile(nil) }
                } label: {
                    if active == nil { Label("No Profile", systemImage: "checkmark") } else { Text("No Profile") }
                }
                ForEach(model.profiles, id: \.name) { p in
                    Button {
                        Task { await model.switchProfile(p.name) }
                    } label: {
                        if active == p.name { Label(p.name, systemImage: "checkmark") } else { Text(p.name) }
                    }
                }
            }
            Divider()
            Button("New Profile…", systemImage: "plus") { showNewProfile = true }
            Menu("Delete Profile") {
                ForEach(model.profiles, id: \.name) { p in
                    Button(p.name) { deleting = p.name }
                }
            }
            .disabled(model.profiles.isEmpty)
        } label: {
            Label(active ?? String(localized: "No Profile"), systemImage: IconKey.hostEc2.symbol())
                .labelStyle(.titleAndIcon)
        }
        .help("AWS profile (AWS_PROFILE) for the shell")
    }
}

/// Hosts the session's existing terminal view; the same NSView moves between tab switches.
private struct TerminalHost: NSViewRepresentable {
    let session: TerminalSession

    func makeNSView(context: Context) -> LocalProcessTerminalView {
        session.view
    }

    func updateNSView(_ view: LocalProcessTerminalView, context: Context) {
        DispatchQueue.main.async { view.window?.makeFirstResponder(view) }
    }
}
