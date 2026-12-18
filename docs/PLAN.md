# Ferry: Development Plan

> A lightweight tray / menu bar app for macOS and Windows that finds hosts (EC2 or any SSH server) and connects to them in one step: SSM shell, SSH, or port forwarding.
>
> Revision 2, 2026-12-17. Renamed from the working name "Hostbar" and updated after review. Crate versions and platform API names must be re-checked against current docs when each milestone starts.

**Changes from revision 1**

- Name: Ferry. CLI: `ferry`. Crates: `ferry-core`, `ferry-platform`, `ferry-ffi`, `ferry-cli`.
- OS-specific `unsafe` code moved into its own crate (`ferry-platform`) so `ferry-core` can keep `#![forbid(unsafe_code)]`.
- Tunnel health checks no longer open a TCP connection every 15 s (§4.7).
- §8.1 states plainly that the `StartSession` token is visible in the plugin's argv, as with AWS CLI.
- Process lifetime differences between macOS and Windows are written down (§4.2).
- Windows target is Windows 11 22H2+ only. No Windows 10 fallback.
- v0.1 scope cut to the tray panel and one terminal per OS; the main window moves to v0.2.
- Estimates redone (§11).

---

## 1. Architecture: one Rust core, two native shells

| Layer | macOS | Windows |
|---|---|---|
| UI | SwiftUI (macOS 26+), **Liquid Glass** | WinUI 3 / Windows App SDK (C#), **Mica + Acrylic** |
| Icons | SF Symbols | Fluent UI System Icons |
| Bindings | UniFFI → Swift | UniFFI → C# (`uniffi-bindgen-cs`) |
| Core | `ferry-core` (Rust): config, AWS, inventory, connect, tunnels, storage | same crate |
| OS layer | `ferry-platform` (Rust): process groups, terminals, port owner | Job Objects, Win32 |
| CLI | `ferry` | `ferry.exe` |

**Why this split**

- Liquid Glass controls exist only in SwiftUI/AppKit. Mica and Acrylic are DWM backdrops; WinUI 3 is the native way to use them with matching Fluent controls.
- Considered and rejected: Tauri + `window-vibrancy`. It can apply Mica/Acrylic backdrops, but cannot render Liquid Glass controls, so the macOS side would look non-native. Revisit if the two-UI cost becomes too high.
- All logic is written once in Rust. Each UI shell is thin: views, tray, hotkey, notifications, OS event forwarding.
- Rule: **the shells never call AWS or spawn processes themselves.** Everything goes through the core, so behavior is identical on both platforms and testable without a UI.

---

## 2. Quality targets

| Area | Target |
|---|---|
| Lightweight | Idle RAM < 40 MB (macOS), < 60 MB (Windows). Idle CPU ≈ 0%. Installer < 25 MB |
| Fast | Panel shows cached hosts in < 300 ms. Search responds in < 16 ms over 5,000 hosts |
| Stable | No panics cross the FFI boundary. Tunnels auto-reconnect. Quitting never leaves orphan processes |
| Secure | No self-stored credentials. Tunnels bind `127.0.0.1` only. No shell string building. No tokens in logs |
| Native | Apple HIG and Windows Fluent guidelines. Keyboard-first, dark/light, high contrast, VoiceOver / Narrator |

**Minimum OS**

- macOS 26 (Tahoe). Apple Silicon + Intel (universal).
- Windows 11 22H2+. x64 + ARM64.

**Identity**

- Bundle ID / package identity: `io.github.tranvix0910.ferry`
- Data dir: `~/Library/Application Support/Ferry` and `%LOCALAPPDATA%\Ferry`

---

## 3. Repository layout

```
ferry/
├── Cargo.toml                  # workspace
├── crates/
│   ├── ferry-core/             # all logic, #![forbid(unsafe_code)]
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── config/         # ~/.aws/config, ~/.ssh/config
│   │       ├── aws/            # credentials, SSO, EC2, SSM
│   │       ├── inventory/      # merge sources, cache, search index
│   │       ├── connect/        # build SSM/SSH invocations
│   │       ├── tunnel/         # port-forward supervisor
│   │       ├── store/          # SQLite: cache, presets, history
│   │       ├── validate.rs     # instance ID, region, alias, port checks
│   │       ├── icons.rs        # semantic icon keys (§6)
│   │       ├── events.rs
│   │       └── error.rs
│   ├── ferry-platform/         # Platform trait + macos.rs / windows.rs; the only crate with unsafe
│   ├── ferry-ffi/              # UniFFI exports (Swift + C#)
│   └── ferry-cli/              # `ferry` binary
├── apps/
│   ├── macos/                  # Ferry.xcodeproj, App/, Features/, Core/, DesignSystem/, Resources/
│   └── windows/                # Ferry.sln, Ferry.App/ (WinUI 3), Ferry.Core/ (generated bindings)
├── design/
│   ├── app-icon/
│   └── icon-map.md
├── scripts/
│   ├── build-apple.sh
│   ├── build-windows.ps1
│   └── release/
└── docs/
```

`ferry-cli` serves two roles: it is what external terminals run (`ferry connect <host-id>`), so the UI never passes tokens or long command lines to a terminal; and it is a usable CLI on its own.

---

## 4. Rust core

### 4.1. Main crates

| Purpose | Crate |
|---|---|
| Async runtime | `tokio` (`rt-multi-thread`, `process`, `net`, `time`, `sync`, `macros`) |
| AWS | `aws-config` (feature `sso`), `aws-sdk-ec2`, `aws-sdk-ssm`, `aws-sdk-sts`, `aws-sdk-ssooidc` |
| SQLite | `rusqlite` (feature `bundled`) |
| Fuzzy search | `nucleo-matcher` |
| Errors | `thiserror` (no `anyhow` in public API; `anyhow` allowed in `ferry-cli`) |
| CLI | `clap` (derive) |
| Logging | `tracing`, `tracing-oslog` (macOS), `tracing-appender` (Windows) |
| Serialization | `serde`, `serde_json` |
| FFI | `uniffi`, version pinned to what `uniffi-bindgen-cs` supports |
| Secrets (if ever needed) | `keyring` |
| File watching | `notify` |
| Paths | `directories` |
| Windows APIs | `windows` crate (in `ferry-platform` only) |

No SSH library. The system OpenSSH client is used on both platforms so ssh-agent, `ProxyJump`, and the user's existing config work unchanged.

### 4.2. Platform abstraction (`ferry-platform`)

```rust
pub trait Platform: Send + Sync {
    fn data_dir(&self) -> PathBuf;
    fn find_binary(&self, kind: BinaryKind) -> Option<PathBuf>;      // ssh, session-manager-plugin, aws
    fn spawn_supervised(&self, cmd: SafeCommand) -> io::Result<SupervisedChild>;
    fn kill_tree(&self, child: &SupervisedChild) -> io::Result<()>;
    fn port_owner(&self, port: u16) -> Option<ProcessInfo>;
    fn open_terminal(&self, term: TerminalKind, args: &[String]) -> io::Result<()>;
    fn installed_terminals(&self) -> Vec<TerminalKind>;
}
```

| Concern | macOS | Windows |
|---|---|---|
| Data dir | `~/Library/Application Support/Ferry` | `%LOCALAPPDATA%\Ferry` |
| AWS/SSH config | `~/.aws`, `~/.ssh` | `%USERPROFILE%\.aws`, `%USERPROFILE%\.ssh` |
| `ssh` | `/usr/bin/ssh` | `%SystemRoot%\System32\OpenSSH\ssh.exe` |
| SSM plugin | `/opt/homebrew/bin/` or `/usr/local/bin/session-manager-plugin` | `C:\Program Files\Amazon\SessionManagerPlugin\bin\session-manager-plugin.exe` |
| Kill process tree | Own process group (`process_group(0)`), `killpg` | Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` |
| **If Ferry crashes** | **Children keep running.** Cleaned up on next launch (§4.7) | Children die with the job handle |
| Port owner | `libproc` / `lsof -i` | `GetExtendedTcpTable` + `QueryFullProcessImageNameW` |
| Hide console windows | n/a | `CREATE_NO_WINDOW` for background tunnels |

### 4.3. Data model

```rust
pub struct Host {
    pub id: HostId,                  // "aws:<account>:<region>:<instance-id>" | "ssh:<alias>" | "manual:<uuid>"
    pub name: String,
    pub source: HostSource,
    pub addresses: Addresses,
    pub tags: Vec<(String, String)>,
    pub state: HostState,            // Running | Stopped | Pending | Unknown
    pub ssm: SsmStatus,              // Online | ConnectionLost | NotManaged
    pub os: HostOs,                  // Linux | Windows | MacOs | Unknown
    pub last_seen: DateTime,
}

pub enum HostSource {
    Ec2 { profile: String, account_id: String, region: String, instance_id: String,
          vpc_id: Option<String>, subnet_id: Option<String> },
    SshConfig { alias: String },
    Manual { hostname: String, user: Option<String>, port: u16, identity: Option<PathBuf> },
}

pub enum ConnectMethod { SsmShell, Ssh, SshOverSsm }

pub struct TunnelPreset {
    pub id: Uuid,
    pub name: String,                // "RDS prod → 5433"
    pub via: TunnelVia,              // Ssm { host } | Ssh { host }
    pub local_port: u16,             // always 127.0.0.1
    pub remote: RemoteTarget,        // { host: Option<String>, port: u16 }
    pub auto_reconnect: bool,
    pub start_on_launch: bool,
}

pub enum TunnelState { Stopped, Starting, Up { since: DateTime },
                       Reconnecting { attempt: u32, next_in: Duration }, Failed { reason: ErrorKind } }
```

### 4.4. Configuration sources

**AWS**

- Profiles from `config` and `credentials`; honor `AWS_CONFIG_FILE` and `AWS_SHARED_CREDENTIALS_FILE`.
- Credentials via the `aws-config` default chain per profile: SSO (`[sso-session]` and legacy), `credential_process`, `role_arn` + `source_profile`, static keys.
- `sts:GetCallerIdentity` resolves the account ID and validates the profile.

**SSO login**

- v0.1: run `aws sso login --profile <p>` if AWS CLI is installed.
- v0.3: native device flow via `aws-sdk-ssooidc`. Write the token to `~/.aws/sso/cache/<sha1>.json` in AWS CLI's format so both tools share it.
- Emit `SsoExpiring` 15 minutes before `expiresAt`.

**SSH**

- Collect aliases from `Host` lines, following `Include`, skipping wildcard patterns.
- Resolve each alias with `ssh -G <alias>`. This spawns one process per alias, so: run in parallel (bounded), cache results keyed by config file mtimes, resolve lazily for large configs.
- `Match exec` in user configs runs a command on every `ssh -G`. Document this; offer a setting to resolve on demand only.
- Watch config files and reload on change.

### 4.5. Inventory

- Scan (profile, region) pairs concurrently with `tokio::JoinSet` bounded by a `Semaphore` (~8).
- Regions from `ec2:DescribeRegions`; user selects which ones to scan (default: enabled regions).
- EC2 via `DescribeInstances` paginator. SSM status via `ssm:DescribeInstanceInformation`.
- Show the SQLite cache first, refresh in the background (every 10 minutes, on manual refresh, or when the panel opens).
- One failing profile or region never fails the whole scan. Errors are stored per source and shown as a badge.
- In-memory search index scored by `nucleo-matcher` over name, ID, IPs, and tag values. Favorites and recent hosts get a boost.

### 4.6. Connecting

**SSM shell (no AWS CLI required)**

1. Call `ssm:StartSession` via the SDK → `SessionId`, `StreamUrl`, `TokenValue`.
2. Run `session-manager-plugin` with the arguments AWS CLI uses: `<response json> <region> StartSession <profile> <request json> <endpoint>`.

**SSH:** `ssh <alias>`, or `ssh -p <port> <user>@<host>` for manual hosts.

**SSH over SSM:** `ssh -o ProxyCommand="ferry proxy-ssm %h %p --profile <p> --region <r>" <user>@<instance-id>`.

**Default method**

- SSH config host → `Ssh`.
- EC2 with SSM `Online` → `SsmShell`.
- EC2 without SSM → `Ssh` only if the instance matches an SSH config entry (by alias, IP, or DNS name). Otherwise show "Not reachable via SSM" with a "Connect with SSH…" option. No network probing.
- Always overridable.

**External terminals**

| Platform | Terminal | Launch | Order |
|---|---|---|---|
| macOS | Terminal.app | AppleScript `do script` | v0.1 |
| macOS | Ghostty | `open -na Ghostty --args -e ferry connect <id>` (verify flag handling) | v0.2 |
| macOS | iTerm2 | AppleScript `create window with default profile command` | v0.2 |
| Windows | Windows Terminal | `wt.exe new-tab --title <name> -- ferry.exe connect <id>` | v0.1 |
| Windows | Fallback | Spawn `ferry.exe connect <id>` with `CREATE_NEW_CONSOLE` | v0.1 |
| Both | WezTerm | `wezterm start -- ferry connect <id>` | later |

AppleScript-driven terminals trigger the macOS Automation (TCC) prompt on first use. The first-run flow explains it before the prompt appears.

The only thing passed to a terminal is `ferry connect <validated-host-id>`.

### 4.7. Tunnel supervisor

- One `tokio` task per tunnel owning one child: `session-manager-plugin` with `AWS-StartPortForwardingSession` / `AWS-StartPortForwardingSessionToRemoteHost`, or `ssh -N -L 127.0.0.1:<local>:<host>:<remote>`.
- Before start: try binding `127.0.0.1:<port>`. If taken, report the owning process.
- **Health:** watch child exit and parse stderr for known failure lines. Do **not** connect to the local port on a timer: every connect opens a real stream to the remote and pollutes database logs. Probe once only after a wake or network-change event.
- Reconnect with exponential backoff (1, 2, 4 … 60 s, with jitter). Credential errors stop retries and surface "SSO sign-in required".
- SSM sessions end on idle timeout (default 20 minutes) and max session duration. Treat these as normal ends and reconnect silently; don't count them as failures.
- SSH tunnels add `-o ServerAliveInterval=15 -o ServerAliveCountMax=3 -o ExitOnForwardFailure=yes`.
- PIDs plus command names are recorded in SQLite. On startup, orphans are killed only if PID **and** command name match. On macOS this is the only protection after a crash.
- On quit: graceful terminate, wait 3 s, force kill.
- Sleep/wake and network changes: shells forward OS events (`NSWorkspace.didWakeNotification` + `NWPathMonitor`; `PowerModeChanged` + `NetworkInformation.NetworkStatusChanged`) to `core.on_network_change()`.

### 4.8. Storage

- `ferry.db` in the data dir. macOS: file `0600`, directory `0700`. Windows: per-user `%LOCALAPPDATA%` ACL.
- WAL mode, numbered migrations via `PRAGMA user_version`.
- Tables: `hosts_cache`, `scan_status`, `favorites`, `groups`, `group_members`, `manual_hosts`, `tunnel_presets`, `tunnel_pids`, `history`, `settings`.
- Never stores credentials, tokens, or private keys.

### 4.9. FFI surface

```rust
#[uniffi::export(async_runtime = "tokio")]
impl FerryCore {
    #[uniffi::constructor]
    pub fn new(listener: Arc<dyn EventListener>) -> Result<Arc<Self>, CoreError>;

    pub fn profiles(&self) -> Vec<AwsProfile>;
    pub async fn refresh(&self, scope: RefreshScope) -> Result<ScanSummary, CoreError>;
    pub fn search(&self, query: String, filter: HostFilter, limit: u32) -> Vec<HostSummary>;
    pub fn host_detail(&self, id: String) -> Option<HostDetail>;

    pub async fn connect(&self, id: String, method: Option<ConnectMethod>) -> Result<(), CoreError>;
    pub fn connect_command(&self, id: String, method: Option<ConnectMethod>) -> String;

    pub fn tunnels(&self) -> Vec<TunnelView>;
    pub fn save_tunnel(&self, preset: TunnelPreset) -> Result<(), CoreError>;
    pub async fn start_tunnel(&self, id: String) -> Result<(), CoreError>;
    pub async fn stop_tunnel(&self, id: String) -> Result<(), CoreError>;

    pub async fn sso_login(&self, profile: String) -> Result<(), CoreError>;
    pub async fn ec2_power(&self, id: String, action: PowerAction) -> Result<(), CoreError>;
    pub fn on_network_change(&self);
    pub async fn shutdown(&self);
}

#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, event: CoreEvent); // ScanProgress, HostsChanged, TunnelChanged, SsoExpiring, Error
}
```

- `CoreError` is a typed enum (`SsoExpired { profile }`, `PortInUse { port, by }`, `PluginMissing`, `Aws { code, message }` …). The core returns kinds and parameters; each shell owns its English copy.
- Keep the surface flat: plain records and enums. This matters most for the C# generator.
- Callbacks arrive on Rust threads. Swift hops to `@MainActor`; C# dispatches with `DispatcherQueue.TryEnqueue`.

**C# bindings risk:** `uniffi-bindgen-cs` (NordSecurity) trails upstream `uniffi`. Pin `uniffi` to its supported version. If async or callbacks fail in C#, fall back to a synchronous FFI plus a Rust-side event queue that C# polls, or a C ABI via `csbindgen`. Validated in M0 before any Windows UI work.

---

## 5. UI shells

### 5.1. Shared screens

1. **Tray / menu bar panel** (v0.1): search box, recent hosts, SSO warnings, quick actions; active tunnels with toggles from v0.2.
2. **Quick Search** (v0.2): global hotkey, floating panel, keyboard-only.
3. **Main window** (v0.2): sidebar (All, Favorites, Recent, Groups, Sources) → host table → detail pane.
4. **Tunnels** (v0.2): presets with live state, uptime, toggles; create/edit form with port-conflict checks.
5. **Settings** (v0.1 minimal, grows later): General, AWS, SSH, Terminal, Advanced.

| Action | macOS | Windows |
|---|---|---|
| Quick Search (global) | `⌥Space` | `Ctrl+Alt+Space` |
| Connect (default method) | `↩` | `Enter` |
| Connect with… | `⌘↩` | `Ctrl+Enter` |
| Copy command | `⌘C` | `Ctrl+C` |
| Details | `⌘I` | `Ctrl+I` |
| Refresh | `⌘R` | `F5` / `Ctrl+R` |
| Settings | `⌘,` | `Ctrl+,` |

### 5.2. macOS shell (SwiftUI + Liquid Glass)

- Glass for the control layer (search field, toolbars, floating buttons, panel). Content (host list, details) stays on standard backgrounds.
- System toolbars, sidebars, sheets, menus get glass automatically. Don't redraw them.
- `GlassEffectContainer` for grouped glass; `.glassEffect(.regular.interactive())` for custom buttons; light `.tint` for state.
- All glass usage goes through `DesignSystem/` modifiers.
- Test with Reduce Transparency and Increase Contrast.
- Tray: `MenuBarExtra` `.window` style; icon reflects state. Quick Search: `NSPanel` (`.nonactivatingPanel`). Main window: `NavigationSplitView` + `Table` + `.inspector`.
- Hotkey: `KeyboardShortcuts` (sindresorhus). Launch at login: `SMAppService.mainApp`. Notifications: `UserNotifications`.
- Swift 6 strict concurrency, `@Observable` models, a `CoreBridge` actor wrapping the Rust core.

### 5.3. Windows shell (WinUI 3 + Mica/Acrylic)

- `MicaBackdrop` for the main window. `DesktopAcrylicBackdrop` for Quick Search and the tray flyout.
- `ExtendsContentIntoTitleBar = true` with a custom drag region.
- Use WinUI controls as-is (`NavigationView`, `ItemsView`, `InfoBar`, `ToggleSwitch`, `ContentDialog`).
- Tray: `H.NotifyIcon.WinUI`. Hotkey: `RegisterHotKey` via CsWin32. Launch at login: `HKCU\...\Run` (Velopack install, unpackaged). Notifications: `AppNotificationManager`.
- MVVM with `CommunityToolkit.Mvvm`. A `CoreBridge` service wraps the bindings.

---

## 6. Icons

### 6.1. App icon

- Concept: the letter F standing on a wave, teal `#2EC4B6` tile, white F, navy `#0E4D7A` wave. Files and colors: `design/app-icon/README.md`. No AWS logos (trademark).
- Master vector in `design/app-icon/`, 1024×1024 grid, plus a 16 px-safe variant.
- macOS: layered `.icon` from Icon Composer. Windows: `.ico` (16–256) and tray light/dark variants at 16/20/24/32 px.
- Menu bar / tray glyph: monochrome template with idle / tunnels active / error variants.

### 6.2. Semantic icon map

See [`design/icon-map.md`](../design/icon-map.md). The core defines `IconKey`; each shell maps it to SF Symbols or Fluent icons. Status is never shown by color alone. Every icon-only button has an accessibility label and tooltip.

---

## 7. English UI and copy

- Externalize all strings from day one: `Localizable.xcstrings`, `Strings/en-US/Resources.resw`, `messages.rs` for CLI output.
- macOS menus and buttons: Title Case. Windows: sentence case.
- Short, action-first copy that names the fix: "SSO session for **prod** expired. Sign in again?"
- Terms: Host, Source, Profile, Region, Tunnel, Preset, Connect, Sign in, Quick Search.

---

## 8. Security

### 8.1. Credentials

- Ferry never stores AWS keys, SSO tokens, or SSH private keys. It reuses `~/.aws`, the SSO cache, and ssh-agent.
- **Known exposure:** the `StartSession` response (including `TokenValue`) is passed as an argument to `session-manager-plugin`, as AWS CLI does. Other processes of the same user, and on some systems other users, can read it via `ps` for the session's lifetime. The token is single-use and short-lived. Accepted risk; revisit if the plugin gains stdin or env input.
- Tokens never appear in terminal command lines; terminals only get `ferry connect <id>`.
- If a secret must ever be stored, use `keyring`. Never SQLite.

### 8.2. Process execution

- Always `Command::new(abs_path).args([...])`. Never `sh -c`, `cmd /c`, or PowerShell `-Command` with user input.
- Validate everything that reaches a command line (`ferry-core/src/validate.rs`):
  - Instance ID: `^i-[0-9a-f]{8,17}$`
  - Region: `^[a-z]{2}(-[a-z]+)+-\d$`
  - SSH alias: in the parsed set; no control characters; not starting with `-`.
  - Port: 1–65535.
- Resolve `ssh` and `session-manager-plugin` to absolute paths. On Windows, never search the current directory.
- AppleScript and `wt.exe` arguments are escaped and limited to `ferry connect <validated-id>`.

### 8.3. Network

- Tunnels always bind `127.0.0.1`. No `0.0.0.0` option.
- AWS SDK default TLS. No option to disable certificate validation.

### 8.4. Destructive actions

- EC2 start/stop/reboot always confirm with host name, account, and region. Production-tagged hosts require typing the name.
- "Read-only mode" hides power actions.

### 8.5. Logging

- Redaction layer in `tracing`: never log `TokenValue`, `SessionToken`, full `AccessKeyId`, or `StartSession` payloads.
- macOS: `os_log` subsystem `io.github.tranvix0910.ferry`. Windows: rolling files in `%LOCALAPPDATA%\Ferry\logs`, 7-day retention.

### 8.6. Code signing and supply chain

- macOS: Hardened Runtime, no App Sandbox (needs `~/.aws`, `~/.ssh`, `ssh`). Developer ID + notarization for releases.
- Windows: sign `Ferry.exe`, `ferry.exe`, `ferry_ffi.dll`, and the installer (Azure Trusted Signing or OV certificate).
- `#![forbid(unsafe_code)]` in `ferry-core` and `ferry-cli`. `unsafe` only in `ferry-platform` (each block commented) and generated `ferry-ffi` code.
- `cargo-deny` in CI; `Cargo.lock` committed; NuGet lock files.

### 8.7. Minimum IAM policy

```json
{
  "Version": "2012-10-17",
  "Statement": [
    { "Sid": "Discover", "Effect": "Allow",
      "Action": ["ec2:DescribeInstances", "ec2:DescribeRegions",
                 "ssm:DescribeInstanceInformation", "sts:GetCallerIdentity"],
      "Resource": "*" },
    { "Sid": "Session", "Effect": "Allow",
      "Action": ["ssm:StartSession"],
      "Resource": ["arn:aws:ec2:*:*:instance/*",
                   "arn:aws:ssm:*:*:document/SSM-SessionManagerRunShell",
                   "arn:aws:ssm:*:*:document/AWS-StartSSHSession",
                   "arn:aws:ssm:*:*:document/AWS-StartPortForwardingSession",
                   "arn:aws:ssm:*:*:document/AWS-StartPortForwardingSessionToRemoteHost"] },
    { "Sid": "OwnSessions", "Effect": "Allow",
      "Action": ["ssm:TerminateSession", "ssm:ResumeSession"],
      "Resource": "arn:aws:ssm:*:*:session/*" }
  ]
}
```

Tighten `TerminateSession` by session ID prefix once a real session ID shows the role session name format. Add `ec2:Start/Stop/RebootInstances` (scoped by tag) for power actions.

---

## 9. Testing and CI

| Layer | How |
|---|---|
| Config parsing | Fixture `config` / `ssh_config`: SSO legacy and new, `Include`, `Match`, broken profiles, Windows paths with spaces |
| Validation | Unit tests for every validator, including injection attempts (`-oProxyCommand=…`, newlines) |
| AWS | `aws-smithy-mocks`: pagination, throttling, expired tokens, disabled regions |
| Tunnel supervisor | Fake child processes that die randomly: backoff, orphan cleanup, clean shutdown |
| Platform layer | Same suite on macOS and Windows runners |
| Search | `criterion` benchmarks at 5k and 20k hosts |
| FFI | Swift Testing on macOS; xUnit on Windows, both calling real bindings |
| UI | A few XCUITest and WinAppDriver flows |
| Manual, per release | Sleep/wake, Wi-Fi change, VPN on/off, SSO expiring mid-session, quit with tunnels running, high-DPI multi-monitor, Reduce Transparency |

**CI (GitHub Actions)**

- Rust job on `macos-latest` and `windows-latest`: `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`.
- `cargo deny check` on Linux.
- macOS app job: build xcframework, `xcodebuild test` (from M0).
- Windows app job: build `ferry_ffi.dll`, generate C# bindings, `dotnet build`, `dotnet test` (from M0).
- Fail if generated bindings differ from committed ones.

---

## 10. Build and release

- **macOS:** `scripts/build-apple.sh` builds both arches → `lipo` → Swift bindings → xcframework → copies `ferry` into `Ferry.app/Contents/Helpers/`. Settings offers "Install Command-Line Tool". Distributed as `.dmg` with Sparkle 2.
- **Windows:** `scripts/build-windows.ps1` builds x64 + ARM64 → `ferry_ffi.dll` + `ferry.exe` → C# bindings. Distributed with **Velopack** (installer + delta updates). `winget` manifest once public.

```toml
[profile.release]
lto = "thin"
codegen-units = 1
strip = true
panic = "unwind"   # UniFFI catches panics at the FFI boundary
opt-level = 3
```

---

## 11. Roadmap

Estimates assume ~8–10 hours per week and are deliberately padded; revision 1 was too optimistic.

### M0: Foundations (3 weeks)

- Workspace, `Platform` trait with macOS and Windows stubs, validators, CI.
- UniFFI `hello()` callable from Swift **and** C#, including one async function and one callback.
- Empty `MenuBarExtra` with a glass panel; empty WinUI window with Mica and a tray icon.
- App icon draft, `icon-map.md`.
- **Done when:** both apps build from a clean clone and call into Rust; the C# binding decision is made.

### M1 (v0.1, macOS): Find and connect (6–8 weeks)

- Core: AWS profiles, `GetCallerIdentity`, EC2 + SSM scan, SQLite cache, `ssh -G` resolution, fuzzy search, `ferry connect` (SSM shell + SSH), SSO via AWS CLI.
- macOS UI: tray panel with search and recent hosts, minimal Settings, Terminal.app launch.
- **Done when:** from clicking the menu bar icon to a shell on any EC2 instance takes < 5 seconds and 3 actions.

### M2 (v0.1, Windows) (4–5 weeks)

- `ferry-platform` Windows implementation: paths, binary discovery, Job Objects, port owner, Windows Terminal launch.
- Windows UI: tray flyout matching M1.
- **Done when:** M1's criteria pass on Windows 11 x64 and ARM64.

### M3 (v0.2): Tunnels, Quick Search, main window (8–10 weeks)

- Core: tunnel supervisor (SSM to instance, SSM to remote host, SSH `-L`), presets, reconnect, orphan cleanup, port conflicts, `on_network_change`.
- Both UIs: Tunnels screen, tray toggles, Quick Search with global hotkey, main window, notifications. Ghostty and iTerm2 on macOS.
- **Done when:** an RDS tunnel survives sleep/wake and a Wi-Fi change on both platforms without user action.

### M4 (v0.3): Daily-driver polish (6–8 weeks)

- `ferry proxy-ssm`, favorites, groups, history, manual hosts.
- Native SSO device flow, expiry warnings.
- EC2 power actions with confirmation, read-only mode.
- Open in AWS Console, config export/import.
- Final icon, accessibility pass.
- Signed releases with auto-update on both platforms.
- **Done when:** you no longer open the AWS Console to find and reach a server, on either OS.

### M5 (v0.4, optional): Extensions

- Embedded terminal (SwiftTerm; ConPTY view on Windows), RDS and EKS sources, shared port/process crate with Vixist.

**Total to v0.3 on both platforms:** about 27–34 weeks part-time.

---

## 12. Risks

| Risk | Mitigation |
|---|---|
| `uniffi-bindgen-cs` lags or breaks with async/callbacks | Validate in M0; pin versions; sync FFI + polled queue, or `csbindgen` |
| Two UIs drift apart | Behavior lives in the core; shared screen spec and icon map; same UI test flows |
| Two UIs exceed the time budget | macOS ships each milestone first; Windows follows. Tauri + `window-vibrancy` remains a fallback for Windows |
| `session-manager-plugin` argument changes | One module owns the invocation; test against current AWS CLI behavior |
| Many accounts → slow scans or throttling | Semaphore, SDK retry, cache-first, user-selected regions |
| Large SSH configs → slow `ssh -G` | Parallel, cached by mtime, lazy resolution |
| GUI environment differs from terminal (`PATH`, `AWS_PROFILE`) | Absolute binary paths; overridable in Settings |
| Orphaned processes after a crash (macOS) | PID + command-name cleanup on startup |
| SmartScreen warnings | Sign all binaries with a consistent identity |

---

## 13. Decisions

| # | Decision | Status |
|---|---|---|
| 1 | Separate app from Vixist; possible shared crate later | Decided |
| 2 | Windows packaging: Velopack | Decided (implemented in v0.3, untested on Windows) |
| 3 | Windows 11 22H2+ only | Decided |
| 4 | First terminals: Terminal.app (macOS), Windows Terminal (Windows) | Decided (shipped in v0.1) |
| 5 | Name Ferry, ID `io.github.tranvix0910.ferry`, license MIT, repo public | Decided |
| 6 | Icon: F on a wave. Brand colors teal `#2EC4B6`, navy `#0E4D7A` | Decided (PNG icons shipped in v0.3; Liquid Glass `.icon` pending) |
| 7 | C# binding strategy: `uniffi-bindgen-cs` v0.12.1+v0.32.2 with `uniffi` pinned to `=0.32.2`. Sync calls, async (`Task`), callback interfaces and typed errors all pass in `tests/ffi-csharp`, so no sync + polled-queue or `csbindgen` fallback | Decided (M0) |
