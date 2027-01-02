# macOS shell

SwiftUI menu bar app (macOS 26+, Swift 6 strict concurrency, Liquid Glass). See docs/PLAN.md §5.2.

## Build

```sh
xcodebuild -project apps/macos/Ferry.xcodeproj -scheme Ferry -configuration Debug -skipPackagePluginValidation build
```

The `RustCore` aggregate target runs `scripts/build-apple.sh` first. It builds `ferry-ffi` and `ferry` for arm64 and x86_64, merges them with `lipo`, regenerates the UniFFI Swift bindings in `Ferry/Core/Generated/` (committed, rewritten only when they change) and writes `Frameworks/FerryCore.xcframework` (gitignored). A Run Script phase copies the universal `ferry` CLI into `Ferry.app/Contents/Helpers/`.

Local builds are ad-hoc signed (`-`). Release builds force Hardened Runtime. Debug builds skip it because library validation would refuse Xcode's ad-hoc `Ferry.debug.dylib`.

## Project file

`Ferry.xcodeproj` is generated from `project.yml` with [XcodeGen](https://github.com/yonaskolb/XcodeGen). Commit both files, and never edit the `.xcodeproj` by hand:

```sh
brew install xcodegen
cd apps/macos && xcodegen
```

## Layout

| Folder | What |
|---|---|
| `Ferry/App/` | `@main` app, `MenuBarExtra` (`.window` style), main `Window` (⌘0), Settings scene |
| `Ferry/Features/` | Screens: menu bar panel, Quick Search (`NSPanel`, ⌥Space via KeyboardShortcuts), main window, Tunnels (stub), Settings |
| `Ferry/Core/` | `CoreBridge` actor (the only caller of the Rust core) and `Generated/` UniFFI bindings |
| `Ferry/DesignSystem/` | `Glass.swift` (all Liquid Glass usage), `Theme.swift` (brand colors), `IconMap.swift` (`IconKey` to SF Symbols, from design/icon-map.md) |
| `Ferry/Resources/` | Asset catalog (`AppIcon`, `MenuBarIcon` template image) and `Localizable.xcstrings` |
| `Ferry/Preview/` | Debug-only sample data for previews, and `ScreenshotRenderer` |
| `FerryTests/` | Swift Testing unit tests (`xcodebuild ... test`) |

## Screenshots

`docs/screenshots/` is rendered from sample data by the Debug app, no screen recording permission needed:

```sh
Ferry.app/Contents/MacOS/Ferry --render-screenshots docs/screenshots
```

The README banner and GIFs in `docs/media/` come from the same renderer:

```sh
Ferry.app/Contents/MacOS/Ferry --render-demo /tmp/frames
scripts/demo-media.py /tmp/frames
```

Offscreen windows cannot composite Liquid Glass, so these renders draw a material stand-in for glass controls.

## Icons

`AppIcon` and `MenuBarIcon` are copied from `design/app-icon/export/` (re-run `scripts/export-icons.sh` there, then copy again). The menu bar glyph uses the 16 px (@1x) and 36 px (@2x) files as a template image. The Icon Composer `Ferry.icon` cannot be built headlessly. Once it is made in Icon Composer, add it to the target and it replaces `AppIcon`.
