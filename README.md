<div align="center">

<img src="design/app-icon/export/ferry-256.png" alt="Ferry app icon" width="128" height="128">

# Ferry

**Find a host, press Enter, get a shell.**

A menu bar (macOS) and tray (Windows) app for EC2 instances and SSH servers:
SSM shells, SSH, SSH over SSM and port-forward tunnels, from one search box.

[![CI](https://github.com/tranvix0910/ferry/actions/workflows/ci.yml/badge.svg)](https://github.com/tranvix0910/ferry/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/tranvix0910/ferry?label=release)](https://github.com/tranvix0910/ferry/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-macOS%2026%2B%20%7C%20Windows%2011-lightgrey)

[Install](#install) · [Features](#features) · [Screenshots](#screenshots) · [CLI](#command-line) · [Building](#building) · [Architecture](#architecture)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/main-window-inspector-dark.png">
  <img src="docs/screenshots/main-window-inspector-light.png" alt="Ferry main window: sidebar with sources and groups, host table with SSM status, and the inspector for an EC2 instance" width="900">
</picture>

</div>

## Why Ferry

Getting a shell on an EC2 instance usually means finding the instance ID in the console, remembering the profile and region, then typing an `aws ssm start-session` command. Ferry indexes every AWS profile and your `~/.ssh/config` once, so the next connect is a few keystrokes from the menu bar.

- **Fast:** click the menu bar icon or press the global hotkey, type a few letters, press Enter.
- **Uses what you already have:** `~/.aws` profiles and SSO, `~/.ssh/config`, ssh-agent, and the terminal you already use. Ferry stores no credentials.
- **Native on both platforms:** SwiftUI with Liquid Glass on macOS 26, WinUI 3 with Mica on Windows 11, one shared Rust core.

## Install

### macOS with Homebrew

```bash
brew install --cask tranvix0910/tap/ferry
xattr -dr com.apple.quarantine /Applications/Ferry.app
```

This installs `Ferry.app` and links the `ferry` CLI onto your PATH. Builds are not notarized yet, so the second command is needed: without it macOS blocks the app and kills the CLI.

### Direct download

Get the latest build from [Releases](https://github.com/tranvix0910/ferry/releases/latest).

| Platform | File | Notes |
|---|---|---|
| macOS 26+ (Apple silicon and Intel) | `Ferry-<version>.dmg` | Drag Ferry to Applications. The CLI is at `Ferry.app/Contents/Helpers/ferry`: `ln -s /Applications/Ferry.app/Contents/Helpers/ferry /usr/local/bin/ferry` |
| Windows 11 22H2+ x64 | `Ferry-win-x64-Setup.exe` | Or `Ferry-win-x64-Portable.zip` |
| Windows 11 22H2+ Arm64 | `Ferry-win-arm64-Setup.exe` | Or `Ferry-win-arm64-Portable.zip` |

Both apps update themselves from GitHub Releases (Sparkle on macOS, Velopack on Windows). Until signing is set up, Gatekeeper blocks the macOS app (right-click > Open) and SmartScreen warns on Windows.

### Requirements

| Feature | Needs |
|---|---|
| SSM shell, SSM tunnels, SSH over SSM | [AWS CLI v2](https://docs.aws.amazon.com/cli/latest/userguide/getting-started-install.html) and the [Session Manager plugin](https://docs.aws.amazon.com/systems-manager/latest/userguide/session-manager-working-with-install-plugin.html) (`brew install awscli` and `brew install --cask session-manager-plugin`) |
| SSH, SSH tunnels | OpenSSH (built into macOS and Windows 11) |
| AWS inventory | A profile in `~/.aws/config` with `ec2:DescribeInstances` and `ssm:DescribeInstanceInformation` |

Run `ferry doctor` to see which tools, profiles and paths Ferry finds.

## Features

<table>
<tr>
<td width="50%" valign="top">

**Connect**
- SSH over SSM by default for EC2 (`ssh` with `ferry proxy-ssm` as ProxyCommand, no open port 22), with the SSH user and key or password set per instance. SSM shell and plain SSH are in Connect With.
- Opens in Terminal, iTerm2, Ghostty or WezTerm on macOS, and Windows Terminal or a console window on Windows.
- Quick Search from anywhere: Option-Space on macOS, Ctrl+Alt+Space on Windows.
- Built-in terminal tabs with an AWS profile picker that switches `AWS_PROFILE` in the running shell.
- On macOS, ports listening on an SSH-over-SSM host show up in the terminal and forward to localhost in one click, over the same SSH connection.

**Files (macOS)**
- Browse a host over SFTP, download files, and upload with a file picker or drag and drop. EC2 goes over SSM, so no open port 22 is needed. Uses the host's key or ssh-agent; password logins are not supported here yet.

**Tunnels**
- Saved port-forward presets over SSM, to the instance or a remote host such as RDS, or over `ssh -L`.
- Bound to 127.0.0.1 only, with port-conflict checks and start on launch.
- Reconnect with backoff after sleep, network changes and SSM idle timeouts.

</td>
<td width="50%" valign="top">

**Organize**
- Inventory from every AWS profile and region, `~/.ssh/config`, and hosts you add by hand.
- Favorites (Cmd-D / Ctrl+D), groups by drag and drop, and Recent from your connect history.
- Search matches names, instance IDs, IPs and tags, with favorites and recent hosts ranked first.

**AWS**
- Native SSO sign-in (device flow) that writes the same token cache as the AWS CLI.
- Create SSO or access-key profiles and delete profiles in the app; `~/.aws` files are backed up first.
- Start, Stop and Reboot with a two-step confirmation. Hosts tagged as production require typing the name. Read-only mode turns the actions off.
- Open in AWS Console, settings export and import, and notifications for tunnel failures and SSO expiry.

</td>
</tr>
</table>

## Screenshots

Screenshots follow your GitHub theme (light or dark). They are rendered from sample data, so glass controls show a material stand-in for live Liquid Glass.

<table>
<tr>
<th width="33%">Menu bar panel</th>
<th width="33%">Quick Search</th>
<th width="33%">Tunnel editor</th>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/panel-with-tunnels-dark.png"><img src="docs/screenshots/panel-with-tunnels-light.png" alt="Menu bar panel with active, reconnecting and failed tunnels, and recent hosts"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/quick-search-dark.png"><img src="docs/screenshots/quick-search-light.png" alt="Quick Search window filtering hosts"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/tunnel-editor-dark.png"><img src="docs/screenshots/tunnel-editor-light.png" alt="Tunnel editor for an SSM port forward to a remote host"></picture></td>
</tr>
</table>

<table>
<tr>
<th width="50%">Tunnels</th>
<th width="50%">Favorites and groups</th>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/tunnels-dark.png"><img src="docs/screenshots/tunnels-light.png" alt="Tunnels list with status and uptime"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/favorites-groups-dark.png"><img src="docs/screenshots/favorites-groups-light.png" alt="A host group with the inspector open"></picture></td>
</tr>
</table>

<table>
<tr>
<th width="33%">SSO sign-in</th>
<th width="33%">Power confirmation</th>
<th width="33%">Settings</th>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/sso-device-code-dark.png"><img src="docs/screenshots/sso-device-code-light.png" alt="SSO device code with Copy Code and Open Browser"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/power-confirm-production-dark.png"><img src="docs/screenshots/power-confirm-production-light.png" alt="Stopping a production instance requires typing its name"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/settings-aws-dark.png"><img src="docs/screenshots/settings-aws-light.png" alt="AWS settings with profiles and regions"></picture></td>
</tr>
</table>

## Command line

The `ferry` CLI uses the same core and database as the apps.

```bash
ferry doctor                                    # tools, profiles and paths Ferry detects
ferry list --refresh                            # scan AWS profiles and ~/.ssh/config
ferry list api                                  # cached hosts, fuzzy filtered
ferry connect <host-id>                         # SSH over SSM for EC2, SSH otherwise
ferry connect <host-id> --method ssh-over-ssm   # SSH through an SSM tunnel
ferry connect <host-id> --print                 # print the command (token redacted)
ferry login <profile>                           # aws sso login
ferry login <profile> --native                  # Ferry's own SSO device flow
```

SSH over SSM from plain `ssh` or `~/.ssh/config`:

```bash
ssh -o ProxyCommand="ferry proxy-ssm %h %p --profile prod --region us-east-1" ec2-user@i-0123456789abcdef0
```

The SSH user for `ssh-over-ssm` comes from the `ssh.user.<profile>` setting (default `ec2-user`). Tunnels are managed in the apps; the CLI has no tunnel command yet.

## Architecture

One Rust core with all the logic, and two thin native shells that call it through [UniFFI](https://mozilla.github.io/uniffi-rs/) bindings.

```mermaid
flowchart LR
    subgraph Apps
        mac["macOS app<br/>SwiftUI, Liquid Glass"]
        win["Windows app<br/>WinUI 3, Mica"]
        cli["ferry CLI"]
    end
    ffi["ferry-ffi<br/>UniFFI: Swift and C#"]
    core["ferry-core<br/>inventory, connect, tunnels,<br/>AWS, SSO, SQLite store"]
    plat["ferry-platform<br/>processes, terminals, ports"]
    mac --> ffi
    win --> ffi
    ffi --> core
    cli --> core
    ffi --> plat
    cli --> plat
    plat --> core
    core -- "AWS SDK" --> aws[("EC2, SSM, SSO")]
    plat -- "spawns" --> tools["aws ssm start-session<br/>session-manager-plugin<br/>ssh"]
```

| Path | What |
|---|---|
| [`crates/ferry-core`](crates/ferry-core) | All logic: config, AWS, inventory, connect, tunnels, storage. `#![forbid(unsafe_code)]` |
| [`crates/ferry-platform`](crates/ferry-platform) | OS layer: process supervision, terminal launchers, port owner lookup |
| [`crates/ferry-ffi`](crates/ferry-ffi) | UniFFI bindings for Swift and C# |
| [`crates/ferry-cli`](crates/ferry-cli) | The `ferry` command |
| [`apps/macos`](apps/macos) | SwiftUI app, Sparkle updates |
| [`apps/windows`](apps/windows) | WinUI 3 app, Velopack installer |

The design and its decisions are in [docs/PLAN.md](docs/PLAN.md).

### Security

- Ferry never stores AWS keys or SSH keys. It reads `~/.aws` and `~/.ssh/config`, and the SSO token cache it writes is the AWS CLI's own format (mode 0600).
- The SSM session token is passed to the plugin through an environment variable and redacted in printed commands and logs.
- Tunnels listen on 127.0.0.1 only. Settings export never includes secrets or machine paths.
- Report vulnerabilities as described in [SECURITY.md](SECURITY.md).

## Building

Requires Rust 1.88+.

```bash
cargo build
cargo test
cargo run -p ferry-cli -- doctor
```

**macOS app:** macOS 26+ and Xcode 26+. The Xcode project runs `scripts/build-apple.sh` (universal Rust libraries, Swift bindings, `FerryCore.xcframework`) before compiling.

```bash
xcodebuild -project apps/macos/Ferry.xcodeproj -scheme Ferry -configuration Debug -derivedDataPath build/dd -skipPackagePluginValidation build
open build/dd/Build/Products/Debug/Ferry.app
```

**Windows app:** Windows 11 with Visual Studio 2022, the .NET 8 SDK and `uniffi-bindgen-cs`.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-windows.ps1
dotnet build apps/windows/Ferry.sln -c Debug -p:Platform=x64
```

Set `FERRY_DATA_DIR` to an absolute path to keep test runs away from your real database. More detail: [apps/macos/README.md](apps/macos/README.md), [apps/windows/README.md](apps/windows/README.md), and [docs/RELEASING.md](docs/RELEASING.md) for release builds and signing.

## Status

Ferry is alpha (v0.5). The macOS app and the CLI have been used against real AWS accounts: inventory across profiles, SSM shells in Terminal, iTerm2 and Ghostty, SSM tunnels and SSH over SSM. The Windows installer builds in CI and starts on Windows 11, but most Windows features still need a check on real hardware. Native SSO sign-in and EC2 power actions are tested against mocks only. Open work is tracked in [milestones](https://github.com/tranvix0910/ferry/milestones) and [issues](https://github.com/tranvix0910/ferry/issues).

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) and the [changelog](CHANGELOG.md).

## License

[MIT](LICENSE)
