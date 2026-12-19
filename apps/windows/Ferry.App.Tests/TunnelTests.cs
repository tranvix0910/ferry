using Ferry.App.ViewModels;
using uniffi.ferry_ffi;
using Xunit;

public class TunnelInfoTests
{
    private const string Ec2 = "aws:123456789012:eu-west-1:i-0abc", Ssh = "ssh:bastion";

    private static TunnelPreset Preset(string id = "t1", ushort local = 15432, string? remote = "db.internal") =>
        new(id, "Prod DB", Ec2, TunnelMethod.Ssm, local, remote, 5432, true, false);

    [Fact]
    public void TrayIsErrorWhenAnyFailedElseActiveWhenAnyRuns()
    {
        Assert.Equal(TrayState.Idle, TunnelInfo.Tray([]));
        Assert.Equal(TrayState.Idle, TunnelInfo.Tray([new TunnelStatus.Stopped()]));
        Assert.Equal(TrayState.Active, TunnelInfo.Tray([new TunnelStatus.Stopped(), new TunnelStatus.Reconnecting(1, 2)]));
        Assert.Equal(TrayState.Error, TunnelInfo.Tray([new TunnelStatus.Up(0), new TunnelStatus.Failed("Auth", "")]));
    }

    [Theory]
    // TrayState is internal, so theory data passes it as an int.
    [InlineData(false, (int)TrayState.Idle, "tray-dark-theme-32.png")]
    [InlineData(true, (int)TrayState.Active, "tray-light-theme-active-32.png")]
    [InlineData(false, (int)TrayState.Error, "tray-dark-theme-error-32.png")]
    public void TrayIconFileMatchesDesignExports(bool light, int state, string file) =>
        Assert.Equal(file, TunnelInfo.TrayIconFile(light, (TrayState)state));

    [Fact]
    public void NotifiesOncePerFailureOfARunningTunnel()
    {
        var failed = new TunnelStatus.Failed("Exited", "x");
        Assert.Equal(TunnelNotice.Failed, TunnelInfo.Notice(new TunnelStatus.Up(1), failed));
        Assert.Equal(TunnelNotice.Failed, TunnelInfo.Notice(new TunnelStatus.Reconnecting(3, 30), failed));
        Assert.Equal(TunnelNotice.None, TunnelInfo.Notice(failed, new TunnelStatus.Failed("Exited", "y")));
        // A port conflict at start is shown inline, not as a toast.
        Assert.Equal(TunnelNotice.None, TunnelInfo.Notice(new TunnelStatus.Stopped(), new TunnelStatus.Failed("PortInUse", "pg")));
        Assert.Equal(TunnelNotice.None, TunnelInfo.Notice(null, failed));
    }

    [Fact]
    public void NotifiesReconnectedOnlyAfterRetrying()
    {
        Assert.Equal(TunnelNotice.Reconnected, TunnelInfo.Notice(new TunnelStatus.Reconnecting(1, 2), new TunnelStatus.Up(5)));
        Assert.Equal(TunnelNotice.None, TunnelInfo.Notice(new TunnelStatus.Starting(), new TunnelStatus.Up(5)));
    }

    [Theory]
    [InlineData(0, "0s")]
    [InlineData(45, "45s")]
    [InlineData(12 * 60 + 5, "12m")]
    [InlineData(3 * 3600 + 5 * 60, "3h 5m")]
    [InlineData(2 * 86400 + 4 * 3600, "2d 4h")]
    [InlineData(-10, "0s")]
    public void Uptime(long seconds, string text) => Assert.Equal(text, TunnelInfo.Uptime(1000, 1000 + seconds));

    [Theory]
    [InlineData("5432", (ushort)5432)]
    [InlineData(" 22 ", (ushort)22)]
    [InlineData("65535", (ushort)65535)]
    [InlineData("0", null)]
    [InlineData("65536", null)]
    [InlineData("-1", null)]
    [InlineData("+80", null)]
    [InlineData("8o", null)]
    [InlineData("", null)]
    [InlineData(null, null)]
    public void ParsePort(string? text, ushort? port) => Assert.Equal(port, TunnelInfo.ParsePort(text));

    [Fact]
    public void RouteAlwaysShowsLoopback()
    {
        Assert.Equal("127.0.0.1:15432 → db.internal:5432", TunnelInfo.Route(Preset()));
        Assert.Equal("127.0.0.1:15432 → localhost:5432", TunnelInfo.Route(Preset(remote: null)));
    }

    [Fact]
    public void SsmOnlyForEc2Hosts()
    {
        Assert.Equal([TunnelMethod.Ssm, TunnelMethod.Ssh], TunnelInfo.Methods(Ec2));
        Assert.Equal([TunnelMethod.Ssh], TunnelInfo.Methods(Ssh));
    }

    [Theory]
    [InlineData(" ", Ec2, false, "1", "2", "TunnelNameRequired")]
    [InlineData("a", null, false, "1", "2", "TunnelHostRequired")]
    [InlineData("a", Ssh, false, "1", "2", "TunnelMethodInvalid")]
    [InlineData("a", Ec2, false, "x", "2", "TunnelLocalPortInvalid")]
    [InlineData("a", Ec2, true, "1", "0", "TunnelRemotePortInvalid")]
    public void BuildReportsFirstProblem(string name, string? host, bool ssh, string local, string remote, string key) =>
        Assert.Equal(key, TunnelInfo.Build("", name, host, ssh ? TunnelMethod.Ssh : TunnelMethod.Ssm, local, "", remote, true, false).ErrorKey);

    [Fact]
    public void BuildTrimsAndMapsEmptyRemoteHostToNull()
    {
        var (p, err) = TunnelInfo.Build("id1", " Prod DB ", Ssh, TunnelMethod.Ssh, "15432", "  ", "5432", false, true);
        Assert.Null(err);
        Assert.Equal(new TunnelPreset("id1", "Prod DB", Ssh, TunnelMethod.Ssh, 15432, null, 5432, false, true), p);
    }
}

public class TunnelEditorViewModelTests
{
    private static readonly ViaHost[] Hosts = [new("aws:1:r:i-1", "web"), new("ssh:bastion", "bastion")];

    [Fact]
    public void NewFormStartsInvalidAndBecomesSavable()
    {
        var vm = new TunnelEditorViewModel(null, Hosts, _ => Task.FromResult<PortOwner?>(null));
        Assert.True(vm.IsNew);
        Assert.False(vm.CanSave);

        vm.Name = "DB";
        vm.ViaHostId = "aws:1:r:i-1";
        vm.LocalPort = "15432";
        vm.RemotePort = "5432";
        Assert.True(vm.CanSave);
        Assert.Equal("", vm.Build()!.Id);
        Assert.True(vm.Build()!.AutoReconnect); // default on
    }

    [Fact]
    public void PickingAnSshHostSwitchesMethodToSsh()
    {
        var vm = new TunnelEditorViewModel(null, Hosts, _ => Task.FromResult<PortOwner?>(null));
        Assert.Equal(TunnelMethod.Ssm, vm.Method);
        vm.ViaHostId = "ssh:bastion";
        Assert.Equal(TunnelMethod.Ssh, vm.Method);
        Assert.Equal([TunnelMethod.Ssh], vm.Methods);
    }

    [Fact]
    public async Task LivePortCheckShowsOwnerAndClearsWhenFree()
    {
        var vm = new TunnelEditorViewModel(null, Hosts,
            p => Task.FromResult<PortOwner?>(p == 5432 ? new PortOwner(42, "postgres.exe") : null));
        vm.LocalPort = "5432";
        await vm.CheckPortAsync();
        Assert.Equal(new PortOwner(42, "postgres.exe"), vm.PortOwner);
        vm.LocalPort = "15432";
        await vm.CheckPortAsync();
        Assert.Null(vm.PortOwner);
    }

    [Fact]
    public async Task RunningPresetDoesNotConflictWithItsOwnPort()
    {
        var preset = new TunnelPreset("t1", "DB", "aws:1:r:i-1", TunnelMethod.Ssm, 5432, null, 5432, true, false);
        var vm = new TunnelEditorViewModel(new TunnelView(preset, new TunnelStatus.Up(0)), Hosts,
            _ => Task.FromResult<PortOwner?>(new PortOwner(7, "session-manager-plugin.exe")));
        await vm.CheckPortAsync();
        Assert.Null(vm.PortOwner);
        Assert.False(vm.IsNew);
        Assert.Equal(preset, vm.Build());
    }

    [Fact]
    public void EditClearsSaveError()
    {
        var vm = new TunnelEditorViewModel(null, Hosts, _ => Task.FromResult<PortOwner?>(null)) { SaveError = "bad" };
        vm.Name = "x";
        Assert.Null(vm.SaveError);
    }
}
