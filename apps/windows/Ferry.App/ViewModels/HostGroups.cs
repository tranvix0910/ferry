using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

internal enum HostGroupKind { Recent, Ec2, Ssh, Manual }

/// Splits the flyout list into Recent plus one group per source. No WinUI types: the test project links this file.
internal static class HostGroups
{
    /// Recent hosts first, then source groups in order of their best hit, so the top result stays on top.
    /// Hosts already in Recent are not repeated.
    public static List<(HostGroupKind Kind, List<HostSummary> Hosts)> Build(
        IReadOnlyList<HostSummary> recent, IReadOnlyList<HostSummary> hosts)
    {
        var groups = new List<(HostGroupKind Kind, List<HostSummary> Hosts)>();
        if (recent.Count > 0) groups.Add((HostGroupKind.Recent, recent.ToList()));
        var seen = recent.Select(h => h.Id).ToHashSet();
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
            if (i < 0) groups.Add((kind, [h]));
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
