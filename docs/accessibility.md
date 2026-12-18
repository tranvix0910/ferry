# Accessibility (macOS)

Status of the v0.3 accessibility pass (#37, macOS part). "Verified" means checked in code, by a unit test, or in the offscreen renders in `docs/screenshots`. "Needs a human" means it needs a real session with VoiceOver, Full Keyboard Access or display settings, which an agent cannot drive.

## What the code does

| Area | Implementation | Status |
|---|---|---|
| Host rows (panel, Quick Search) | One VoiceOver element. The label is name, kind, state, SSM status, instance/address (`HostSummary.accessibilityDescription`). The value is "Favorite". Traits are Button plus Selected. The hint is "Press Return to connect". A named action adds or removes the favorite. | Verified (unit test `deviceCodeEventShowsSheetAndRowReadsAsOnePhrase`) |
| Host table (main window) | A native `Table`: rows, columns and sorting come from AppKit. The favorite star has the label "Favorite". | Verified in code |
| Section headers | Header trait, combined into one element. Counts read as "N hosts" with plural variants. | Verified in code |
| Status never by color alone | State, SSM, scan errors, tunnel status and validation messages all pair an SF Symbol with text. The source error badge shows an icon and a count. Production shows a shield icon and the word "Production". | Verified in screenshots |
| Icon-only buttons | Every one has `accessibilityLabel` and `help`: glass footer buttons, Clear Search, favorite stars, Copy Connect Command, Open in AWS Console, New Group, Show in Finder, Change Host. | Verified in code |
| Groups sidebar | Label plus "N hosts" value, with named actions Rename and Delete Group, so you don't need drag and drop. "Add to Group" in the host context menu does the same as dragging. | Verified in code |
| Manual host editor | Validation messages show under each field with an error icon. The message is also the field's accessibility hint. Focus starts on Name. Return saves, Esc cancels. | Verified in screenshot `manual-host-editor-*` |
| Power confirmation | Header trait on the title. Host, account, region and instance are shown as labeled rows. On production hosts the name field gets focus, and Return confirms only when the typed name matches. Stop and Reboot use the `.destructive` role. Esc cancels. | Verified (unit test `powerRequestNeedsTypedNameForProduction`, screenshot) |
| SSO device code | The code is shown in a 40 pt monospaced font, is selectable, and reads letter by letter ("W D J B M J H T"). Copy Code is Cmd-C, Open Browser is Return, Cancel is Esc. | Verified in code and screenshot |
| Reduce Transparency | All glass goes through `Glass.swift`, which switches to an opaque `controlBackgroundColor` and a separator stroke. | Verified in code (render needs a human, see below) |
| Increase Contrast | Glass controls get a `primary.opacity(0.4)` stroke. System controls adapt on their own. | Verified in code |
| Dynamic Type | macOS has no system-wide Dynamic Type. All text uses text styles (`.body`, `.caption` and so on), so it follows the sidebar and text size settings where SwiftUI supports them. Fixed sizes are used only for icons and the device code. | Partial, by platform |

## Keyboard

| Where | Keys |
|---|---|
| Panel and Quick Search | Up/Down to move, Return to connect, Cmd-Return for Connect With, Cmd-C to copy the command, Cmd-D to toggle the favorite, Esc to clear or close, Cmd-R to refresh |
| Main window | Return to connect, Cmd-Return for Connect With, Cmd-D to toggle the favorite, Cmd-N for Add Host (New Tunnel on the Tunnels page), Cmd-I for details, Cmd-R to refresh, Cmd-C to copy the command |
| Sheets | Return runs the default action, Esc cancels |

## Needs a human

Run these on a Mac with the app built from this branch.

- [ ] VoiceOver (Cmd-F5): move through the panel. Each host reads as one phrase, and the favorite action is in the Actions rotor (VO-Cmd-Space).
- [ ] VoiceOver: the main window sidebar reads groups with their counts. Rename and Delete Group are in the Actions rotor.
- [ ] VoiceOver: the device code panel takes focus when it opens and reads the code letter by letter.
- [ ] Full Keyboard Access (System Settings > Keyboard > Keyboard Navigation): Tab reaches every control in the inspector, Settings > Advanced and every sheet in a sensible order.
- [ ] Reduce Transparency on: the panel, Quick Search and the device code panel draw opaque backgrounds. Offscreen renders always use a material stand-in, so they cannot show this.
- [ ] Increase Contrast on: glass controls show their outline, and text on glass stays readable in light and dark.
- [ ] Drag a host from the table onto a group in the sidebar. The folder icon fills while you hover.
- [ ] Larger sidebar text size (System Settings > Appearance > Sidebar icon size): rows do not clip.
- [ ] Accessibility Inspector audit (Xcode > Open Developer Tool) on the panel, main window and Settings, with no warnings about missing labels or contrast.

## App icon

`Assets.xcassets/AppIcon.appiconset` has all ten macOS slots (16 to 512 at 1x and 2x). The files match `design/app-icon/export` byte for byte. A Liquid Glass `Ferry.icon` built in Icon Composer from `design/app-icon/layers` still needs a human, because Icon Composer is a GUI app.
