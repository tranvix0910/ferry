# Windows shell

WinUI 3 app for Windows 11 22H2+ (Mica main window, Acrylic tray flyout). Design: docs/PLAN.md §5.3.

| Project | What |
|---|---|
| `Ferry.App` | WinUI 3, .NET 8, Windows App SDK 2.7 (self-contained), unpackaged, x64 + ARM64. Tray via `H.NotifyIcon.WinUI`, MVVM via `CommunityToolkit.Mvvm`, icons via `FluentIcons.WinUI` (Fluent UI System Icons). |
| `Ferry.Core` | `net8.0` class library: UniFFI C# bindings in `Generated/` plus `native/<rid>/ferry_ffi.dll`. |

Copy lives in `Ferry.App/Strings/en-US/Resources.resw` (sentence case). Icons map from `ferry_core::icons::IconKey` in `Ferry.App/DesignSystem/Icons.cs` (source: `design/icon-map.md`). Tray and window icons are linked from `design/app-icon/export/`.

## Build on Windows

Requirements:

- Windows 11 22H2 or later (x64 or ARM64).
- Visual Studio 2022 17.12+ with the **.NET desktop development** and **Windows application development** workloads, plus **MSVC v143 build tools** for x64/x86 and ARM64. Or Build Tools for Visual Studio with the same components.
- .NET 8 SDK (`winget install Microsoft.DotNet.SDK.8`).
- Rust via rustup (`winget install Rustlang.Rustup`). The toolchain comes from `rust-toolchain.toml`.
- uniffi-bindgen-cs, pinned to the uniffi version in `crates/ferry-ffi/Cargo.toml`:

  ```powershell
  cargo install uniffi-bindgen-cs --git https://github.com/NordSecurity/uniffi-bindgen-cs --tag v0.12.1+v0.32.2
  ```

Build from the repo root:

```powershell
# Rust core (x64 + ARM64), C# bindings, ferry_ffi.dll copies. Ferry.Core also runs this as a pre-build step.
powershell -ExecutionPolicy Bypass -File scripts/build-windows.ps1

dotnet build apps/windows/Ferry.sln -c Debug -p:Platform=x64
dotnet build apps/windows/Ferry.sln -c Debug -p:Platform=ARM64

# Run
apps/windows/Ferry.App/bin/x64/Debug/net8.0-windows10.0.22621.0/win-x64/Ferry.exe
```

Pass `-p:SkipRustBuild=true` to skip the Rust pre-build when only C# or XAML changed. In Visual Studio, open `Ferry.sln`, pick `x64` or `ARM64`, and set `Ferry.App` as the startup project.

Done for M0 (#5): the main window shows "Hello, Windows!" from Rust `FerryCore.hello`, and the tray icon opens the flyout.

v0.1 (#22, #23): the tray flyout searches hosts (Recent, then EC2 / SSH config groups), shows the SSM status, and connects with Enter (Ctrl+Enter: connect with, Ctrl+C: copy command, Esc: hide). An InfoBar offers "Sign in" when an SSO session expires. Settings (tray menu or the flyout's gear) has General (launch at login via `HKCU\...\Run`, refresh on open), AWS (profiles to scan), SSH (terminal, resolve on demand) and Advanced.

v0.2 (#28, #29): Quick Search opens with Ctrl+Alt+Space from any app (`RegisterHotKey` via CsWin32; rebind under Settings > General) as a centered acrylic window with the flyout's search, and the same keys. The main window (Mica) has a sidebar (All hosts, Recent, Sources per AWS profile and SSH config, with counts), a host table (Name, Kind, Instance / host, Private IP, Region, State, SSM) and a detail pane (source, addresses, tags; Connect, Connect with, Copy command). Keys: Enter, Ctrl+Enter, Ctrl+C, Ctrl+I (details), F5 / Ctrl+R (refresh), Ctrl+F (search), Ctrl+, (settings).

v0.2 (#27, #31): the Tunnels page lists presets with status (icon plus text, uptime) and a toggle each; "New tunnel" and the edit button open a ContentDialog form with a live port check (InfoBar names the process holding the port); delete asks first. The tray flyout shows an Active tunnels section with toggles, and the tray icon switches to the `-active` / `-error` variants for the current taskbar theme. Toasts (AppNotificationManager) report a tunnel that failed or reconnected after retrying (button: Open tunnels) and an SSO session about to expire (button: Sign in). Resume (`PowerManager.SystemSuspendStatusChanged`) and `NetworkInformation.NetworkStatusChanged` call `FerryCore.on_network_change` so tunnels reconnect right away.

v0.3 (#33-#37): favorites (star in the detail pane or Ctrl+D anywhere; starred hosts rank first and get a Favorites sidebar entry and flyout section) and groups (More actions > Add to group, sidebar entries with rename/delete on right-click or Shift+F10). Ctrl+N or the toolbar button adds a manual SSH host (ContentDialog; edit/delete under More actions). More actions (Shift+F10, Menu key) also has Start/Stop/Reboot, which open a confirmation dialog showing name, account, region and instance. Cancel is the default button, and production-tagged hosts need the name typed. These actions are hidden in read-only mode (Settings > AWS). The same menu has Open in AWS console. SSO sign-in uses the native device flow, and a dialog shows the code with Copy and Open browser. Settings > Advanced exports/imports the configuration as JSON (FileSavePicker/FileOpenPicker, merge or replace). The tray and window use the `.ico` set.

EC2 connect: online EC2 hosts connect with SSH over SSM by default (`connect.ec2`, Settings > General > "Connect to EC2 with": SSH over SSM or SSM Shell); Connect with lists SSH over SSM, SSM Shell, then SSH. The first SSH-over-SSM connect to a host opens "SSH Settings…" (user; ssh defaults, key file or password, which ssh asks for in the terminal and Ferry never stores), saved through `FerryCore.set_ssh_settings`; the dialog is also in the host menu and Connect with. Port detection is macOS-only (Win32-OpenSSH has no ControlMaster).

Built-in terminal: Settings > SSH > Terminal has "Built-in (Ferry terminal)". With it, Connect (main window, tray flyout, Quick Search) opens a tab in Ferry's terminal window (`TerminalWindow.cs`, also in the tray menu) running the argv from `FerryCore.connect_argv`, instead of calling `connect`. "+" opens a shell tab (`pwsh.exe` from PATH, else Windows PowerShell). Each tab is xterm.js in a WebView2 on a ConPTY pseudo console (`Services/PseudoConsole.cs`); closing the tab ends its processes. The toolbar's AWS profile picker types `profile_switch_command` into the active shell tab (not connect tabs), and new shell tabs start with `AWS_PROFILE` set to the last pick. "New profile…" (SSO or access key) and "Delete profile…" edit `~/.aws/config` and `~/.aws/credentials` through the core, which backs both up first; Settings > AWS has the same actions on its profile list. xterm.js 5.5.0 and addon-fit 0.10.0 (MIT) are vendored in `Ferry.App/Assets/Terminal` from the npm tarballs and served through `SetVirtualHostNameToFolderMapping`; nothing loads from the network.

## Notes

- NuGet lock files (`packages.lock.json`) are committed. After changing a package, run `dotnet restore apps/windows/Ferry.sln --force-evaluate` and commit the updated lock files.
- `Ferry.App.Tests` (xUnit, plain `net8.0`) covers the flyout grouping, keyboard selection, settings, hotkey parsing, main window filter logic, tunnel status/tray/notification rules, the tunnel editor and the built-in terminal (routing, shell choice, command line and env, profile picker, new-profile form): `dotnet test apps/windows/Ferry.App.Tests`. It runs on any OS.
- `Ferry.Core` builds on macOS or Linux with any .NET 8+ SDK (`dotnet build apps/windows/Ferry.Core`). `Ferry.App` restores there but needs Windows to compile XAML.
- Icons: `Ferry.App/Assets/ferry.ico` (16-256 px) is the exe and window icon; `tray-{light,dark}-theme{,-active,-error}.ico` (16-32 px) are the tray icons. They are PNG-framed ICOs built from `design/app-icon/export` (`magick ferry-{16,20,24,32,40,48,64,256}.png ferry.ico`, or any ICO packer). Rebuild them when the exports change.
