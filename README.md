# Ferry

A lightweight menu bar (macOS) and tray (Windows) app that finds your hosts, EC2 instances or any SSH server, and connects to them in one step: SSM shell, SSH, or port forwarding.

> **Status:** pre-alpha, v0.2 in progress. The Rust core, the `ferry` CLI and the macOS app build and run. The Windows app is written but has not been built or run on Windows yet. Tunnels have only been tested against fake child processes so far.

## Features

- **Menu bar panel / tray flyout:** type a few letters, press Enter, get an SSM or SSH shell.
- **Quick Search:** a global hotkey (Option-Space on macOS, Ctrl+Alt+Space on Windows) opens a centered search window from anywhere.
- **Main window:** sidebar by source (AWS profile, SSH config), sortable host table, detail pane with addresses and tags.
- **Tunnels:** saved port-forward presets over SSM (to the instance or a remote host such as RDS) or `ssh -L`, bound on 127.0.0.1 only, with auto reconnect, start on launch and port-conflict checks.
- **Notifications:** tunnel failed, tunnel reconnected, SSO session about to expire (with Sign In).

| macOS panel | Quick Search | Main window |
|---|---|---|
| ![Panel with tunnels, dark](docs/screenshots/panel-with-tunnels-dark.png) | ![Quick Search, dark](docs/screenshots/quick-search-dark.png) | ![Main window, light](docs/screenshots/main-window-light.png) |

| Tunnels | Tunnel editor | Settings |
|---|---|---|
| ![Tunnels, light](docs/screenshots/tunnels-light.png) | ![Tunnel editor, light](docs/screenshots/tunnel-editor-light.png) | ![AWS settings](docs/screenshots/settings-aws-light.png) |

Screenshots are rendered offscreen from sample data, so glass controls show a material stand-in instead of live Liquid Glass.

## Goals

- Click the menu bar icon, type a few letters, press Enter, get a shell. Under 5 seconds.
- Native on both platforms: SwiftUI with Liquid Glass on macOS 26, WinUI 3 with Mica on Windows 11.
- Reuses what you already have: `~/.aws` profiles and SSO, `~/.ssh/config`, ssh-agent. Ferry stores no credentials.
- Port-forward tunnels (RDS, internal services) that survive sleep/wake and network changes.

## Architecture

One Rust core, two thin native shells. See [docs/PLAN.md](docs/PLAN.md).

| Path | What |
|---|---|
| `crates/ferry-core` | All logic: config, AWS, inventory, connect, tunnels, storage |
| `crates/ferry-platform` | OS layer: process supervision, terminals, port owner |
| `crates/ferry-ffi` | UniFFI bindings for Swift and C# |
| `crates/ferry-cli` | The `ferry` command |
| `apps/macos` | SwiftUI shell |
| `apps/windows` | WinUI 3 shell |

## Building

Requires Rust (stable, 1.88+). Ferry reads `~/.aws` and `~/.ssh/config` and stores no credentials.

### CLI

```bash
cargo build
cargo test
cargo run -p ferry-cli -- doctor          # what Ferry detects on this machine
cargo run -p ferry-cli -- list            # cached hosts, optionally: list <query>
cargo run -p ferry-cli -- login <profile> # aws sso login for a profile
```

### macOS app

Requires macOS 26+ and Xcode 26+. The Xcode project runs `scripts/build-apple.sh` (universal `ferry-ffi` + `ferry`, Swift bindings, `FerryCore.xcframework`) before compiling.

```bash
xcodebuild -project apps/macos/Ferry.xcodeproj -scheme Ferry -configuration Debug -derivedDataPath build/dd build
open build/dd/Build/Products/Debug/Ferry.app
```

Details (XcodeGen, signing, screenshots): [apps/macos/README.md](apps/macos/README.md).

### Windows app (unverified)

Not yet built or run on Windows. The intended steps, on Windows 11 with Visual Studio 2022, the .NET 8 SDK and `uniffi-bindgen-cs`:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-windows.ps1
dotnet build apps/windows/Ferry.sln -c Debug -p:Platform=x64
```

Details: [apps/windows/README.md](apps/windows/README.md).

## Roadmap

Tracked as [GitHub milestones](https://github.com/tranvix0910/ferry/milestones): M0 Foundations → v0.1 macOS → v0.1 Windows → v0.2 Tunnels and Quick Search → v0.3 Daily driver.

## License

[MIT](LICENSE)
