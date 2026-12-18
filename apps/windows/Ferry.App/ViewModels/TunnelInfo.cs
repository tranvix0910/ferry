using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// Tray glyph state: idle, at least one tunnel running, or a tunnel failed.
internal enum TrayState { Idle, Active, Error }

/// Which notification a tunnel status change should raise (issue #31).
internal enum TunnelNotice { None, Failed, Reconnected }

/// Tunnel status, tray state and preset form logic. No WinUI types: the test project links this file.
internal static class TunnelInfo
{
    /// Resources.resw key for the status label.
    public static string StatusKey(TunnelStatus s) => s switch
    {
        TunnelStatus.Starting => "TunnelStarting",
        TunnelStatus.Up => "TunnelUp",
        TunnelStatus.Reconnecting => "TunnelReconnecting",
        TunnelStatus.Failed { Kind: "PortInUse" } => "TunnelPortInUse",
        TunnelStatus.Failed { Kind: "SsoExpired" } => "TunnelSsoExpired",
        TunnelStatus.Failed => "TunnelFailed",
        _ => "TunnelStopped",
    };

    /// The toggle is on while the core is trying to keep the tunnel up.
    public static bool IsOn(TunnelStatus s) => s is TunnelStatus.Starting or TunnelStatus.Up or TunnelStatus.Reconnecting;

    /// Shown in the tray flyout's Active tunnels section: running, retrying or failed (so the failure is visible).
    public static bool IsActive(TunnelStatus s) => s is not TunnelStatus.Stopped;

    public static TrayState Tray(IEnumerable<TunnelStatus> all)
    {
        var state = TrayState.Idle;
        foreach (var s in all)
        {
            if (s is TunnelStatus.Failed) return TrayState.Error;
            if (IsOn(s)) state = TrayState.Active;
        }
        return state;
    }

    /// Icon file under Assets (built from design/app-icon/export tray PNGs). `lightTaskbar` = the taskbar uses the light theme.
    public static string TrayIconFile(bool lightTaskbar, TrayState state) =>
        $"tray-{(lightTaskbar ? "light" : "dark")}-theme{state switch
        {
            TrayState.Active => "-active",
            TrayState.Error => "-error",
            _ => "",
        }}.ico";

    /// One notification per failure, and one when a tunnel comes back after retrying. `previous` is null for an unknown tunnel.
    public static TunnelNotice Notice(TunnelStatus? previous, TunnelStatus next) => (previous, next) switch
    {
        (TunnelStatus.Failed, TunnelStatus.Failed) => TunnelNotice.None,
        // The user's own stop or a bad port right at start is shown inline; only failures of a running tunnel notify.
        (TunnelStatus.Starting or TunnelStatus.Up or TunnelStatus.Reconnecting, TunnelStatus.Failed) => TunnelNotice.Failed,
        (TunnelStatus.Reconnecting, TunnelStatus.Up) => TunnelNotice.Reconnected,
        _ => TunnelNotice.None,
    };

    /// "45s", "12m", "3h 5m", "2d 4h".
    public static string Uptime(long sinceUnix, long nowUnix)
    {
        var t = TimeSpan.FromSeconds(Math.Max(0, nowUnix - sinceUnix));
        if (t.TotalMinutes < 1) return $"{t.Seconds}s";
        if (t.TotalHours < 1) return $"{t.Minutes}m";
        if (t.TotalDays < 1) return $"{(int)t.TotalHours}h {t.Minutes}m";
        return $"{(int)t.TotalDays}d {t.Hours}h";
    }

    /// "127.0.0.1:5432 → db.internal:5432". No remote host = the via host itself.
    public static string Route(TunnelPreset p) =>
        $"127.0.0.1:{p.LocalPort} → {p.RemoteHost ?? "localhost"}:{p.RemotePort}";

    /// 1–65535, digits only.
    public static ushort? ParsePort(string? text) =>
        ushort.TryParse(text?.Trim(), System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out var p) && p > 0
            ? p : null;

    /// SSM needs an EC2 host; SSH works for every host (EC2 only when it matches an SSH config entry).
    public static TunnelMethod[] Methods(string viaHostId) =>
        viaHostId.StartsWith("aws:", StringComparison.Ordinal) ? [TunnelMethod.Ssm, TunnelMethod.Ssh] : [TunnelMethod.Ssh];

    /// Builds the preset from the form, or returns the resw key of the first problem. The core validates again on save.
    public static (TunnelPreset? Preset, string? ErrorKey) Build(string id, string name, string? viaHostId, TunnelMethod method,
        string localPort, string remoteHost, string remotePort, bool autoReconnect, bool startOnLaunch)
    {
        if (string.IsNullOrWhiteSpace(name)) return (null, "TunnelNameRequired");
        if (string.IsNullOrEmpty(viaHostId)) return (null, "TunnelHostRequired");
        if (!Methods(viaHostId).Contains(method)) return (null, "TunnelMethodInvalid");
        if (ParsePort(localPort) is not { } local) return (null, "TunnelLocalPortInvalid");
        if (ParsePort(remotePort) is not { } remote) return (null, "TunnelRemotePortInvalid");
        var host = remoteHost.Trim();
        return (new TunnelPreset(id, name.Trim(), viaHostId, method, local, host.Length == 0 ? null : host, remote,
            autoReconnect, startOnLaunch), null);
    }
}
