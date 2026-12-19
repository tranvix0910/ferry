using Ferry.App.ViewModels;
using uniffi.ferry_ffi;
using Xunit;

public class HostFiltersTests
{
    private static HostSummary Ec2(string name, string profile, string instance = "i-0abc", string? address = "10.0.1.5") =>
        new($"aws:123456789012:eu-west-1:{instance}", name, HostKind.Ec2, HostState.Running, SsmStatus.Online, HostOs.Linux,
            address, profile, "eu-west-1");

    private static HostSummary Ssh(string alias, string? address = null) =>
        new($"ssh:{alias}", alias, HostKind.Ssh, HostState.Unknown, SsmStatus.NotManaged, HostOs.Unknown, address, null, null);

    [Fact]
    public void SidebarHasAllRecentThenProfilesSshWithCounts()
    {
        var hosts = new[] { Ec2("b", "prod"), Ssh("web"), Ec2("a", "dev"), Ec2("c", "prod") };
        var s = HostFilters.Sidebar(hosts, 2);

        Assert.Equal(["all", "favorites", "recent", "aws:dev", "aws:prod", "ssh"], s.Select(x => x.Key));
        Assert.Equal([4, 0, 2, 1, 2, 1], s.Select(x => x.Count));
        Assert.Equal("prod", s[4].Name);
    }

    [Fact]
    public void SidebarSkipsEmptySshAndManual() =>
        Assert.Equal(["all", "favorites", "recent"], HostFilters.Sidebar([], 0).Select(x => x.Key));

    [Fact]
    public void ApplyFiltersBySourceAndSortsWithoutQuery()
    {
        var hosts = new[] { Ec2("zeta", "prod"), Ssh("web"), Ec2("Alpha", "prod", "i-2"), Ec2("dev1", "dev", "i-3") };

        Assert.Equal(["Alpha", "zeta"], HostFilters.Apply("aws:prod", hosts, [], ranked: false).Select(h => h.Name));
        Assert.Equal(["web"], HostFilters.Apply("ssh", hosts, [], ranked: false).Select(h => h.Name));
        Assert.Equal(["Alpha", "dev1", "web", "zeta"], HostFilters.Apply("all", hosts, [], ranked: false).Select(h => h.Name));
        // A typed search keeps the core's ranking.
        Assert.Equal(["zeta", "Alpha"], HostFilters.Apply("aws:prod", hosts, [], ranked: true).Select(h => h.Name));
    }

    [Fact]
    public void RecentKeepsHistoryOrderAndNarrowsBySearch()
    {
        var a = Ssh("a");
        var b = Ssh("b");
        Assert.Equal(["b", "a"], HostFilters.Apply("recent", [a, b], [b, a], ranked: false).Select(h => h.Name));
        Assert.Equal(["a"], HostFilters.Apply("recent", [a], [b, a], ranked: true).Select(h => h.Name));
    }

    [Fact]
    public void ColumnsShowInstanceIdAndPrivateIpOnly()
    {
        Assert.Equal("i-0abc", HostFilters.InstanceOrHost(Ec2("x", "p")));
        Assert.Equal("web.example.com", HostFilters.InstanceOrHost(Ssh("web", "web.example.com")));
        Assert.Equal("10.0.1.5", HostFilters.PrivateIp(Ec2("x", "p")));
        Assert.Equal("172.20.0.9", HostFilters.PrivateIp(Ssh("w", "172.20.0.9")));
        Assert.Equal("", HostFilters.PrivateIp(Ec2("x", "p", address: "54.1.2.3")));
        Assert.Equal("", HostFilters.PrivateIp(Ssh("w", "web.example.com")));
        Assert.Equal("", HostFilters.PrivateIp(Ssh("w")));
    }

    [Fact]
    public void DetailFieldsLeaveOutEmptyValues()
    {
        var d = new HostDetail(Ec2("x", "prod"), "123456789012", "i-0abc", "vpc-1", null, null, null, null, null,
            "10.0.1.5", null, "", [], 0, ConnectMethod.SsmShell);

        Assert.Equal(["FieldAccount", "FieldProfile", "FieldRegion", "FieldInstance", "FieldVpc"], HostFilters.Context(d).Select(f => f.Label));
        Assert.Equal([("FieldPrivateIp", "10.0.1.5")], HostFilters.Addresses(d));
    }
}
