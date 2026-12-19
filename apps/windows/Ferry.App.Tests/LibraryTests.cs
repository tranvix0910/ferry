using Ferry.App.ViewModels;
using uniffi.ferry_ffi;
using Xunit;

/// v0.3 shell rules: favorites and groups in the sidebar, power actions, manual host form (issues #33, #35).
public class LibraryTests
{
    private static HostSummary Host(string id, HostKind kind = HostKind.Ssh, HostState state = HostState.Running) =>
        new(id, id, kind, state, SsmStatus.Online, HostOs.Linux, null, kind == HostKind.Ec2 ? "prod" : null, null);

    [Fact]
    public void SidebarListsFavoritesRecentThenGroupsByNameCountingKnownHosts()
    {
        var hosts = new[] { Host("ssh:a"), Host("ssh:b") };
        var s = HostFilters.Sidebar(hosts, 1, new HashSet<string> { "ssh:a", "ssh:gone" },
            [new Group("2", "zeta", ["ssh:b"]), new Group("1", "Alpha", ["ssh:a", "ssh:b", "aws:not-scanned"])]);

        Assert.Equal(["all", "favorites", "recent", "group:1", "group:2", "ssh"], s.Select(x => x.Key));
        Assert.Equal([2, 1, 1, 2, 1, 2], s.Select(x => x.Count));
        Assert.Equal("Alpha", s[3].Name);
    }

    [Fact]
    public void ApplyFiltersFavoritesAndGroups()
    {
        var hosts = new[] { Host("ssh:b"), Host("ssh:a"), Host("ssh:c") };
        var favs = new HashSet<string> { "ssh:c", "ssh:a" };
        Group[] groups = [new Group("g", "G", ["ssh:b"])];

        Assert.Equal(["ssh:a", "ssh:c"], HostFilters.Apply("favorites", hosts, [], false, favs, groups).Select(h => h.Id));
        Assert.Equal(["ssh:b"], HostFilters.Apply("group:g", hosts, [], false, favs, groups).Select(h => h.Id));
        Assert.Empty(HostFilters.Apply("group:deleted", hosts, [], false, favs, groups));
        Assert.Equal("g", HostFilters.GroupId("group:g"));
        Assert.Null(HostFilters.GroupId("aws:group:x"));
    }

    [Fact]
    public void PowerActionsFollowStateAndReadOnly()
    {
        Assert.Equal([PowerAction.Stop, PowerAction.Reboot], HostFilters.PowerActions(Host("aws:1", HostKind.Ec2), false));
        Assert.Equal([PowerAction.Start], HostFilters.PowerActions(Host("aws:1", HostKind.Ec2, HostState.Stopped), false));
        Assert.Empty(HostFilters.PowerActions(Host("aws:1", HostKind.Ec2, HostState.Pending), false));
        Assert.Empty(HostFilters.PowerActions(Host("aws:1", HostKind.Ec2), readOnly: true));
        Assert.Empty(HostFilters.PowerActions(Host("ssh:a"), false));
    }

    [Fact]
    public void ProductionNeedsTheExactName()
    {
        var plan = new PowerPlan("web-1", "123456789012", "eu-west-1", "i-1", PowerAction.Stop, true, "t");
        Assert.False(HostFilters.CanConfirm(plan, null));
        Assert.False(HostFilters.CanConfirm(plan, "WEB-1"));
        Assert.False(HostFilters.CanConfirm(plan, "web-1 "));
        Assert.True(HostFilters.CanConfirm(plan, "web-1"));
        Assert.True(HostFilters.CanConfirm(plan with { RequiresTypedName = false }, null));
    }

    [Theory]
    [InlineData("https://eu-west-1.console.aws.amazon.com/ec2/home", true)]
    [InlineData("http://example.com", false)]
    [InlineData("file:///C:/x", false)]
    [InlineData("javascript:alert(1)", false)]
    [InlineData(null, false)]
    public void OnlyHttpsLinksOpen(string? url, bool ok) => Assert.Equal(ok, HostFilters.IsHttps(url));

    [Fact]
    public void ManualFormValidatesAndBuilds()
    {
        var f = new ManualHostEditorViewModel(null);
        Assert.Equal("ManualNameRequired", f.ErrorKey);
        f.Name = " lab ";
        Assert.Equal("ManualHostnameInvalid", f.ErrorKey);
        f.Hostname = "-oProxyCommand=x";
        Assert.Equal("ManualHostnameInvalid", f.ErrorKey);
        f.Hostname = "10.0.0.9";
        Assert.True(f.CanSave);
        f.Port = "70000";
        Assert.Equal("ManualPortInvalid", f.ErrorKey);
        f.Port = "";
        f.Identity = "id_rsa";
        Assert.Equal("ManualIdentityInvalid", f.ErrorKey);
        f.Identity = OperatingSystem.IsWindows() ? @"C:\keys\id" : "/keys/id";
        f.User = "-l";
        Assert.Equal("ManualUserInvalid", f.ErrorKey);
        f.User = " ";

        var built = f.Build()!;
        Assert.Equal(("", "lab", "10.0.0.9", (string?)null, (ushort)22), (built.Id, built.Name, built.Hostname, built.User, built.Port));
        Assert.Equal(f.Identity, built.Identity);
    }

    [Fact]
    public void ManualFormKeepsIdAndShowsCustomPortOnly()
    {
        var f = new ManualHostEditorViewModel(new ManualHost("manual:1", "a", "h", "u", 22, null));
        Assert.False(f.IsNew);
        Assert.Equal("", f.Port);
        Assert.Equal("manual:1", f.Build()!.Id);
        Assert.Equal("2200", new ManualHostEditorViewModel(new ManualHost("manual:1", "a", "h", null, 2200, null)).Port);
    }

    [Fact]
    public void SaveErrorClearsOnEdit()
    {
        var f = new ManualHostEditorViewModel(new ManualHost("manual:1", "a", "h", null, 22, null)) { SaveError = "x" };
        f.Name = "b";
        Assert.Null(f.SaveError);
    }
}
