using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Ferry.App.Services;
using uniffi.ferry_ffi;
using Windows.ApplicationModel.DataTransfer;

namespace Ferry.App.ViewModels;

/// Connect, copy command, refresh and SSO sign-in, shared by the tray flyout, Quick Search and the main window.
internal abstract partial class HostActionsViewModel : ObservableObject
{
    protected readonly CoreBridge Core;

    protected HostActionsViewModel(CoreBridge core)
    {
        Core = core;
        Core.EventReceived += OnCoreEvent;
    }

    /// The host Enter, Ctrl+Enter and Ctrl+C act on.
    public abstract HostRow? Selected { get; }

    /// Rebuilds the list from the core cache.
    public abstract void Reload();

    // Plain SetProperty: field-based [ObservableProperty] is not WinRT/AOT-safe (MVVMTK0045) and partial properties need C# 13.
    private bool _isRefreshing;
    public bool IsRefreshing { get => _isRefreshing; set => SetProperty(ref _isRefreshing, value); }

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

    /// Methods offered by "Connect with…". SSH on an EC2 host works only when it matches an SSH config entry; the core says so if not.
    public static ConnectMethod[] Methods(HostRow row) =>
        row.Host.Kind == HostKind.Ec2 ? [ConnectMethod.SsmShell, ConnectMethod.Ssh] : [ConnectMethod.Ssh];

    /// Null method = the host's default (PLAN §4.6).
    public async Task<bool> Connect(HostRow row, ConnectMethod? method)
    {
        ErrorMessage = null;
        try
        {
            await Core.Connect(row.Host.Id, method);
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
            data.SetText(Core.ConnectCommand(row.Host.Id, null));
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
            await Core.Refresh(await Core.RefreshScope());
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
            await Core.SsoLogin(profile);
            SsoProfile = null;
            await Refresh();
        }
        catch (FfiException e)
        {
            ShowError(e, null);
        }
    }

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
