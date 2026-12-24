using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using Ferry.App.Services;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// Settings window (issue #23). Every change is saved immediately, like Windows Settings.
internal sealed partial class SettingsViewModel : ObservableObject
{
    private readonly CoreBridge _core;
    private readonly HotkeyService _hotkey;

    public SettingsViewModel(CoreBridge core, HotkeyService hotkey)
    {
        _core = core;
        _hotkey = hotkey;
        UpdateHotkeyState();
        _launchAtLogin = Startup.IsEnabled;
        _refreshOnOpen = core.Setting(Settings.RefreshOnOpen) != "false";
        _ec2Method = Settings.Ec2Method(core.Setting(Settings.ConnectEc2));
        _resolveOnDemand = core.Setting(Settings.SshResolveOnDemand) == "true";
        _terminal = core.Setting(Settings.Terminal) ?? Terminals[0];
        _readOnly = core.Setting(Settings.ReadOnly) == "true";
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

    private string _ec2Method;
    /// "Connect to EC2 with": one of Settings.Ec2Methods.
    public string Ec2Method
    {
        get => _ec2Method;
        set
        {
            if (value is not null && SetProperty(ref _ec2Method, value)) Save(Settings.ConnectEc2, value);
        }
    }

    // Quick Search shortcut (issue #28)

    private bool _isRecording;
    /// True while the shortcut button waits for a key combination; the global hotkey is off meanwhile.
    public bool IsRecording
    {
        get => _isRecording;
        private set
        {
            if (SetProperty(ref _isRecording, value)) OnPropertyChanged(nameof(HotkeyText));
        }
    }

    public string HotkeyText => IsRecording ? Strings.Get("HotkeyRecordingText") : _hotkey.Current.ToString();

    private string? _hotkeyError;
    /// Set when Windows refused the shortcut (another app owns it); null hides the warning.
    public string? HotkeyError
    {
        get => _hotkeyError;
        private set
        {
            if (SetProperty(ref _hotkeyError, value)) OnPropertyChanged(nameof(HasHotkeyError));
        }
    }
    public bool HasHotkeyError => HotkeyError is not null;

    public void BeginRecording()
    {
        _hotkey.Suspend();
        IsRecording = true;
    }

    /// One key press while recording. Returns false to keep recording (a lone modifier or an unsupported key).
    public bool Record(HotkeyModifiers modifiers, uint vk)
    {
        if (Hotkey.Create(modifiers, vk) is not { } key) return false;
        IsRecording = false;
        if (_hotkey.Register(key)) Save(Settings.QuickSearchHotkey, key.ToString());
        UpdateHotkeyState(key);
        return true;
    }

    public void CancelRecording()
    {
        if (!IsRecording) return;
        IsRecording = false;
        _hotkey.Resume();
        UpdateHotkeyState();
    }

    public void ResetHotkey()
    {
        IsRecording = false;
        if (_hotkey.Register(Hotkey.Default)) Save(Settings.QuickSearchHotkey, Hotkey.Default.ToString());
        UpdateHotkeyState(Hotkey.Default);
    }

    /// `wanted` is the shortcut just asked for; when Windows refused it, the previous one stays active.
    private void UpdateHotkeyState(Hotkey? wanted = null)
    {
        var refused = wanted is { } w && w != _hotkey.Current ? w : _hotkey.IsRegistered ? (Hotkey?)null : _hotkey.Current;
        HotkeyError = refused is { } r ? string.Format(Strings.Get("HotkeyTakenFormat"), r) : null;
        OnPropertyChanged(nameof(HotkeyText));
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
    /// "Builtin" is handled by the shell (Settings.BuiltinTerminal): sessions open in Ferry's terminal window.
    public string[] Terminals { get; } = ["WindowsTerminal", "Console", Settings.BuiltinTerminal];

    private string _terminal;
    public string Terminal
    {
        get => _terminal;
        set
        {
            if (value is not null && SetProperty(ref _terminal, value)) Save(Settings.Terminal, value);
        }
    }

    // AWS: read-only mode (issue #35). Hides power actions; the core refuses them too.

    private bool _readOnly;
    public bool ReadOnly
    {
        get => _readOnly;
        set
        {
            if (SetProperty(ref _readOnly, value)) Save(Settings.ReadOnly, value ? "true" : "false");
        }
    }

    // Advanced: export / import (issue #36). The core leaves credentials and secret-named settings out.

    /// JSON to write to the chosen file, or null (Error says why).
    public string? Export()
    {
        try
        {
            Error = null;
            return _core.ExportConfig();
        }
        catch (FfiException)
        {
            Error = Strings.Get("ExportErrorText");
            return null;
        }
    }

    /// The core checks the whole file before changing anything. A replace stops running tunnels first (core contract).
    public async Task<bool> Import(string json, bool merge)
    {
        try
        {
            if (!merge)
                foreach (var t in _core.Tunnels().Where(t => TunnelInfo.IsOn(t.Status)))
                    await _core.StopTunnel(t.Preset.Id);
            _core.ImportConfig(json, merge);
            _readOnly = _core.Setting(Settings.ReadOnly) == "true";
            OnPropertyChanged(nameof(ReadOnly));
            _ec2Method = Settings.Ec2Method(_core.Setting(Settings.ConnectEc2));
            OnPropertyChanged(nameof(Ec2Method));
            Error = null;
            Notice = Strings.Get("ImportDoneText");
            return true;
        }
        catch (FfiException e)
        {
            Error = Strings.Get(e is FfiException.Invalid ? "ImportInvalidText" : "ImportErrorText");
            return false;
        }
    }

    private string? _notice;
    /// Last successful import; null hides the InfoBar.
    public string? Notice { get => _notice; set => SetProperty(ref _notice, value); }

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
    public string DeleteName => string.Format(Strings.Get("ProfileDeleteAccessibleFormat"), profile.Name);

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
