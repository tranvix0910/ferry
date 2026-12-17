using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using Ferry.App.Services;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// Settings window (issue #23). Every change is saved immediately, like Windows Settings.
internal sealed partial class SettingsViewModel : ObservableObject
{
    private readonly CoreBridge _core;

    public SettingsViewModel(CoreBridge core)
    {
        _core = core;
        _launchAtLogin = Startup.IsEnabled;
        _refreshOnOpen = core.Setting(Settings.RefreshOnOpen) != "false";
        _resolveOnDemand = core.Setting(Settings.SshResolveOnDemand) == "true";
        _terminal = core.Setting(Settings.Terminal) ?? Terminals[0];
    }

    // General

    private bool _launchAtLogin;
    public bool LaunchAtLogin
    {
        get => _launchAtLogin;
        set
        {
            if (!SetProperty(ref _launchAtLogin, value)) return;
            try
            {
                Startup.Set(value);
            }
            catch (Exception e) when (e is UnauthorizedAccessException or System.Security.SecurityException or IOException)
            {
                // Policy can lock the Run key; show the real state.
                SetProperty(ref _launchAtLogin, Startup.IsEnabled);
                Error = Strings.Get("LaunchAtLoginErrorText");
            }
        }
    }

    private bool _refreshOnOpen;
    public bool RefreshOnOpen
    {
        get => _refreshOnOpen;
        set
        {
            if (SetProperty(ref _refreshOnOpen, value)) Save(Settings.RefreshOnOpen, value ? "true" : "false");
        }
    }

    // AWS

    public ObservableCollection<ProfileItem> Profiles { get; } = [];

    private bool _hasNoProfiles;
    public bool HasNoProfiles { get => _hasNoProfiles; set => SetProperty(ref _hasNoProfiles, value); }

    public async Task LoadProfiles()
    {
        Profiles.Clear();
        try
        {
            var excluded = Settings.ParseList(_core.Setting(Settings.ExcludedProfiles));
            foreach (var p in await _core.Profiles())
                Profiles.Add(new ProfileItem(p, !excluded.Contains(p.Name), SaveProfiles));
        }
        catch (FfiException)
        {
            Error = Strings.Get("AwsConfigErrorText");
        }
        HasNoProfiles = Profiles.Count == 0;
    }

    private void SaveProfiles() =>
        Save(Settings.ExcludedProfiles, Settings.JoinList(Profiles.Where(p => !p.Included).Select(p => p.Name)));

    // SSH

    private bool _resolveOnDemand;
    public bool ResolveOnDemand
    {
        get => _resolveOnDemand;
        set
        {
            if (SetProperty(ref _resolveOnDemand, value)) Save(Settings.SshResolveOnDemand, value ? "true" : "false");
        }
    }

    /// TerminalKind names the Windows core accepts (ferry-platform). The core falls back to an installed one.
    public string[] Terminals { get; } = ["WindowsTerminal", "Console"];

    private string _terminal;
    public string Terminal
    {
        get => _terminal;
        set
        {
            if (value is not null && SetProperty(ref _terminal, value)) Save(Settings.Terminal, value);
        }
    }

    // Advanced

    public string Version { get; } = typeof(SettingsViewModel).Assembly.GetName().Version?.ToString(3) ?? "";
    public string DataFolder { get; } = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Ferry");

    private string? _error;
    /// Last save failure; null hides the InfoBar.
    public string? Error { get => _error; set => SetProperty(ref _error, value); }

    private void Save(string key, string value)
    {
        try
        {
            _core.SetSetting(key, value);
            Error = null;
        }
        catch (FfiException)
        {
            Error = Strings.Get("SettingsSaveErrorText");
        }
    }
}

internal sealed partial class ProfileItem(AwsProfile profile, bool included, Action changed) : ObservableObject
{
    public string Name => profile.Name;

    /// "SSO · eu-west-1"
    public string Detail => string.Join(" · ", new[] { Strings.Get($"ProfileKind{profile.Kind}"), profile.Region }.Where(s => !string.IsNullOrEmpty(s)));

    private bool _included = included;
    public bool Included
    {
        get => _included;
        set
        {
            if (SetProperty(ref _included, value)) changed();
        }
    }
}
