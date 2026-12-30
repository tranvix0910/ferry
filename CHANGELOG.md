# Changelog

All notable changes are documented here. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [0.6.0] - 2026-12-30

### Added

- macOS: Files browses a host over SFTP, with download, upload (also by drag and drop), progress and cancel. It uses the system `ssh` and the host's SSH settings, over SSM for EC2. Password logins are not supported there yet.
- New Profile takes a session token, so temporary access keys (`ASIA…`) work.

### Fixed

- Exported `AWS_ACCESS_KEY_ID` keys no longer override the profile: Ferry always uses each profile's own credentials, and picking a profile in the built-in terminal clears exported keys in that shell.
- macOS: the empty Terminal section keeps its tab strip at the top instead of the middle of the window.
- macOS: SSH Settings saves the user name as typed when an input method (e.g. Vietnamese Telex) is still composing it.
- Stopping a tunnel, or quitting, no longer waits for an AWS `StartSession` call that is still in flight.
- macOS: each SSH-over-SSM terminal tab has its own connection, so closing one no longer ends other tabs to the same host or their port forwards.

## [0.5.0] - 2026-12-24

### Changed

- Connect to an online EC2 instance now uses SSH over SSM by default. SSM Shell stays in Connect With, and Settings > General > Connect to EC2 with switches the default back. `ferry connect` follows the same setting (`connect.ec2`).
- macOS: the Terminal section's toolbar shows only its own items. The host buttons (Refresh, Copy, Connect, Details) had nothing to act on there.
- macOS: on a connect tab the AWS profile menu shows the host's profile, locked, and offers a new shell with it.

### Added

- SSH Settings per EC2 instance: user, and a key file, a password typed in the terminal (never stored), or ssh's defaults. Ferry asks the first time you connect with SSH over SSM; change them later from the host menu.
- macOS: the built-in terminal lists ports listening on an SSH-over-SSM host (Linux, from `/proc/net/tcp`) and forwards them to localhost with one click, or automatically per host. Both reuse the tab's own ssh connection (ControlMaster), so no extra SSM session or IAM permission is needed. Settings > General > Detect listening ports turns it off.

## [0.4.1] - 2026-12-23

### Changed

- macOS: the built-in terminal now lives under Terminal in the main window's sidebar instead of a separate window. ⌥⌘T and Built-in connects switch the main window to it; sessions keep running while you switch to other sidebar items. Terminal colors are a fixed dark theme.

## [0.4.0] - 2026-12-22

### Added

- Built-in terminal: set Default Terminal to Built-in and Connect opens a tab in Ferry's Terminal window (macOS: SwiftTerm, ⌥⌘T; Windows: xterm.js in WebView2 on ConPTY, from the tray menu). New shell tabs come with an AWS profile picker that sets `AWS_PROFILE` in the running shell.
- Create and delete AWS profiles from Ferry (Terminal toolbar and Settings > AWS): SSO profiles go to `~/.aws/config`, access keys to `~/.aws/credentials` (0600). Both files are backed up to `<file>.bak-ferry-<ns>` before every change.

## [0.3.1] - 2026-12-21

### Fixed

- macOS: the 0.3.0 `.dmg` aborted at launch with "Library not loaded: Sparkle.framework". Ad-hoc builds were signed with Hardened Runtime, whose library validation rejects the ad-hoc Sparkle framework. Ad-hoc builds now skip Hardened Runtime (Developer ID builds keep it), and the release script launches the signed app before packaging it.

### Added

- Homebrew: `brew install --cask tranvix0910/tap/ferry` installs the app and links the `ferry` CLI.

## [0.3.0] - 2026-12-18

First release with packaged builds. It includes everything from M0, v0.1, v0.2 and v0.3.

### v0.3: Daily driver

- SSH over SSM: `ferry proxy-ssm <instance-id> <port> --profile <p> --region <r>` as an ssh ProxyCommand, and a new connect method `ssh-over-ssm` (`ferry connect --method ssh-over-ssm`). The SSH user comes from the `ssh.user.<profile>` setting, default `ec2-user`.
- Native SSO device flow (`aws-sdk-ssooidc`) for `[sso-session]` and legacy SSO profiles. The token is written to `~/.aws/sso/cache/<sha1>.json` in the AWS CLI format (mode 0600, via temp file and rename). Available as `ferry login --native` and in both apps, which show the device code with Copy Code and Open Browser and fall back to `aws sso login`.
- Favorites, groups, manual hosts and connect history (migration 3). Search ranks favorites first, then recent hosts. Manual hosts get `manual:` ids, the same validation as connect, and survive refresh.
- EC2 Start, Stop and Reboot with a two-step confirmation (one-time token, 2-minute expiry). Hosts tagged `Environment`/`env`/`stage` = `prod`/`production` require typing the name. Read-only mode hides the actions and makes the core refuse them.
- Open in AWS Console (aws, aws-cn and aws-us-gov partitions).
- Settings export/import as JSON (schema version 1): tunnels, favorites, groups, manual hosts and settings. Merge or replace, validated before anything changes, applied in one transaction. Secret-named settings and `path.*` tool overrides are never exported or imported.
- macOS: Favorites and Groups in the sidebar and panel, star toggle (Cmd-D), drag hosts onto groups, Add Host sheet (Cmd-N), device-code panel, power actions in the inspector and context menus, Read-Only Mode and Backup in Settings > Advanced, VoiceOver row labels. Quitting now stops every tunnel first.
- Windows: the same features in the main window, tray flyout and Quick Search (Ctrl+D, Ctrl+N, Shift+F10 actions menu), a new app icon and tray icons. Not yet built or run on Windows.
- Release pipeline: `release.yml` builds a universal `.dmg` with Sparkle 2 updates and x64/ARM64 Velopack installers on a `v*` tag, uploads them to a draft GitHub Release, and signs only when the secrets exist. Winget manifest templates. See `docs/RELEASING.md`.

### v0.2: Tunnels, Quick Search, main window

- Tunnels: supervisor with backoff and silent SSM session renewal, presets in SQLite, 127.0.0.1-only binding, port-conflict check with the owning process, orphan cleanup after a crash, `on_network_change` probe. FFI: `tunnels`, `save_tunnel`, `delete_tunnel`, `start_tunnel`, `stop_tunnel`, `check_port`, `on_network_change`; events `TunnelChanged`, `SsoExpiring`.
- Tunnels screen, editor and tray/menu bar toggles on macOS and Windows; notifications for tunnel failures, reconnects and expiring SSO sessions.
- Quick Search window with a global hotkey and the main window (sidebar, host table, detail pane) on both shells.
- macOS terminals: iTerm2, Ghostty and WezTerm besides Terminal.app.
- Refresh honors the per-profile scan and region settings and the `path.*` tool overrides; Settings can list enabled regions and show the caller identity.

### v0.1 and M0: Core, CLI, menu bar and tray

- Repository scaffold: Rust workspace, input validators, `ferry doctor`, CI.
- Rust core: AWS profile and SSO discovery, EC2 and SSM inventory, `~/.ssh/config` hosts, connect argv, SQLite cache, UniFFI surface; CLI `list`, `connect`, `login`, `doctor`.
- macOS menu bar panel: glass search field, results grouped by source, SSM and state labels, SSO-expired banner with Sign In, keyboard shortcuts (Return, Cmd-Return, Cmd-C, Cmd-R, Cmd-,, Esc).
- macOS Settings: General (launch at login, terminal), AWS (per-profile scan toggle and regions), SSH, Advanced (tool paths, data folder, log level).
- Windows tray flyout and Settings (written, not yet built on Windows).
