using Ferry.App.Services;
using Ferry.App.ViewModels;
using uniffi.ferry_ffi;
using Xunit;

/// Built-in terminal: connect routing, shell choice, command line, env, profile picker and the new-profile form.
public class TerminalTests
{
    [Theory]
    [InlineData("Builtin", true)]
    [InlineData("WindowsTerminal", false)]
    [InlineData("Console", false)]
    [InlineData("builtin", false)]
    [InlineData(null, false)]
    public void OnlyBuiltinRoutesConnectToTheTerminalWindow(string? setting, bool builtin) =>
        Assert.Equal(builtin, Settings.UsesBuiltinTerminal(setting));

    private static readonly string Root = OperatingSystem.IsWindows() ? @"C:\" : "/";

    [Fact]
    public void ShellPrefersPwshOnPathElseWindowsPowerShell()
    {
        var pwshDir = Path.Combine(Root, "Program Files", "PowerShell", "7");
        var windows = Path.Combine(Root, "Windows");
        var pwsh = Path.Combine(pwshDir, "pwsh.exe");

        Assert.Equal(pwsh, TerminalLaunch.Shell($"{Path.Combine(Root, "bin")};{pwshDir}", windows, p => p == pwsh));
        Assert.Equal(Path.Combine(windows, "System32", "WindowsPowerShell", "v1.0", "powershell.exe"),
            TerminalLaunch.Shell(Path.Combine(Root, "bin"), windows, p => p == pwsh));
        // A relative PATH entry (the working folder) is never searched.
        Assert.EndsWith("powershell.exe", TerminalLaunch.Shell(".;tools", windows, _ => true));
        Assert.EndsWith("powershell.exe", TerminalLaunch.Shell(null, windows, _ => true));
    }

    [Fact]
    public void CommandLineQuotesLikeCommandLineToArgvW()
    {
        Assert.Equal(@"C:\ferry.exe connect aws:i-1 --method ssm",
            TerminalLaunch.CommandLine([@"C:\ferry.exe", "connect", "aws:i-1", "--method", "ssm"]));
        Assert.Equal(@"""C:\Program Files\Ferry\ferry.exe"" """" ""a\""b"" ""c d\\""",
            TerminalLaunch.CommandLine([@"C:\Program Files\Ferry\ferry.exe", "", "a\"b", @"c d\"]));
        Assert.Equal(@"""a\\\""b""", TerminalLaunch.CommandLine([@"a\""b"]));
        Assert.Equal(@"a\b", TerminalLaunch.CommandLine([@"a\b"]));
    }

    [Fact]
    public void EnvironmentKeepsParentAndSetsAwsProfile()
    {
        var parent = new Dictionary<string, string> { ["Path"] = @"C:\bin", ["AWS_PROFILE"] = "old", ["A"] = "1" };
        Assert.Equal("A=1\0AWS_PROFILE=prod\0Path=C:\\bin\0\0", TerminalLaunch.EnvironmentBlock(parent, "prod"));
        Assert.Equal("A=1\0AWS_PROFILE=old\0Path=C:\\bin\0\0", TerminalLaunch.EnvironmentBlock(parent, null));
        Assert.Throws<ArgumentException>(() => TerminalLaunch.EnvironmentBlock(parent, "a\0b"));
        parent["AWS_SESSION_TOKEN"] = "exported";
        Assert.DoesNotContain("exported", TerminalLaunch.EnvironmentBlock(parent, "prod"));
        Assert.Contains("exported", TerminalLaunch.EnvironmentBlock(parent, null));
    }

    private static AwsProfile Profile(string name) => new(name, ProfileKind.Sso, null);

    [Fact]
    public void PickerListsNoProfileFirstAndTypesOnlyIntoShellTabs()
    {
        var vm = new TerminalProfilesViewModel();
        vm.Load([Profile("dev"), Profile("prod")], "No profile");
        Assert.Equal([null, "dev", "prod"], vm.Choices.Select(c => c.Name));
        Assert.Equal(0, vm.SelectedIndex);

        string Cmd(string? p) => p is null ? "clear" : $"set {p}";
        Assert.Equal("set prod\r", vm.Pick(2, activeIsShell: true, Cmd));
        Assert.Equal("prod", vm.Current);
        Assert.Equal(2, vm.SelectedIndex);
        // A connect tab gets nothing typed, but new shell tabs still start with the pick.
        Assert.Null(vm.Pick(1, activeIsShell: false, Cmd));
        Assert.Equal("dev", vm.Current);
        Assert.Equal("clear\r", vm.Pick(0, activeIsShell: true, Cmd));
        Assert.Null(vm.Current);
        Assert.Null(vm.Pick(9, true, Cmd));
    }

    [Fact]
    public void ReloadKeepsPickUnlessTheProfileWasDeleted()
    {
        var vm = new TerminalProfilesViewModel();
        vm.Load([Profile("dev"), Profile("prod")], "No profile");
        vm.Pick(2, false, _ => "");
        vm.Load([Profile("prod"), Profile("dev")], "No profile");
        Assert.Equal("prod", vm.Current);
        Assert.Equal(1, vm.SelectedIndex);
        vm.Load([Profile("dev")], "No profile");
        Assert.Null(vm.Current);
        Assert.Equal(0, vm.SelectedIndex);
    }

    [Fact]
    public void SsoFormValidatesThenBuildsTrimmedInput()
    {
        var f = new NewProfileViewModel(k => k);
        Assert.Equal("ProfileNameInvalid", f.ErrorKey);
        f.Name = "my dev";
        Assert.Equal("ProfileNameInvalid", f.ErrorKey);
        f.Name = " dev ";
        Assert.Equal("ProfileStartUrlInvalid", f.ErrorKey);
        f.StartUrl = "http://x";
        Assert.Equal("ProfileStartUrlInvalid", f.ErrorKey);
        f.StartUrl = "https://acme.awsapps.com/start";
        Assert.Equal("ProfileSsoRegionRequired", f.ErrorKey);
        f.SsoRegion = "eu-west-1";
        f.AccountId = "12345";
        Assert.Equal("ProfileAccountIdInvalid", f.ErrorKey);
        f.AccountId = "123456789012";
        Assert.Equal("ProfileRoleRequired", f.ErrorKey);
        Assert.False(f.CanSave);
        f.RoleName = "Admin";
        Assert.True(f.CanSave);

        SsoProfileInput? sent = null;
        Assert.True(f.Save(i => sent = i, _ => Assert.Fail("key")));
        Assert.Equal(new SsoProfileInput("dev", "https://acme.awsapps.com/start", "eu-west-1", "123456789012", "Admin", null), sent);
    }

    [Fact]
    public void KeyFormNeedsBothKeysAndSendsOptionalRegion()
    {
        var f = new NewProfileViewModel(k => k) { IsSso = false, Name = "ci" };
        Assert.Equal("ProfileAccessKeyRequired", f.ErrorKey);
        f.AccessKeyId = "AKIAEXAMPLE0000000";
        Assert.Equal("ProfileSecretRequired", f.ErrorKey);
        f.SecretAccessKey = "secret/value";
        f.SessionToken = " token== ";
        f.Region = " us-east-1 ";
        KeyProfileInput? sent = null;
        Assert.True(f.Save(_ => Assert.Fail("sso"), i => sent = i));
        Assert.Equal(("ci", "AKIAEXAMPLE0000000", "secret/value", "token==", "us-east-1"), (sent!.Name, sent.AccessKeyId, sent.SecretAccessKey, sent.SessionToken, sent.Region));
    }

    [Fact]
    public void CoreRejectionShowsFieldOnlyAndClearsOnEdit()
    {
        var f = new NewProfileViewModel(k => k == "ProfileSaveInvalidFormat" ? "check the {0}" : k)
        {
            IsSso = false, Name = "ci", AccessKeyId = "AKIA", SecretAccessKey = "s3cr3t-value",
        };
        Assert.False(f.Save(_ => { }, _ => throw new FfiException.Invalid("secret access key", "(hidden)")));
        Assert.Equal("check the secret access key", f.SaveError);
        Assert.DoesNotContain("s3cr3t", f.SaveError);

        Assert.False(f.Save(_ => { }, _ => throw new FfiException.AwsConfig("profile ci already exists")));
        Assert.Equal("ProfileSaveConfigText", f.SaveError);
        f.Name = "ci2";
        Assert.Null(f.SaveError);
    }
}
