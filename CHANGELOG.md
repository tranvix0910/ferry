# Changelog

All notable changes are documented here. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

- Repository scaffold: Rust workspace, input validators, `ferry doctor`, CI.
- Rust core: AWS profile and SSO discovery, EC2 and SSM inventory, `~/.ssh/config` hosts, connect argv, SQLite cache, UniFFI surface; CLI `list`, `connect`, `login`, `doctor`.
- macOS menu bar panel: glass search field, results grouped by source, SSM and state labels, SSO-expired banner with Sign In, keyboard shortcuts (Return, Cmd-Return, Cmd-C, Cmd-R, Cmd-,, Esc).
- macOS Settings: General (launch at login, terminal), AWS (per-profile scan toggle and regions), SSH, Advanced (tool paths, data folder, log level).
- Windows tray flyout and Settings (written, not yet built on Windows).
- Tunnels: supervisor with backoff and silent SSM session renewal, presets in SQLite, 127.0.0.1-only binding, port-conflict check with the owning process, orphan cleanup after a crash, `on_network_change` probe. FFI: `tunnels`, `save_tunnel`, `delete_tunnel`, `start_tunnel`, `stop_tunnel`, `check_port`, `on_network_change`; events `TunnelChanged`, `SsoExpiring`.
- Tunnels screen, editor and tray/menu bar toggles on macOS and Windows; notifications for tunnel failures, reconnects and expiring SSO sessions.
- Quick Search window with a global hotkey and the main window (sidebar, host table, detail pane) on both shells.
- macOS terminals: iTerm2, Ghostty and WezTerm besides Terminal.app.
- Refresh honors the per-profile scan and region settings and the `path.*` tool overrides; Settings can list enabled regions and show the caller identity.
