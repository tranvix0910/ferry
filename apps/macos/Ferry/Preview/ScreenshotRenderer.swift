#if DEBUG
import AppKit
import SwiftUI

/// `Ferry --render-screenshots <dir>` writes the panel and Settings with sample data as PNGs, then quits.
/// Used for docs/screenshots when screen capture is not permitted.
@MainActor
enum ScreenshotRenderer {
    static func runIfRequested() {
        let args = CommandLine.arguments
        guard let i = args.firstIndex(of: "--render-screenshots"), i + 1 < args.count else { return }
        let dir = URL(fileURLWithPath: args[i + 1], isDirectory: true)
        for scheme in [ColorScheme.light, .dark] {
            let name = scheme == .light ? "light" : "dark"
            render(PanelView(model: .sample()).background(.background), scheme, dir.appending(path: "panel-\(name).png"))
            render(PanelView(model: .sample(query: "api", scanning: true, ssoExpired: false)).background(.background),
                   scheme, dir.appending(path: "panel-search-\(name).png"))
            let settings = SettingsModel.sample()
            let panes: [(String, AnyView)] = [
                ("general", AnyView(GeneralSettings(model: settings))), ("aws", AnyView(AwsSettings(model: settings))),
                ("ssh", AnyView(SshSettings(model: settings))), ("advanced", AnyView(AdvancedSettings(model: settings))),
            ]
            for (pane, view) in panes {
                render(view.frame(width: 560, height: 420).background(.background), scheme,
                       dir.appending(path: "settings-\(pane)-\(name).png"))
            }
        }
        exit(0)
    }

    /// Hosts the view in an offscreen window so AppKit-backed controls (Form, TabView) draw too.
    private static func render(_ view: some View, _ scheme: ColorScheme, _ url: URL) {
        let host = NSHostingView(rootView: view.environment(\.colorScheme, scheme).environment(\.glassSnapshot, true))
        host.appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
        let size = host.fittingSize
        let window = NSWindow(contentRect: CGRect(origin: CGPoint(x: -10_000, y: -10_000), size: size),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.appearance = host.appearance
        window.contentView = host
        window.orderFrontRegardless()
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return }
        host.cacheDisplay(in: host.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: url)
        window.orderOut(nil)
    }
}
#endif
