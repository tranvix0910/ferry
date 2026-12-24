#if DEBUG
import AppKit
import SwiftUI

/// `Ferry --render-screenshots <dir>` writes the panel, Quick Search, main window and Settings with sample data as PNGs, then quits.
/// Used for docs/screenshots when screen capture is not permitted.
@MainActor
enum ScreenshotRenderer {
    static func runIfRequested() {
        let args = CommandLine.arguments
        guard let i = args.firstIndex(of: "--render-screenshots"), i + 1 < args.count else { return }
        let dir = URL(fileURLWithPath: args[i + 1], isDirectory: true)
        NSApp.activate() // inactive apps draw sidebar selection without its accent
        for scheme in [ColorScheme.dark, .light] {
            let name = scheme == .light ? "light" : "dark"
            NSApp.appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
            render(PanelView(model: .sample()).background(.background), scheme, dir.appending(path: "panel-\(name).png"))
            render(PanelView(model: .sample(query: "api", scanning: true, ssoExpired: false)).background(.background),
                   scheme, dir.appending(path: "panel-search-\(name).png"))
            render(QuickSearchView(model: .sample(query: "api", ssoExpired: false)) {}.padding(Theme.spacing * 4)
                .background(.background), scheme, dir.appending(path: "quick-search-\(name).png"))
            render(MainWindowView(model: .sample()).frame(width: 1200, height: 600), scheme,
                   dir.appending(path: "main-window-\(name).png"), titled: true)
            render(MainWindowView(model: .sample(inspector: true)).frame(width: 1440, height: 680), scheme,
                   dir.appending(path: "main-window-inspector-\(name).png"), titled: true)
            render(PanelView(model: .sample(ssoExpired: false, tunnels: true)).background(.background), scheme,
                   dir.appending(path: "panel-with-tunnels-\(name).png"))
            render(TunnelsView(model: .sample()).frame(width: 760, height: 360).background(.background), scheme,
                   dir.appending(path: "tunnels-\(name).png"))
            render(TunnelEditor(model: .sample()).frame(height: 640).background(.background), scheme,
                   dir.appending(path: "tunnel-editor-\(name).png"))
            render(MainWindowView(model: .sample(sidebar: .group(id: "g1"), inspector: true)).frame(width: 1440, height: 680),
                   scheme, dir.appending(path: "favorites-groups-\(name).png"), titled: true)
            render(ManualHostEditor(model: .sample()).background(.background), scheme,
                   dir.appending(path: "manual-host-editor-\(name).png"))
            render(DeviceCodeView(model: .sample(deviceCode: true)).padding(Theme.spacing * 4).background(.background),
                   scheme, dir.appending(path: "sso-device-code-\(name).png"))
            render(PowerConfirmSheet(model: .sample(power: SampleData.powerPlan())).background(.background), scheme,
                   dir.appending(path: "power-confirm-production-\(name).png"))
            let settings = SettingsModel.sample()
            let panes: [(String, AnyView)] = [
                ("general", AnyView(GeneralSettings(model: settings))), ("aws", AnyView(AwsSettings(model: settings))),
                ("ssh", AnyView(SshSettingsTab(model: settings))), ("advanced", AnyView(AdvancedSettings(model: settings))),
            ]
            for (pane, view) in panes {
                render(view.frame(width: 560, height: pane == "advanced" ? 520 : 420).background(.background), scheme,
                       dir.appending(path: "settings-\(pane)-\(name).png"))
            }
        }
        exit(0)
    }

    /// Hosts the view in an offscreen window so AppKit-backed controls (Form, TabView) draw too.
    /// `titled` renders the whole window (toolbar, sidebar) instead of just the view.
    private static func render(_ view: some View, _ scheme: ColorScheme, _ url: URL, titled: Bool = false) {
        let root = view.environment(\.glassSnapshot, true)
        let host = NSHostingView(rootView: root.environment(\.colorScheme, scheme))
        host.appearance = titled ? nil : NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
        let size = host.fittingSize
        let window = NSWindow(contentRect: CGRect(origin: CGPoint(x: -10_000, y: -10_000), size: size),
                              styleMask: titled ? [.titled] : .borderless,
                              backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
        window.contentView = host
        window.orderFrontRegardless()
        if titled { window.makeKey() } // key window draws sidebar selection in its normal color
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(titled ? 1.0 : 0.5))
        let frame = titled ? frame(of: window) : host
        guard let rep = frame.bitmapImageRepForCachingDisplay(in: frame.bounds) else { return }
        // Layer colors resolve against the current drawing appearance, not only the window's.
        window.effectiveAppearance.performAsCurrentDrawingAppearance { frame.cacheDisplay(in: frame.bounds, to: rep) }
        try? rep.representation(using: .png, properties: [:])?.write(to: url)
        window.orderOut(nil)
    }

    private static func frame(of window: NSWindow) -> NSView {
        window.contentView?.superview ?? window.contentView ?? NSView()
    }
}
#endif
