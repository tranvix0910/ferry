# Icon map

Single source of truth for `ferry_core::icons::IconKey`. Names are a starting point; confirm each in the SF Symbols app and the Fluent icon catalog.

| Key | macOS (SF Symbols) | Windows (Fluent UI System Icons) |
|---|---|---|
| `Host` | `server.rack` | `Server` |
| `HostEc2` | `cloud` | `Cloud` |
| `HostSsh` | `terminal` | `WindowConsole` |
| `HostManual` | `desktopcomputer` | `Desktop` |
| `Terminal` | `apple.terminal` | `WindowConsole` |
| `Files` | `externaldrive` | `FolderOpen` |
| `Tunnel` | `point.3.connected.trianglepath.dotted` | `PlugConnected` |
| `TunnelUp` | `bolt.horizontal.circle.fill` | `PlugConnected` (accent) |
| `TunnelDown` | `bolt.horizontal.circle` | `PlugDisconnected` |
| `Favorite` | `star` / `star.fill` | `Star` / `StarFilled` |
| `Group` | `folder` | `Folder` |
| `Recent` | `clock.arrow.circlepath` | `History` |
| `Refresh` | `arrow.clockwise` | `ArrowClockwise` |
| `Settings` | `gearshape` | `Settings` |
| `Warning` | `exclamationmark.triangle` | `Warning` |
| `Error` | `xmark.octagon` | `ErrorCircle` |
| `Power` | `power` | `Power` |
| `Copy` | `doc.on.doc` | `Copy` |
| `Console` | `safari` | `Globe` |
| `Key` | `key` | `Key` |

Rules: filled = selected or active; one style per surface; never status by color alone; every icon-only button has an accessibility label and tooltip.
