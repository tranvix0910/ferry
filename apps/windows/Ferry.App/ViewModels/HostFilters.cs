using System.Net;
using System.Net.Sockets;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

internal enum SourceKind { All, Recent, Aws, Ssh, Manual }

/// One main window sidebar entry. Key stays the same across reloads, so the selection survives a refresh.
internal sealed record SidebarSource(string Key, SourceKind Kind, string? Profile, int Count);

/// Main window sidebar, list filter and column values. No WinUI types: the test project links this file.
internal static class HostFilters
{
    public const string AllKey = "all", RecentKey = "recent", SshKey = "ssh", ManualKey = "manual";

    public static string AwsKey(string? profile) => $"aws:{profile}";

    /// All hosts, Recent, then one entry per AWS profile (by name), SSH config and manual hosts when there are any.
    public static List<SidebarSource> Sidebar(IReadOnlyList<HostSummary> all, int recentCount)
    {
        var list = new List<SidebarSource>
        {
            new(AllKey, SourceKind.All, null, all.Count),
            new(RecentKey, SourceKind.Recent, null, recentCount),
        };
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
    public static List<HostSummary> Apply(string key, IReadOnlyList<HostSummary> hits, IReadOnlyList<HostSummary> recent, bool ranked)
    {
        if (key == RecentKey)
        {
            if (!ranked) return [.. recent];
            var ids = hits.Select(h => h.Id).ToHashSet();
            return [.. recent.Where(h => ids.Contains(h.Id))];
        }
        var rows = hits.Where(h => Matches(key, h));
        return [.. ranked ? rows : rows.OrderBy(h => h.Name, StringComparer.OrdinalIgnoreCase)];
    }

    private static bool Matches(string key, HostSummary h) => key switch
    {
        AllKey => true,
        SshKey => h.Kind == HostKind.Ssh,
        ManualKey => h.Kind == HostKind.Manual,
        _ => h.Kind == HostKind.Ec2 && key == AwsKey(h.Profile),
    };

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
