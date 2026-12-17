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

## Notes

- NuGet lock files (`packages.lock.json`) are committed. After changing a package, run `dotnet restore apps/windows/Ferry.sln --force-evaluate` and commit the updated lock files.
- `Ferry.App.Tests` (xUnit, plain `net8.0`) covers the flyout grouping, keyboard selection and settings logic: `dotnet test apps/windows/Ferry.App.Tests`. It runs on any OS.
- `Ferry.Core` builds on macOS or Linux with any .NET 8+ SDK (`dotnet build apps/windows/Ferry.Core`). `Ferry.App` restores there but needs Windows to compile XAML.
- `.ico` is still missing (issue #7). Until it lands, the exe has no embedded icon, and the window and tray use the PNGs.
