using Ferry.App.Services;
using Ferry.App.ViewModels;
using uniffi.ferry_ffi;
using Xunit;

public class SshSettingsTests
{
    [Fact]
    public void Ec2ConnectListsSshOverSsmFirst()
    {
        Assert.Equal([ConnectMethod.SshOverSsm, ConnectMethod.SsmShell, ConnectMethod.Ssh], HostFilters.Methods(HostKind.Ec2));
        Assert.Equal([ConnectMethod.Ssh], HostFilters.Methods(HostKind.Ssh));
    }

    [Fact]
    public void AsksForSshSettingsOnlyBeforeUnsavedSshOverSsm()
    {
        (ConnectMethod? Method, ConnectMethod? Default, bool Saved, bool Asks)[] cases =
        [
            (null, ConnectMethod.SshOverSsm, false, true), // default is SSH over SSM, nothing saved: ask
            (null, ConnectMethod.SshOverSsm, true, false),
            (null, ConnectMethod.SsmShell, false, false),
            (null, null, false, false), // not reachable: the core reports it
            (ConnectMethod.SshOverSsm, ConnectMethod.SsmShell, false, true), // explicit method wins
            (ConnectMethod.SsmShell, ConnectMethod.SshOverSsm, false, false),
            (ConnectMethod.Ssh, ConnectMethod.SshOverSsm, false, false),
        ];
        foreach (var c in cases) Assert.True(c.Asks == HostFilters.NeedsSshSettings(c.Method, c.Default, c.Saved), c.ToString());
    }

    [Theory]
    [InlineData(null, "SshOverSsm")]
    [InlineData("SshOverSsm", "SshOverSsm")]
    [InlineData("SsmShell", "SsmShell")]
    [InlineData("junk", "SshOverSsm")]
    public void Ec2MethodSettingDefaultsToSshOverSsm(string? stored, string shown) =>
        Assert.Equal(shown, Settings.Ec2Method(stored));

    [Fact]
    public void KeyAuthNeedsPathAndSendsItOnlyForKey()
    {
        var f = new SshSettingsViewModel(new SshSettings("ec2-user", SshAuth.Default, "/old/key", false), k => k);
        Assert.Equal("/old/key", f.IdentityFile);
        Assert.True(f.CanSave);
        (string, SshAuth, string?) sent = default;
        Assert.True(f.Save((u, a, p) => sent = (u, a, p)));
        Assert.Equal(("ec2-user", SshAuth.Default, (string?)null), sent);

        f.Auth = SshAuth.Key;
        f.IdentityFile = " ";
        Assert.False(f.CanSave);
        f.IdentityFile = @" C:\Users\me\.ssh\id_ed25519 ";
        f.User = " ubuntu ";
        Assert.True(f.Save((u, a, p) => sent = (u, a, p)));
        Assert.Equal(("ubuntu", SshAuth.Key, (string?)@"C:\Users\me\.ssh\id_ed25519"), sent);

        f.User = "";
        Assert.False(f.CanSave);
    }

    [Fact]
    public void CoreRejectionShowsInlineAndClearsOnEdit()
    {
        var f = new SshSettingsViewModel(new SshSettings("ec2-user", SshAuth.Key, "/missing", false),
            k => k == "SshSaveInvalidFormat" ? "check the {0}" : k);
        Assert.False(f.Save((_, _, _) => throw new FfiException.Invalid("identity file", "not found")));
        Assert.Equal("check the identity file", f.SaveError);
        f.IdentityFile = "/other";
        Assert.Null(f.SaveError);
        Assert.False(f.Save((_, _, _) => throw new FfiException.Storage("disk")));
        Assert.Equal("CoreErrorText", f.SaveError);
    }
}
