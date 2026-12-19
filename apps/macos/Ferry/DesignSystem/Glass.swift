import SwiftUI

// All Liquid Glass usage goes through these modifiers (PLAN §5.2): glass for controls, not content.
// With Reduce Transparency on, they fall back to an opaque control background.

extension View {
    /// Interactive glass for custom controls such as the search field and icon buttons.
    func glassControl(tint: Color? = nil, in shape: some Shape = .capsule) -> some View {
        modifier(GlassModifier(glass: .regular.tint(tint).interactive(), shape: shape))
    }

    /// Static glass for grouped surfaces such as banners.
    func glassSurface(tint: Color? = nil, in shape: some Shape = .rect(cornerRadius: Theme.cornerRadius)) -> some View {
        modifier(GlassModifier(glass: .regular.tint(tint), shape: shape))
    }
}

private struct GlassModifier<S: Shape>: ViewModifier {
    let glass: Glass
    let shape: S
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.glassSnapshot) private var snapshot

    func body(content: Content) -> some View {
        if snapshot {
            content
                .background(.regularMaterial, in: shape)
                .overlay(shape.stroke(.white.opacity(0.25)))
                .shadow(color: .black.opacity(0.12), radius: 4, y: 1)
        } else if reduceTransparency {
            content
                .background(Color(nsColor: .controlBackgroundColor), in: shape)
                .overlay(shape.stroke(.separator))
        } else {
            content
                .glassEffect(glass, in: shape)
                .overlay {
                    if contrast == .increased { shape.stroke(.primary.opacity(0.4)) }
                }
        }
    }
}

extension EnvironmentValues {
    /// Offscreen renders cannot show glass (the window server composites it); draw a material stand-in.
    @Entry var glassSnapshot = false
}

extension Color {
    /// Light tint for state, e.g. "tunnel up". Never the only signal (pair with an icon or text).
    static let glassAccent = Theme.teal.opacity(0.35)
    static let glassWarning = Color.orange.opacity(0.35)
}

/// Groups sibling glass shapes so they blend and morph together.
struct GlassGroup<Content: View>: View {
    var spacing: CGFloat = Theme.spacing
    @ViewBuilder var content: Content

    var body: some View {
        GlassEffectContainer(spacing: spacing) { content }
    }
}

/// Icon-only glass button with the accessibility label and tooltip every icon button needs.
struct GlassIconButton: View {
    let title: LocalizedStringKey
    let icon: IconKey
    var shortcut: KeyEquivalent?
    var spinning = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(icon: icon)
                .symbolRenderingMode(.hierarchical)
                .symbolEffect(.rotate, isActive: spinning)
                .font(.body.weight(.medium))
                .frame(width: 32, height: 32)
                .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .glassControl(in: .circle)
        .accessibilityLabel(Text(title))
        .help(Text(title))
        .modifier(OptionalShortcut(key: shortcut))
    }
}

private struct OptionalShortcut: ViewModifier {
    let key: KeyEquivalent?

    func body(content: Content) -> some View {
        if let key { content.keyboardShortcut(key) } else { content }
    }
}
