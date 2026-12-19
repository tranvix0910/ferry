using Ferry.App.ViewModels;
using uniffi.ferry_ffi;
using Xunit;

public class HostGroupsTests
{
    private static HostSummary Host(string id, HostKind kind) =>
        new(id, id, kind, HostState.Running, SsmStatus.Online, HostOs.Linux, null, null, null);

    [Fact]
    public void RecentComesFirstAndIsNotRepeated()
    {
        var web = Host("ssh:web", HostKind.Ssh);
        var api = Host("aws:1:us-east-1:i-1", HostKind.Ec2);
        var groups = HostGroups.Build([web], [web, api]);

        Assert.Equal([HostGroupKind.Recent, HostGroupKind.Ec2], groups.Select(g => g.Kind));
        Assert.Equal(["ssh:web"], groups[0].Hosts.Select(h => h.Id));
        Assert.Equal(["aws:1:us-east-1:i-1"], groups[1].Hosts.Select(h => h.Id));
    }

    [Fact]
    public void SourceGroupsFollowBestHitAndKeepRank()
    {
        var hosts = new[]
        {
            Host("ssh:a", HostKind.Ssh), Host("aws:1:r:i-1", HostKind.Ec2),
            Host("ssh:b", HostKind.Ssh), Host("manual:x", HostKind.Manual),
        };
        var groups = HostGroups.Build([], hosts);

        Assert.Equal([HostGroupKind.Ssh, HostGroupKind.Ec2, HostGroupKind.Manual], groups.Select(g => g.Kind));
        Assert.Equal(["ssh:a", "ssh:b"], groups[0].Hosts.Select(h => h.Id));
    }

    [Fact]
    public void FavoritesThenRecentThenUserGroupsShowEachHostOnce()
    {
        var a = Host("ssh:a", HostKind.Ssh);
        var b = Host("ssh:b", HostKind.Ssh);
        var c = Host("aws:1:r:i-1", HostKind.Ec2);
        var d = Host("manual:d", HostKind.Manual);
        var groups = HostGroups.Build([b, a], [a, b, c, d], new HashSet<string> { "ssh:a" },
            [new Group("g2", "zeta", ["manual:d"]), new Group("g1", "Alpha", ["ssh:b", "aws:1:r:i-1", "gone"])]);

        Assert.Equal([HostGroupKind.Favorites, HostGroupKind.Recent, HostGroupKind.Group, HostGroupKind.Group],
            groups.Select(g => g.Kind));
        Assert.Equal(["ssh:a"], groups[0].Hosts.Select(h => h.Id));
        Assert.Equal(["ssh:b"], groups[1].Hosts.Select(h => h.Id));
        Assert.Equal("Alpha", groups[2].Name);
        Assert.Equal(["aws:1:r:i-1"], groups[2].Hosts.Select(h => h.Id));
        Assert.Equal("zeta", groups[3].Name);
    }

    [Fact]
    public void EmptyInputGivesNoGroups() => Assert.Empty(HostGroups.Build([], []));

    [Theory]
    [InlineData("prod", "prod")]
    [InlineData("prod/eu-west-1", "prod")]
    public void ProfileOfSourceDropsRegion(string source, string profile) =>
        Assert.Equal(profile, HostGroups.ProfileOfSource(source));
}

public class SettingsTests
{
    [Fact]
    public void ListRoundTrips() =>
        Assert.Equal("a,b", Ferry.App.Services.Settings.JoinList(Ferry.App.Services.Settings.ParseList(" b, a,,")));

    [Fact]
    public void ScopeIsAllWhenNothingExcluded() =>
        Assert.IsType<RefreshScope.All>(Ferry.App.Services.Settings.Scope(["a"], new HashSet<string>()));

    [Fact]
    public void ScopeListsIncludedProfiles()
    {
        var scope = Assert.IsType<RefreshScope.Aws>(Ferry.App.Services.Settings.Scope(["a", "b"], new HashSet<string> { "b" }));
        Assert.Equal(["a"], scope.Profiles);
    }

    [Fact]
    public void ScopeIsSshWhenEveryProfileExcluded() =>
        Assert.IsType<RefreshScope.Ssh>(Ferry.App.Services.Settings.Scope(["a"], new HashSet<string> { "a" }));
}

public class StepTests
{
    // Rows: header, host, host, header, host.
    private static readonly bool[] Rows = [false, true, true, false, true];

    [Theory]
    [InlineData(-1, 1, 1)]
    [InlineData(2, 1, 4)]
    [InlineData(4, 1, 4)]
    [InlineData(4, -1, 2)]
    [InlineData(1, -1, 1)]
    public void SkipsHeadersAndStopsAtEnds(int from, int delta, int expected) =>
        Assert.Equal(expected, HostGroups.Step(Rows.Length, from, delta, i => Rows[i]));
}
