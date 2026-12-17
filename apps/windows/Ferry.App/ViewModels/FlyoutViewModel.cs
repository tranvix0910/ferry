using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Ferry.App.DesignSystem;
using Ferry.App.Services;
using uniffi.ferry_ffi;
using Windows.ApplicationModel.DataTransfer;

namespace Ferry.App.ViewModels;

/// Tray flyout: search, recent hosts, connect, SSO sign-in (issue #22).
internal sealed partial class FlyoutViewModel : ObservableObject
{
    private const uint SearchLimit = 50, RecentLimit = 5;

    private readonly CoreBridge _core;
    private readonly Action _openSettings;

    public ObservableCollection<FlyoutRow> Rows { get; } = [];

    // Plain SetProperty: see MainViewModel.
    private string _query = "";
    public string Query
    {
        get => _query;
        set
        {
            if (SetProperty(ref _query, value)) Reload();
        }
    }

    private int _selectedIndex = -1;
    /// Index into Rows; always a HostRow or -1.
    public int SelectedIndex { get => _selectedIndex; set => SetProperty(ref _selectedIndex, value); }
    public HostRow? Selected => SelectedIndex >= 0 && SelectedIndex < Rows.Count ? Rows[SelectedIndex] as HostRow : null;

    private bool _isRefreshing;
    public bool IsRefreshing { get => _isRefreshing; set => SetProperty(ref _isRefreshing, value); }

    private bool _isEmpty;
    public bool IsEmpty { get => _isEmpty; set => SetProperty(ref _isEmpty, value); }

    private string _emptyText = "";
    public string EmptyText { get => _emptyText; set => SetProperty(ref _emptyText, value); }

    /// Profile whose SSO session expired; null hides the InfoBar.
    private string? _ssoProfile;
    public string? SsoProfile
    {
        get => _ssoProfile;
        set
        {
            if (SetProperty(ref _ssoProfile, value)) OnPropertyChanged(nameof(SsoMessage));
        }
    }
    public string SsoMessage => SsoProfile is null ? "" : string.Format(Strings.Get("SsoExpiredFormat"), SsoProfile);

    private string? _errorMessage;
    /// Last connect or refresh failure; null hides the InfoBar.
    public string? ErrorMessage { get => _errorMessage; set => SetProperty(ref _errorMessage, value); }

    public FlyoutViewModel(CoreBridge core, Action openSettings)
    {
        _core = core;
        _openSettings = openSettings;
        _core.EventReceived += OnCoreEvent;
        Reload();
    }

    /// Called each time the flyout opens.
    public void Opened()
    {
        Reload();
        if (_core.Setting(Settings.RefreshOnOpen) != "false") RefreshCommand.Execute(null);
    }

    public void Reload()
    {
        var keep = Selected?.Host.Id;
        var recent = string.IsNullOrEmpty(Query) ? _core.RecentHosts(RecentLimit) : [];
        var groups = HostGroups.Build(recent, _core.Search(Query, SearchLimit));

        Rows.Clear();
        foreach (var (kind, hosts) in groups)
        {
            Rows.Add(new HeaderRow(Strings.Get($"Group{kind}"), Icons.For(kind switch
            {
                HostGroupKind.Recent => IconKey.Recent,
                HostGroupKind.Ec2 => IconKey.HostEc2,
                HostGroupKind.Ssh => IconKey.HostSsh,
                _ => IconKey.HostManual,
            })));
            foreach (var h in hosts) Rows.Add(new HostRow(h));
        }

        var kept = keep is null ? -1 : IndexOf(keep);
        SelectedIndex = kept >= 0 ? kept : HostGroups.Step(Rows.Count, -1, 1, IsHost);
        IsEmpty = Rows.Count == 0;
        EmptyText = Strings.Get(string.IsNullOrEmpty(Query) ? "FlyoutEmptyText" : "FlyoutNoMatchesText");
    }

    private int IndexOf(string id)
    {
        for (var i = 0; i < Rows.Count; i++)
            if (Rows[i] is HostRow r && r.Host.Id == id) return i;
        return -1;
    }

    private bool IsHost(int i) => Rows[i] is HostRow;

    public void Move(int delta) => SelectedIndex = HostGroups.Step(Rows.Count, SelectedIndex, delta, IsHost);

    /// Methods offered by "Connect with…". SSH on an EC2 host works only when it matches an SSH config entry; the core says so if not.
    public static ConnectMethod[] Methods(HostRow row) =>
        row.Host.Kind == HostKind.Ec2 ? [ConnectMethod.SsmShell, ConnectMethod.Ssh] : [ConnectMethod.Ssh];

    /// Null method = the host's default (PLAN §4.6).
    public async Task<bool> Connect(HostRow row, ConnectMethod? method)
    {
        ErrorMessage = null;
        try
        {
            await _core.Connect(row.Host.Id, method);
            Reload(); // Recent changed.
            return true;
        }
        catch (FfiException e)
        {
            ShowError(e, row.Name);
            return false;
        }
    }

    [RelayCommand]
    private void CopyCommand()
    {
        if (Selected is not { } row) return;
        try
        {
            var data = new DataPackage();
            data.SetText(_core.ConnectCommand(row.Host.Id, null));
            Clipboard.SetContent(data);
        }
        catch (FfiException e)
        {
            ShowError(e, row.Name);
        }
    }

    [RelayCommand]
    private async Task Refresh()
    {
        if (IsRefreshing) return;
        IsRefreshing = true;
        try
        {
            // Per-source failures (SSO expired, AWS errors) arrive as CoreEvent.Error.
            await _core.Refresh(await _core.RefreshScope());
        }
        catch (FfiException e)
        {
            ShowError(e, null);
        }
        finally
        {
            IsRefreshing = false;
        }
    }

    [RelayCommand]
    private async Task SignIn()
    {
        if (SsoProfile is not { } profile) return;
        try
        {
            await _core.SsoLogin(profile);
            SsoProfile = null;
            await Refresh();
        }
        catch (FfiException e)
        {
            ShowError(e, null);
        }
    }

    [RelayCommand]
    private void OpenSettings() => _openSettings();

    private void OnCoreEvent(CoreEvent e)
    {
        switch (e)
        {
            case CoreEvent.HostsChanged:
                Reload();
                break;
            case CoreEvent.Error { ErrorValue.Code: "SsoExpired" } err:
                SsoProfile = HostGroups.ProfileOfSource(err.Source);
                break;
            case CoreEvent.Error err:
                ErrorMessage = string.Format(Strings.Get("SourceErrorFormat"), err.Source);
                break;
        }
    }

    // Shell owns the copy (PLAN §7). Core messages may carry paths or AWS text, never secrets, but stay out of the UI.
    private void ShowError(FfiException e, string? host)
    {
        switch (e)
        {
            case FfiException.SsoExpired s:
                SsoProfile = s.@profile;
                return;
            case FfiException.NotReachableViaSsm:
                ErrorMessage = string.Format(Strings.Get("NotReachableViaSsmFormat"), host);
                return;
            case FfiException.MissingBinary m:
                ErrorMessage = string.Format(Strings.Get("MissingBinaryFormat"), m.@binary);
                return;
            case FfiException.AwsConfig:
                ErrorMessage = Strings.Get("AwsConfigErrorText");
                return;
            default:
                ErrorMessage = host is null ? Strings.Get("CoreErrorText") : string.Format(Strings.Get("ConnectFailedFormat"), host);
                return;
        }
    }
}
