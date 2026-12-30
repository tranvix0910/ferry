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
            if let session = model.current, session.hostID != nil, !session.ports.isEmpty || !session.forwards.isEmpty {
                PortsBar(model: model, session: session)
                Divider()
            }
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
                // Fills the pane, else the VStack centers and the tab strip floats mid-window.
                .frame(maxWidth: .infinity, maxHeight: .infinity)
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

/// Ports listening on the host of an SSH-over-SSM tab, each forwardable over the tab's connection.
private struct PortsBar: View {
    let model: TerminalModel
    let session: TerminalSession

    var body: some View {
        HStack(spacing: 8) {
            Label("Ports", systemImage: "point.3.connected.trianglepath.dotted")
                .font(.callout.weight(.medium))
                .foregroundStyle(.secondary)
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(ports, id: \.self) { port in chip(port) }
                }
            }
            Toggle("Auto-forward", isOn: Binding(get: { session.autoForward },
                                                 set: { on in Task { await model.setAutoForward(on, in: session) } }))
                .toggleStyle(.switch)
                .controlSize(.mini)
                .help("Forward every port this host listens on, now and next time")
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
    }

    /// Listening ports plus forwarded ones that stopped listening (the forward still stands).
    private var ports: [UInt16] {
        Array(Set(session.ports.map(\.port)).union(session.forwards.keys)).sorted()
    }

    @ViewBuilder private func chip(_ port: UInt16) -> some View {
        let label = session.ports.first { $0.port == port }?.label
        HStack(spacing: 6) {
            Text(label.map { "\($0) · \(port)" } ?? "\(port)").monospacedDigit()
            if let local = session.forwards[port] {
                Button("localhost:\(local)", systemImage: "arrow.up.right.square") {
                    if let url = URL(string: "http://localhost:\(local)") { NSWorkspace.shared.open(url) }
                }
                .help("Open http://localhost:\(local)")
                Button("Stop Forwarding", systemImage: "xmark") { Task { await model.stopForward(port, in: session) } }
                    .labelStyle(.iconOnly)
                    .help("Stop forwarding port \(port)")
            } else {
                Button("Forward") { Task { await model.forward(port, in: session) } }
                    .help("Forward localhost to port \(port) on the host")
            }
        }
        .font(.callout)
        .buttonStyle(.borderless)
        .padding(.horizontal, 10)
        .padding(.vertical, 3)
        .background(.quaternary, in: .capsule)
    }
}

/// "AWS Profile" toolbar menu: pick the profile for the current shell, create or delete one.
/// Connect tabs use the host's own profile, so the menu shows it and offers a shell with it instead.
private struct ProfileMenu: View {
    let model: TerminalModel
    @Binding var showNewProfile: Bool
    @Binding var deleting: String?

    var body: some View {
        let connectTab = model.current.map { !$0.isShell } ?? false
        let shell = model.current.map { $0.isShell && $0.running } ?? false
        let active = model.current?.profile ?? (connectTab ? nil : model.defaultProfile)
        Menu {
            if connectTab {
                Section("This Tab Uses the Host's Profile") {
                    Label(active ?? String(localized: "No Profile"), systemImage: "lock").disabled(true)
                    if let active {
                        Button("New Shell with \(active)", systemImage: "plus") { model.openShell(profile: active) }
                    }
                }
            } else {
                profilePicker(shell: shell, active: active)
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
            Label(active ?? String(localized: "No Profile"), systemImage: connectTab ? "lock" : IconKey.hostEc2.symbol())
                .labelStyle(.titleAndIcon)
        }
        .help(connectTab ? "This tab uses the host's AWS profile" : "AWS profile (AWS_PROFILE) for the shell")
    }

    @ViewBuilder private func profilePicker(shell: Bool, active: String?) -> some View {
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
