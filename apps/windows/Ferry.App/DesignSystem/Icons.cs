using FluentIcons.Common;

namespace Ferry.App.DesignSystem;

/// Mirror of ferry_core::icons::IconKey. Keep in sync with design/icon-map.md.
// shortcut: hand-copied until IconKey is exported over the FFI; switch to the generated enum then.
internal enum IconKey
{
    Host, HostEc2, HostSsh, HostManual, Terminal, Tunnel, TunnelUp, TunnelDown, Favorite, Group,
    Recent, Refresh, Settings, Warning, Error, Power, Copy, Console, Key,
}

/// Fluent UI System Icons (FluentIcons.WinUI) per IconKey. Filled = selected or active (icon-map rules).
internal static class Icons
{
    public static Icon For(IconKey key) => key switch
    {
        IconKey.Host => Icon.Server,
        IconKey.HostEc2 => Icon.Cloud,
        IconKey.HostSsh or IconKey.Terminal => Icon.WindowConsole,
        IconKey.HostManual => Icon.Desktop,
        IconKey.Tunnel or IconKey.TunnelUp => Icon.PlugConnected,
        IconKey.TunnelDown => Icon.PlugDisconnected,
        IconKey.Favorite => Icon.Star,
        IconKey.Group => Icon.Folder,
        IconKey.Recent => Icon.History,
        IconKey.Refresh => Icon.ArrowClockwise,
        IconKey.Settings => Icon.Settings,
        IconKey.Warning => Icon.Warning,
        IconKey.Error => Icon.ErrorCircle,
        IconKey.Power => Icon.Power,
        IconKey.Copy => Icon.Copy,
        IconKey.Console => Icon.Globe,
        IconKey.Key => Icon.Key,
        _ => throw new ArgumentOutOfRangeException(nameof(key), key, null),
    };

    public static IconVariant Variant(bool active) => active ? IconVariant.Filled : IconVariant.Regular;
}
