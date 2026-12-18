import AppKit
import KeyboardShortcuts
import SwiftUI

extension KeyboardShortcuts.Name {
    /// Global Quick Search hotkey, ⌥Space by default (PLAN §5.1). Rebind in Settings > General.
    static let quickSearch = Self("quickSearch", initial: .init(.space, modifiers: [.option]))
}

/// Owns the Spotlight-style Quick Search panel and the global hotkey that toggles it.
@MainActor
final class QuickSearchController {
    static let size = CGSize(width: 640, height: 440)

    private let model: PanelModel
    private lazy var panel = QuickSearchPanel(size: Self.size) { [weak self] in
        // The Connect With popover takes key focus; keep the panel open behind it.
        if self?.model.connectWithRow == nil { self?.close() }
    }

    init(model: PanelModel) {
        self.model = model
        KeyboardShortcuts.onKeyDown(for: .quickSearch) { [weak self] in self?.toggle() }
    }

    func toggle() {
        if panel.isVisible { close() } else { show() }
    }

    func show() {
        model.query = ""
        if panel.contentView == nil {
            panel.contentView = NSHostingView(rootView: QuickSearchView(model: model) { [weak self] in self?.close() })
        }
        let mouse = NSEvent.mouseLocation
        if let screen = NSScreen.screens.first(where: { NSMouseInRect(mouse, $0.frame, false) }) ?? NSScreen.main {
            panel.setFrame(Self.frame(size: Self.size, in: screen.visibleFrame), display: false)
        }
        panel.makeKeyAndOrderFront(nil)
    }

    func close() {
        model.connectWithRow = nil
        panel.orderOut(nil)
    }

    /// Centered horizontally, a little above the middle like Spotlight, always fully on screen.
    nonisolated static func frame(size: CGSize, in visible: CGRect) -> CGRect {
        let y = visible.midY - size.height / 2 + visible.height * 0.1
        let clamped = min(max(y, visible.minY), visible.maxY - size.height)
        return CGRect(origin: CGPoint(x: (visible.midX - size.width / 2).rounded(), y: clamped.rounded()), size: size)
    }
}

/// Non-activating floating panel: takes keyboard focus without pulling the user out of their current app.
final class QuickSearchPanel: NSPanel {
    private let onResign: () -> Void

    init(size: CGSize, onResign: @escaping () -> Void) {
        self.onResign = onResign
        super.init(contentRect: CGRect(origin: .zero, size: size),
                   styleMask: [.nonactivatingPanel, .borderless, .fullSizeContentView],
                   backing: .buffered, defer: true)
        isFloatingPanel = true
        level = .floating
        hidesOnDeactivate = false
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient]
        isOpaque = false
        backgroundColor = .clear
        hasShadow = true
        isReleasedWhenClosed = false
        animationBehavior = .utilityWindow
    }

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    override func resignKey() {
        super.resignKey()
        onResign()
    }
}
