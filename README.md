# Ferry

A lightweight menu bar (macOS) and tray (Windows) app that finds your hosts, EC2 instances or any SSH server, and connects to them in one step: SSM shell, SSH, or port forwarding.

> **Status:** alpha, v0.3. The Rust core, the `ferry` CLI and the macOS app build and run. The Windows app is written and its view-model tests pass, but it has not been built or run on Windows yet. Tunnels, power actions and the native SSO sign-in have only been tested against fakes and mocks so far.

## Features

- **Menu bar panel / tray flyout:** type a few letters, press Enter, get an SSM or SSH shell.
- **Quick Search:** a global hotkey (Option-Space on macOS, Ctrl+Alt+Space on Windows) opens a centered search window from anywhere.
- **Main window:** sidebar with All Hosts, Recent, Favorites, Tunnels, Groups and Sources (AWS profiles, SSH config, manual hosts), a sortable host table and a detail pane with addresses and tags.
- **Connect methods:** SSM shell, SSH, and SSH over SSM (`ssh` with `ferry proxy-ssm` as ProxyCommand, no open port 22 needed).
- **Tunnels:** saved port-forward presets over SSM (to the instance or a remote host such as RDS) or `ssh -L`, bound on 127.0.0.1 only, with auto reconnect, start on launch and port-conflict checks.
- **Favorites, groups, history:** star a host (Cmd-D / Ctrl+D), drag hosts into groups, and Recent comes from your connect history. Search ranks favorites and recent hosts first.
- **Manual hosts:** add any SSH host by hand (Cmd-N / Ctrl+N), with the same validation `ferry connect` uses.
- **Native SSO sign-in:** the AWS device flow inside Ferry, with the code shown in large type. The token goes to `~/.aws/sso/cache` in the AWS CLI format, so both tools share it. Falls back to `aws sso login`.
- **EC2 power actions:** Start, Stop and Reboot with a confirmation that shows account, region and instance. Production-tagged hosts require typing the name. Read-only mode hides them.
- **Open in AWS Console** and **settings export/import** (JSON; credentials, tokens and machine paths never leave the machine).
- **Notifications:** tunnel failed, tunnel reconnected, SSO session about to expire (with Sign In).
- **Auto-update:** Sparkle on macOS, Velopack on Windows.

| Menu bar panel | Quick Search | Main window |
|---|---|---|
| ![Panel with tunnels, light](docs/screenshots/panel-with-tunnels-light.png) | ![Quick Search, dark](docs/screenshots/quick-search-dark.png) | ![Main window, light](docs/screenshots/main-window-light.png) |

| Favorites and groups | Tunnels | Tunnel editor |
|---|---|---|
| ![Group with inspector, light](docs/screenshots/favorites-groups-light.png) | ![Tunnels, light](docs/screenshots/tunnels-light.png) | ![Tunnel editor, light](docs/screenshots/tunnel-editor-light.png) |

| SSO sign-in | Power confirmation | Manual host |
|---|---|---|
| ![SSO device code, light](docs/screenshots/sso-device-code-light.png) | ![Stop a production host, dark](docs/screenshots/power-confirm-production-dark.png) | ![Manual host editor, dark](docs/screenshots/manual-host-editor-dark.png) |

Screenshots are rendered offscreen from sample data, so glass controls show a material stand-in instead of live Liquid Glass.

## Install

**macOS with Homebrew** installs the app and links the `ferry` CLI onto your PATH:

```bash
brew install --cask tranvix0910/tap/ferry
xattr -dr com.apple.quarantine /Applications/Ferry.app
```

The second command is needed while builds are unsigned; without it macOS blocks the app and kills the CLI.

Or download the latest build from [Releases](https://github.com/tranvix0910/ferry/releases):

- **macOS 26+:** `Ferry-<version>.dmg`. Open it and drag Ferry to Applications. The `ferry` CLI ships inside the app at `Ferry.app/Contents/Helpers/ferry`; link it onto your PATH with `ln -s /Applications/Ferry.app/Contents/Helpers/ferry /usr/local/bin/ferry`.
- **Windows 11 22H2+:** `Ferry-win-x64-Setup.exe` or `Ferry-win-arm64-Setup.exe`.

Both apps update themselves from GitHub Releases. Until signing secrets are configured, builds are unsigned: macOS Gatekeeper blocks the app (right-click > Open) and Windows SmartScreen warns. Ferry needs the AWS CLI v2 and the Session Manager plugin for SSM features, and OpenSSH for SSH.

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
cargo run -p ferry-cli -- doctor
```

Usage:

```bash
ferry doctor                          # tools, profiles and paths Ferry detects
ferry list [query]                    # cached hosts, fuzzy filtered
ferry connect <host-id>               # SSM for EC2, SSH otherwise
ferry connect <host-id> --method ssh-over-ssm --print   # show the command (token redacted)
ferry login <profile>                 # aws sso login
ferry login <profile> --native        # Ferry's own SSO device flow
```

SSH over SSM from plain `ssh` (also what `--method ssh-over-ssm` runs):

```bash
ssh -o ProxyCommand="ferry proxy-ssm %h %p --profile prod --region us-east-1" ec2-user@i-0123456789abcdef0
```

Tunnels are created, started and stopped in the apps (Tunnels screen, or the toggles in the panel/flyout). The CLI has no tunnel command yet.

### macOS app

Requires macOS 26+ and Xcode 26+. The Xcode project runs `scripts/build-apple.sh` (universal `ferry-ffi` + `ferry`, Swift bindings, `FerryCore.xcframework`) before compiling.

```bash
xcodebuild -project apps/macos/Ferry.xcodeproj -scheme Ferry -configuration Debug -derivedDataPath build/dd build
open build/dd/Build/Products/Debug/Ferry.app
```

Details (XcodeGen, signing, screenshots): [apps/macos/README.md](apps/macos/README.md).

### Windows app (unverified)

Not yet built or run on Windows (CI builds it on windows-latest). The intended steps, on Windows 11 with Visual Studio 2022, the .NET 8 SDK and `uniffi-bindgen-cs`:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-windows.ps1
dotnet build apps/windows/Ferry.sln -c Debug -p:Platform=x64
```

Details: [apps/windows/README.md](apps/windows/README.md). Release builds and signing: [docs/RELEASING.md](docs/RELEASING.md).

## Roadmap

Tracked as [GitHub milestones](https://github.com/tranvix0910/ferry/milestones): M0 Foundations → v0.1 macOS → v0.1 Windows → v0.2 Tunnels and Quick Search → v0.3 Daily driver.

## License

[MIT](LICENSE)
