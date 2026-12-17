# Ferry

A lightweight menu bar (macOS) and tray (Windows) app that finds your hosts, EC2 instances or any SSH server, and connects to them in one step: SSM shell, SSH, or port forwarding.

> **Status:** pre-alpha. Milestone M0 (foundations) is in progress. Nothing is usable yet.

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

Requires Rust 1.88+.

```bash
cargo build
cargo test
cargo run -p ferry-cli -- doctor
```

The macOS and Windows apps get build instructions in M0.

## Roadmap

Tracked as [GitHub milestones](https://github.com/tranvix0910/ferry/milestones): M0 Foundations → v0.1 macOS → v0.1 Windows → v0.2 Tunnels and Quick Search → v0.3 Daily driver.

## License

[MIT](LICENSE)
