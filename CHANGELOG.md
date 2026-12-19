# Changelog

All notable changes are documented here. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

- Repository scaffold: Rust workspace, input validators, `ferry doctor`, CI.
- Rust core: AWS profile and SSO discovery, EC2 and SSM inventory, `~/.ssh/config` hosts, connect argv, SQLite cache, UniFFI surface; CLI `list`, `connect`, `login`, `doctor`.
- macOS menu bar panel: glass search field, results grouped by source, SSM and state labels, SSO-expired banner with Sign In, keyboard shortcuts (Return, Cmd-Return, Cmd-C, Cmd-R, Cmd-,, Esc).
- macOS Settings: General (launch at login, terminal), AWS (per-profile scan toggle and regions), SSH, Advanced (tool paths, data folder, log level).
- Windows tray flyout and Settings (written, not yet built on Windows).
