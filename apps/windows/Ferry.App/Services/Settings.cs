using uniffi.ferry_ffi;

namespace Ferry.App.Services;

/// Keys for FerryCore.Setting/SetSetting, and the refresh scope they imply. No WinUI types: the tests link this file.
internal static class Settings
{
    /// Read by the core (ferry-ffi TERMINAL_SETTING): a TerminalKind name.
    public const string Terminal = "terminal";
    /// Terminal value the shell handles itself: sessions open as tabs in Ferry's terminal window, not through the core.
    /// The core doesn't know it and falls back to an installed terminal if it ever reads it.
    public const string BuiltinTerminal = "Builtin";
    /// Read by the core (ferry-core RESOLVE_ON_DEMAND_KEY): "true" runs `ssh -G` only when connecting.
    public const string SshResolveOnDemand = "ssh.resolve_on_demand";
    /// Read by the core (ferry-core READ_ONLY_SETTING): "true" refuses power actions; the shells hide them.
    public const string ReadOnly = "read_only";
    /// Read by the core (ferry-core EC2_METHOD_SETTING): default Connect for online EC2 hosts. Unset = SshOverSsm.
    public const string ConnectEc2 = "connect.ec2";
    public static readonly string[] Ec2Methods = ["SshOverSsm", "SsmShell"];
    /// The core treats anything but "SsmShell" as SSH over SSM.
    public static string Ec2Method(string? value) => value == "SsmShell" ? "SsmShell" : "SshOverSsm";
    // shortcut: shell-side keys, not yet read by the macOS shell; move them into the core when macOS gets Settings.
    /// Comma-separated AWS profile names left out of refresh. New profiles are included by default.
    public const string ExcludedProfiles = "aws.excluded_profiles";
    /// "false" skips the refresh when the flyout opens.
    public const string RefreshOnOpen = "windows.refresh_on_open";
    /// Quick Search shortcut as Hotkey.ToString(), e.g. "Ctrl+Alt+Space". Unset = Hotkey.Default.
    public const string QuickSearchHotkey = "windows.quick_search_hotkey";

    /// True when Connect should open an in-app terminal tab (FerryCore.ConnectArgv) instead of FerryCore.Connect.
    public static bool UsesBuiltinTerminal(string? terminal) => terminal == BuiltinTerminal;

    public static HashSet<string> ParseList(string? value) =>
        (value ?? "").Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries).ToHashSet();

    public static string JoinList(IEnumerable<string> names) => string.Join(',', names.Order(StringComparer.Ordinal));

    /// RefreshScope.Aws([]) scans every profile, so "nothing included" must become SSH only.
    public static RefreshScope Scope(IEnumerable<string> profiles, ISet<string> excluded)
    {
        if (excluded.Count == 0) return new RefreshScope.All();
        var included = profiles.Where(p => !excluded.Contains(p)).ToArray();
        return included.Length == 0 ? new RefreshScope.Ssh() : new RefreshScope.Aws(included);
    }
}
