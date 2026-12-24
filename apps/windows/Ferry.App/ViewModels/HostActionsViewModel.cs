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

    /// Only EC2 hosts have SSH settings. A failed read returns false so Connect shows the core's error instead.
    public bool NeedsSshSettings(HostRow row, ConnectMethod? method)
    {
        if (row.Host.Kind != HostKind.Ec2) return false;
        try
        {
            var defaultMethod = method is null ? Core.HostDetail(row.Host.Id)?.DefaultMethod : null;
            return HostFilters.NeedsSshSettings(method, defaultMethod, Core.SshSettings(row.Host.Id).Saved);
        }
        catch (FfiException)
        {
            return false;
        }
    }

    public SshSettings? SshSettings(HostRow row)
    {
        ErrorMessage = null;
        try
        {
            return Core.SshSettings(row.Host.Id);
        }
        catch (FfiException e)
        {
            ShowError(e, row.Name);
            return null;
        }
    }

    public void SetSshSettings(HostRow row, string user, SshAuth auth, string? identityFile) =>
        Core.SetSshSettings(row.Host.Id, user, auth, identityFile);

    /// Null method = the host's default (PLAN §4.6).
    public async Task<bool> Connect(HostRow row, ConnectMethod? method)
    {
        ErrorMessage = null;
        try
        {
            if (Settings.UsesBuiltinTerminal(Core.Setting(Settings.Terminal)))
                Core.OpenTerminalTab(row.Name, Core.ConnectArgv(row.Host.Id, method));
            else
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

    /// Ctrl+D: star or unstar the selected host. The core reorders search and sends HostsChanged.
    [RelayCommand]
    private void ToggleFavorite()
    {
        if (Selected is not { } row) return;
        try
        {
            Core.ToggleFavorite(row.Host.Id);
        }
        catch (FfiException e)
        {
            ShowError(e, null);
        }
    }

    /// Setting "read_only" = "true" hides power actions (PLAN §8.4); the core refuses them too.
    public bool IsReadOnly => Core.Setting(Settings.ReadOnly) == "true";

    /// Step one of a power action: the core returns what the dialog shows and a one-time token. Null on failure.
    public PowerPlan? PlanPower(HostRow row, PowerAction action)
    {
        ErrorMessage = null;
        try
        {
            return Core.PowerPlan(row.Host.Id, action);
        }
        catch (FfiException e)
        {
            ShowError(e, row.Name);
            return null;
        }
    }

    /// Step two, after the user confirmed. `typed` is the name typed for production hosts.
    public async Task<bool> ExecutePower(PowerPlan plan, string? typed)
    {
        try
        {
            await Core.PowerExecute(plan.PlanToken, plan.RequiresTypedName ? typed : null);
            await Refresh(); // Show the new state.
            return true;
        }
        catch (FfiException e)
        {
            ErrorMessage = e is FfiException.Invalid
                ? Strings.Get("PowerRefusedText")
                : string.Format(Strings.Get("PowerFailedFormat"), plan.HostName);
            return false;
        }
    }

    public string? ConsoleUrl(HostRow row) => Core.ConsoleUrl(row.Host.Id) is { } u && HostFilters.IsHttps(u) ? u : null;

    public Group[] Groups() => Core.Groups();

    /// Adds or removes the host; a new group is created first when `newGroupName` is set.
    public void SetGroupMember(HostRow row, string? groupId, bool member, string? newGroupName = null)
    {
        try
        {
            groupId ??= Core.CreateGroup(newGroupName!.Trim()).Id;
            Core.SetGroupMember(groupId, row.Host.Id, member);
            Reload();
        }
        catch (FfiException e)
        {
            ShowError(e, null);
        }
    }

    public void RenameGroup(string id, string name) => Library(() => Core.RenameGroup(id, name.Trim()));
    public void DeleteGroup(string id) => Library(() => Core.DeleteGroup(id));
    public void DeleteManualHost(HostRow row) => Library(() => Core.DeleteManualHost(row.Host.Id));
    public ManualHost? ManualHost(HostRow row) => row.Host.Kind == HostKind.Manual ? Core.ManualHost(row.Host.Id) : null;

    /// False keeps the dialog open with the core's reason in SaveError.
    public bool SaveManualHost(ManualHostEditorViewModel editor)
    {
        if (editor.Build() is not { } host) return false;
        try
        {
            Core.SaveManualHost(host);
            return true;
        }
        catch (FfiException.Invalid e)
        {
            editor.SaveError = string.Format(Strings.Get("ManualSaveInvalidFormat"), e.@field);
            return false;
        }
        catch (FfiException)
        {
            editor.SaveError = Strings.Get("CoreErrorText");
            return false;
        }
    }

    private void Library(Action change)
    {
        try
        {
            change();
            Reload();
        }
        catch (FfiException e)
        {
            ShowError(e, null);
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
