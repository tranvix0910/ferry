using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using Ferry.App.DesignSystem;
using Ferry.App.Services;
using FluentIcons.Common;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// One preset in the Tunnels page and the tray flyout.
internal sealed partial class TunnelRow(TunnelView view) : ObservableObject
{
    private TunnelView _view = view;
    public TunnelView View
    {
        get => _view;
        set
        {
            if (SetProperty(ref _view, value)) Refresh();
        }
    }

    /// Every displayed value derives from View (and the clock, for uptime); empty name updates all x:Bind bindings.
    public void Refresh() => OnPropertyChanged(string.Empty);

    public string Id => View.Preset.Id;
    public string Name => View.Preset.Name;
    public string Route => TunnelInfo.Route(View.Preset);
    public string MethodText => Strings.Get(View.Preset.Method == TunnelMethod.Ssm ? "TunnelMethodSsm" : "TunnelMethodSsh");
    public bool IsOn => TunnelInfo.IsOn(View.Status);

    /// "Up · 3h 5m", "Reconnecting (attempt 2, in 8s)", "Port in use (postgres.exe)".
    public string StatusText => View.Status switch
    {
        TunnelStatus.Up u => string.Format(Strings.Get("TunnelUpFormat"), TunnelInfo.Uptime(u.SinceUnix, DateTimeOffset.UtcNow.ToUnixTimeSeconds())),
        TunnelStatus.Reconnecting r => string.Format(Strings.Get("TunnelReconnectingFormat"), r.Attempt, r.NextInSecs),
        TunnelStatus.Failed { Kind: "PortInUse" } f => string.Format(Strings.Get("TunnelPortInUseFormat"), f.Detail),
        var s => Strings.Get(TunnelInfo.StatusKey(s)),
    };

    // Status is icon plus text, never color alone.
    public Icon StatusIcon => View.Status switch
    {
        TunnelStatus.Up => Icons.For(IconKey.TunnelUp),
        TunnelStatus.Starting => Icon.Hourglass,
        TunnelStatus.Reconnecting => Icon.ArrowSync,
        TunnelStatus.Failed => Icons.For(IconKey.Error),
        _ => Icons.For(IconKey.TunnelDown),
    };
    public IconVariant StatusVariant => Icons.Variant(View.Status is TunnelStatus.Up);
    public string StatusBrushKey => View.Status switch
    {
        TunnelStatus.Up => "SystemFillColorSuccessBrush",
        TunnelStatus.Reconnecting or TunnelStatus.Starting => "SystemFillColorCautionBrush",
        TunnelStatus.Failed => "SystemFillColorCriticalBrush",
        _ => "TextFillColorTertiaryBrush",
    };
    public Microsoft.UI.Xaml.Media.Brush? StatusBrush =>
        Microsoft.UI.Xaml.Application.Current.Resources.TryGetValue(StatusBrushKey, out var b) ? b as Microsoft.UI.Xaml.Media.Brush : null;

    public string AccessibleName => $"{Name}, {StatusText}";
    public string ToggleName => string.Format(Strings.Get("TunnelToggleFormat"), Name);
    public string EditName => string.Format(Strings.Get("TunnelEditFormat"), Name);
    public string DeleteName => string.Format(Strings.Get("TunnelDeleteFormat"), Name);
}

/// Tunnel presets with live status (issue #27). One instance, shared by the Tunnels page, the tray flyout and the tray icon.
internal sealed partial class TunnelsViewModel : ObservableObject
{
    private readonly CoreBridge _core;
    // Last status per id, to decide notifications.
    private readonly Dictionary<string, TunnelStatus> _last = [];

    public ObservableCollection<TunnelRow> Rows { get; } = [];
    /// Running, retrying or failed tunnels, for the tray flyout.
    public ObservableCollection<TunnelRow> Active { get; } = [];

    private bool _hasActive;
    public bool HasActive { get => _hasActive; private set => SetProperty(ref _hasActive, value); }

    private bool _isEmpty = true;
    public bool IsEmpty { get => _isEmpty; private set => SetProperty(ref _isEmpty, value); }

    private TrayState _tray;
    public TrayState Tray { get => _tray; private set => SetProperty(ref _tray, value); }

    private string? _errorMessage;
    public string? ErrorMessage { get => _errorMessage; set => SetProperty(ref _errorMessage, value); }

    /// A running tunnel failed, or came back after retrying (issue #31).
    public event Action<TunnelNotice, TunnelView>? Notice;

    public TunnelsViewModel(CoreBridge core)
    {
        _core = core;
        _core.EventReceived += OnCoreEvent;
        Reload();
    }

    public void Reload()
    {
        Rows.Clear();
        _last.Clear();
        foreach (var v in _core.Tunnels().OrderBy(v => v.Preset.Name, StringComparer.CurrentCultureIgnoreCase))
        {
            Rows.Add(new TunnelRow(v));
            _last[v.Preset.Id] = v.Status;
        }
        Changed();
    }

    /// Hosts the editor offers, from the core cache.
    public IReadOnlyList<ViaHost> ViaHosts() =>
        _core.Search("", 5000).Select(h => new ViaHost(h.Id, string.IsNullOrEmpty(h.Address) ? h.Name : $"{h.Name} · {h.Address}")).ToList();

    public TunnelEditorViewModel Editor(TunnelRow? row) => new(row?.View, ViaHosts(), port => Task.Run(() => _core.CheckPort(port)));

    /// Saves the form; false keeps the dialog open with SaveError set.
    public bool Save(TunnelEditorViewModel editor)
    {
        if (editor.Build() is not { } preset) return false;
        try
        {
            _core.SaveTunnel(preset);
            Reload();
            return true;
        }
        catch (FfiException.Invalid e)
        {
            editor.SaveError = string.Format(Strings.Get("TunnelInvalidFormat"), e.@field);
        }
        catch (FfiException)
        {
            editor.SaveError = Strings.Get("CoreErrorText");
        }
        return false;
    }

    public async Task Delete(TunnelRow row)
    {
        try
        {
            if (row.IsOn) await _core.StopTunnel(row.Id);
            _core.DeleteTunnel(row.Id);
            Reload();
        }
        catch (FfiException)
        {
            ErrorMessage = Strings.Get("CoreErrorText");
        }
    }

    /// From the ToggleSwitch. Ignores the Toggled echo when a status event flips the switch.
    public async Task Toggle(TunnelRow row, bool on)
    {
        if (on == row.IsOn) return;
        ErrorMessage = null;
        try
        {
            if (on) await _core.StartTunnel(row.Id);
            else await _core.StopTunnel(row.Id);
        }
        catch (FfiException e)
        {
            // Status (e.g. Failed PortInUse) also arrives as TunnelChanged; this explains it.
            ErrorMessage = e switch
            {
                FfiException.SsoExpired s => string.Format(Strings.Get("SsoExpiredFormat"), s.@profile),
                FfiException.MissingBinary m => string.Format(Strings.Get("MissingBinaryFormat"), m.@binary),
                _ => string.Format(Strings.Get("TunnelStartFailedFormat"), row.Name),
            };
        }
        // Snap the switch back to the real status when no status event changed it (e.g. Failed again).
        row.Refresh();
    }

    private void OnCoreEvent(CoreEvent e)
    {
        if (e is not CoreEvent.TunnelChanged { View: var view }) return;
        var id = view.Preset.Id;
        var notice = TunnelInfo.Notice(_last.TryGetValue(id, out var prev) ? prev : null, view.Status);
        _last[id] = view.Status;
        if (Rows.FirstOrDefault(r => r.Id == id) is { } row) row.View = view;
        else Reload(); // Saved elsewhere (CLI or another window).
        Changed();
        if (notice != TunnelNotice.None) Notice?.Invoke(notice, view);
    }

    private void Changed()
    {
        Active.Clear();
        foreach (var r in Rows.Where(r => TunnelInfo.IsActive(r.View.Status))) Active.Add(r);
        HasActive = Active.Count > 0;
        IsEmpty = Rows.Count == 0;
        Tray = TunnelInfo.Tray(Rows.Select(r => r.View.Status));
    }
}
