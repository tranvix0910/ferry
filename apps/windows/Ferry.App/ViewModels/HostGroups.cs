using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

internal enum HostGroupKind { Favorites, Recent, Group, Ec2, Ssh, Manual }

/// Splits the flyout list into Recent plus one group per source. No WinUI types: the test project links this file.
internal static class HostGroups
{
    /// Favorites among the hits first, then Recent, then user groups (by name), then source groups in order of their
    /// best hit, so the top result stays on top. A host is shown once, in the first section it belongs to.
    /// Name is the user group's name, null for the other kinds.
    public static List<(HostGroupKind Kind, string? Name, List<HostSummary> Hosts)> Build(
        IReadOnlyList<HostSummary> recent, IReadOnlyList<HostSummary> hosts,
        ISet<string>? favorites = null, IReadOnlyList<Group>? userGroups = null)
    {
        var groups = new List<(HostGroupKind Kind, string? Name, List<HostSummary> Hosts)>();
        var seen = new HashSet<string>();
        void Section(HostGroupKind kind, string? name, IEnumerable<HostSummary> members)
        {
            var list = members.Where(h => seen.Add(h.Id)).ToList();
            if (list.Count > 0) groups.Add((kind, name, list));
        }
        Section(HostGroupKind.Favorites, null, hosts.Where(h => favorites?.Contains(h.Id) == true));
        Section(HostGroupKind.Recent, null, recent);
        foreach (var g in (userGroups ?? []).OrderBy(g => g.Name, StringComparer.OrdinalIgnoreCase))
        {
            var ids = g.HostIds.ToHashSet();
            Section(HostGroupKind.Group, g.Name, hosts.Where(h => ids.Contains(h.Id)));
        }
        foreach (var h in hosts)
        {
            if (!seen.Add(h.Id)) continue;
            var kind = h.Kind switch
            {
                HostKind.Ec2 => HostGroupKind.Ec2,
                HostKind.Ssh => HostGroupKind.Ssh,
                _ => HostGroupKind.Manual,
            };
            var i = groups.FindIndex(g => g.Kind == kind);
            if (i < 0) groups.Add((kind, null, [h]));
            else groups[i].Hosts.Add(h);
        }
        return groups;
    }

    /// Next selectable row from `from` in direction `delta` (+1/-1), skipping headers; stays put at either end.
    /// `from` -1 means nothing selected, so Down picks the first host.
    public static int Step(int count, int from, int delta, Func<int, bool> isHost)
    {
        for (var i = from + delta; i >= 0 && i < count; i += delta)
            if (isHost(i)) return i;
        return from;
    }

    /// `ssh`, `<profile>` or `<profile>/<region>` (CoreEvent.Error source) to the profile to sign in with.
    public static string ProfileOfSource(string source) => source.Split('/')[0];
}
