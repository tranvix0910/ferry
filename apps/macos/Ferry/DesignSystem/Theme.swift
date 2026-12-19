import SwiftUI

/// Brand colors from design/app-icon/README.md and the 8 pt layout grid.
enum Theme {
    static let teal = Color(red: 0x2E / 255, green: 0xC4 / 255, blue: 0xB6 / 255)
    static let navy = Color(red: 0x0E / 255, green: 0x4D / 255, blue: 0x7A / 255)

    static let panelWidth: CGFloat = 380
    static let panelHeight: CGFloat = 520
    /// Base grid unit. Use multiples (and half steps of 4) for every padding and spacing.
    static let spacing: CGFloat = 8
    static let cornerRadius: CGFloat = 16
    static let rowRadius: CGFloat = 8
}
