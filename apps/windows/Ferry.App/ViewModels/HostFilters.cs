using System.Net;
using System.Net.Sockets;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

internal enum SourceKind { All, Favorites, Recent, Group, Aws, Ssh, Manual }

/// One main window sidebar entry. Key stays the same across reloads, so the selection survives a refresh.
/// Name is the AWS profile or the group name.
internal sealed record SidebarSource(string Key, SourceKind Kind, string? Name, int Count);

/// Main window sidebar, list filter and column values. No WinUI types: the test project links this file.
internal static class HostFilters
{
    public const string AllKey = "all", FavoritesKey = "favorites", RecentKey = "recent", SshKey = "ssh", ManualKey = "manual";
    private const string GroupPrefix = "group:";

    public static string AwsKey(string? profile) => $"aws:{profile}";
    public static string GroupKey(string groupId) => GroupPrefix + groupId;
    /// Group id of a sidebar key, or null when the key is not a group.
    public static string? GroupId(string key) => key.StartsWith(GroupPrefix, StringComparison.Ordinal) ? key[GroupPrefix.Length..] : null;

    /// All hosts, Favorites, Recent, one entry per group (by name), then one per AWS profile (by name), SSH config and
    /// manual hosts when there are any. Counts only hosts the cache knows.
    public static List<SidebarSource> Sidebar(IReadOnlyList<HostSummary> all, int recentCount,
        ISet<string>? favorites = null, IReadOnlyList<Group>? groups = null)
    {
        var known = all.Select(h => h.Id).ToHashSet();
        var list = new List<SidebarSource>
        {
            new(AllKey, SourceKind.All, null, all.Count),
            new(FavoritesKey, SourceKind.Favorites, null, favorites?.Count(known.Contains) ?? 0),
            new(RecentKey, SourceKind.Recent, null, recentCount),
        };
        list.AddRange((groups ?? []).OrderBy(g => g.Name, StringComparer.OrdinalIgnoreCase)
            .Select(g => new SidebarSource(GroupKey(g.Id), SourceKind.Group, g.Name, g.HostIds.Count(known.Contains))));
        list.AddRange(all.Where(h => h.Kind == HostKind.Ec2)
            .GroupBy(h => h.Profile ?? "")
            .OrderBy(g => g.Key, StringComparer.OrdinalIgnoreCase)
            .Select(g => new SidebarSource(AwsKey(g.Key), SourceKind.Aws, g.Key, g.Count())));
        var ssh = all.Count(h => h.Kind == HostKind.Ssh);
        if (ssh > 0) list.Add(new(SshKey, SourceKind.Ssh, null, ssh));
        var manual = all.Count(h => h.Kind == HostKind.Manual);
        if (manual > 0) list.Add(new(ManualKey, SourceKind.Manual, null, manual));
        return list;
    }

    /// Rows for the selected sidebar entry. `ranked` (a search is typed) keeps the search order; otherwise rows are
    /// alphabetical like a table. Recent always keeps newest first.
    public static List<HostSummary> Apply(string key, IReadOnlyList<HostSummary> hits, IReadOnlyList<HostSummary> recent, bool ranked,
        ISet<string>? favorites = null, IReadOnlyList<Group>? groups = null)
    {
        if (key == RecentKey)
        {
            if (!ranked) return [.. recent];
            var ids = hits.Select(h => h.Id).ToHashSet();
            return [.. recent.Where(h => ids.Contains(h.Id))];
        }
        var members = key == FavoritesKey ? favorites ?? new HashSet<string>()
            : GroupId(key) is { } gid ? groups?.FirstOrDefault(g => g.Id == gid)?.HostIds.ToHashSet() ?? [] : null;
        var rows = hits.Where(h => members?.Contains(h.Id) ?? Matches(key, h));
        return [.. ranked ? rows : rows.OrderBy(h => h.Name, StringComparer.OrdinalIgnoreCase)];
    }

    private static bool Matches(string key, HostSummary h) => key switch
    {
        AllKey => true,
        SshKey => h.Kind == HostKind.Ssh,
        ManualKey => h.Kind == HostKind.Manual,
        _ => h.Kind == HostKind.Ec2 && key == AwsKey(h.Profile),
    };

    /// Power actions offered for a host (issue #35): EC2 only, by state, none in read-only mode or while pending.
    public static PowerAction[] PowerActions(HostSummary h, bool readOnly) => readOnly || h.Kind != HostKind.Ec2 ? [] : h.State switch
    {
        HostState.Running => [PowerAction.Stop, PowerAction.Reboot],
        HostState.Stopped => [PowerAction.Start],
        _ => [],
    };

    /// The confirm button stays off until a production host's name is typed exactly (the core checks it again).
    public static bool CanConfirm(PowerPlan plan, string? typed) => !plan.RequiresTypedName || typed == plan.HostName;

    /// Methods offered by "Connect with…". SSH on an EC2 host works only when it matches an SSH config entry; the core says so if not.
    public static ConnectMethod[] Methods(HostKind kind) =>
        kind == HostKind.Ec2 ? [ConnectMethod.SshOverSsm, ConnectMethod.SsmShell, ConnectMethod.Ssh] : [ConnectMethod.Ssh];

    /// True when connecting would run SSH over SSM (asked for, or the host's default when `method` is null)
    /// and the user never saved SSH settings for the host: the shell asks for them first.
    public static bool NeedsSshSettings(ConnectMethod? method, ConnectMethod? defaultMethod, bool saved) =>
        (method ?? defaultMethod) == ConnectMethod.SshOverSsm && !saved;

    /// Only https links leave the app through the shell (console deep link, SSO verification page).
    public static bool IsHttps(string? url) =>
        Uri.TryCreate(url, UriKind.Absolute, out var u) && u.Scheme == Uri.UriSchemeHttps;

    /// EC2 ids end with the instance id (`aws:<account>:<region>:<instance>`); other hosts show their address.
    public static string InstanceOrHost(HostSummary h) =>
        h.Kind == HostKind.Ec2 ? h.Id[(h.Id.LastIndexOf(':') + 1)..] : h.Address ?? "";

    // shortcut: HostSummary carries one address (private IP first), so a host with only public addresses shows none;
    // read HostDetail.PrivateIp per row if that ever misleads.
    public static string PrivateIp(HostSummary h) =>
        IPAddress.TryParse(h.Address, out var ip) && IsPrivate(ip) ? h.Address! : "";

    private static bool IsPrivate(IPAddress ip)
    {
        if (ip.AddressFamily == AddressFamily.InterNetworkV6) return ip.IsIPv6UniqueLocal || IPAddress.IsLoopback(ip);
        var b = ip.GetAddressBytes();
        return b[0] == 10 || b[0] == 127 || (b[0] == 172 && b[1] is >= 16 and <= 31) || (b[0] == 192 && b[1] == 168)
            || (b[0] == 169 && b[1] == 254);
    }

    /// AWS context (or SSH alias) for the detail pane as (resource key, value), empty values left out.
    public static List<(string Label, string Value)> Context(HostDetail d) => NonEmpty(
        ("FieldAccount", d.AccountId), ("FieldProfile", d.Summary.Profile), ("FieldRegion", d.Summary.Region),
        ("FieldInstance", d.InstanceId), ("FieldVpc", d.VpcId), ("FieldSubnet", d.SubnetId), ("FieldAlias", d.Alias));

    public static List<(string Label, string Value)> Addresses(HostDetail d) => NonEmpty(
        ("FieldPrivateIp", d.PrivateIp), ("FieldPublicIp", d.PublicIp), ("FieldPublicDns", d.PublicDns),
        ("FieldHostname", d.Hostname), ("FieldUser", d.User), ("FieldPort", d.Port?.ToString()));

    private static List<(string Label, string Value)> NonEmpty(params (string Label, string? Value)[] fields) =>
        [.. fields.Where(f => !string.IsNullOrEmpty(f.Value)).Select(f => (f.Label, f.Value!))];
}
