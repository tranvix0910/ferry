import AppKit
import SwiftUI

/// Shows `DeviceCodeView` in a floating glass panel while native sign-in waits, so it stays up when
/// the menu bar panel closes and the browser takes focus.
@MainActor
final class DeviceCodeController {
    private let model: PanelModel
    private var panel: NSPanel?

    init(model: PanelModel) {
        self.model = model
        model.onDeviceCodeChange = { [weak self] visible in if visible { self?.show() } else { self?.close() } }
    }

    private func show() {
        let panel = panel ?? makePanel()
        self.panel = panel
        panel.center()
        NSApp.activate()
        panel.makeKeyAndOrderFront(nil)
    }

    private func close() {
        panel?.orderOut(nil)
    }

    private func makePanel() -> NSPanel {
        let host = NSHostingView(rootView: DeviceCodeView(model: model))
        let panel = KeyPanel(contentRect: CGRect(origin: .zero, size: host.fittingSize),
                            styleMask: [.borderless, .fullSizeContentView], backing: .buffered, defer: true)
        panel.contentView = host
        panel.isFloatingPanel = true
        panel.level = .floating
        panel.hidesOnDeactivate = false
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.isMovableByWindowBackground = true
        panel.isReleasedWhenClosed = false
        panel.setAccessibilityTitle(String(localized: "AWS Sign-In"))
        return panel
    }
}

/// Borderless panels refuse key status by default; the sheet needs it for Copy and Return.
private final class KeyPanel: NSPanel {
    override var canBecomeKey: Bool { true }
}
