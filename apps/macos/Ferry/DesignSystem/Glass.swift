import SwiftUI

// All Liquid Glass usage goes through these modifiers (PLAN §5.2): glass for controls, not content.

extension View {
    /// Interactive glass for custom controls such as the search field and icon buttons.
    func glassControl(tint: Color? = nil, in shape: some Shape = .capsule) -> some View {
        glassEffect(.regular.tint(tint).interactive(), in: shape)
    }

    /// Static glass for grouped surfaces such as the panel footer.
    func glassSurface(in shape: some Shape = .rect(cornerRadius: Theme.cornerRadius)) -> some View {
        glassEffect(.regular, in: shape)
    }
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
