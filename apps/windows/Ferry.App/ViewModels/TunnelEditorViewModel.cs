using CommunityToolkit.Mvvm.ComponentModel;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// A host the tunnel can go through, as shown in the editor's picker.
internal sealed record ViaHost(string Id, string Label);

/// Create/edit form for a tunnel preset (issue #27). No WinUI types: the test project links this file.
/// The view formats ErrorKey and PortOwner with Strings.
internal sealed partial class TunnelEditorViewModel : ObservableObject
{
    private readonly string _id;
    // Port the preset holds itself while it runs: not a conflict.
    private readonly ushort? _ownPort;
    private readonly Func<ushort, Task<PortOwner?>> _checkPort;

    public IReadOnlyList<ViaHost> Hosts { get; }
    public bool IsNew => _id.Length == 0;

    /// `checkPort` asks the core who listens on a port (FerryCore.check_port).
    public TunnelEditorViewModel(TunnelView? existing, IReadOnlyList<ViaHost> hosts, Func<ushort, Task<PortOwner?>> checkPort)
    {
        Hosts = hosts;
        _checkPort = checkPort;
        var p = existing?.Preset;
        _id = p?.Id ?? "";
        _name = p?.Name ?? "";
        _viaHostId = p?.ViaHostId;
        _method = p?.Method ?? TunnelMethod.Ssm;
        _localPort = p?.LocalPort.ToString(System.Globalization.CultureInfo.InvariantCulture) ?? "";
        _remoteHost = p?.RemoteHost ?? "";
        _remotePort = p?.RemotePort.ToString(System.Globalization.CultureInfo.InvariantCulture) ?? "";
        _autoReconnect = p?.AutoReconnect ?? true;
        _startOnLaunch = p?.StartOnLaunch ?? false;
        if (existing is { Status: var s } && TunnelInfo.IsOn(s)) _ownPort = p!.LocalPort;
        FixMethod();
        Validate();
    }

    private string _name;
    public string Name { get => _name; set { if (SetProperty(ref _name, value ?? "")) Validate(); } }

    private string? _viaHostId;
    public string? ViaHostId
    {
        get => _viaHostId;
        set
        {
            if (!SetProperty(ref _viaHostId, value)) return;
            OnPropertyChanged(nameof(Methods));
            FixMethod();
            Validate();
        }
    }

    /// Methods the chosen host supports.
    public TunnelMethod[] Methods => _viaHostId is null ? [TunnelMethod.Ssm, TunnelMethod.Ssh] : TunnelInfo.Methods(_viaHostId);

    private TunnelMethod _method;
    public TunnelMethod Method { get => _method; set { if (SetProperty(ref _method, value)) Validate(); } }

    private string _localPort;
    public string LocalPort
    {
        get => _localPort;
        set
        {
            if (!SetProperty(ref _localPort, value ?? "")) return;
            Validate();
            _ = CheckPortAsync();
        }
    }

    private string _remoteHost;
    /// Empty = the via host itself.
    public string RemoteHost { get => _remoteHost; set { if (SetProperty(ref _remoteHost, value ?? "")) Validate(); } }

    private string _remotePort;
    public string RemotePort { get => _remotePort; set { if (SetProperty(ref _remotePort, value ?? "")) Validate(); } }

    private bool _autoReconnect;
    public bool AutoReconnect { get => _autoReconnect; set => SetProperty(ref _autoReconnect, value); }

    private bool _startOnLaunch;
    public bool StartOnLaunch { get => _startOnLaunch; set => SetProperty(ref _startOnLaunch, value); }

    private string? _errorKey;
    /// resw key of the first form problem; null when the form can be saved.
    public string? ErrorKey { get => _errorKey; private set { if (SetProperty(ref _errorKey, value)) OnPropertyChanged(nameof(CanSave)); } }
    public bool CanSave => ErrorKey is null;

    private PortOwner? _portOwner;
    /// Who already listens on LocalPort (live check). Saving stays allowed: the owner may quit before the tunnel starts.
    public PortOwner? PortOwner { get => _portOwner; private set => SetProperty(ref _portOwner, value); }

    /// Field the core rejected on save (FfiException.Invalid), shown until the next edit.
    private string? _saveError;
    public string? SaveError { get => _saveError; set => SetProperty(ref _saveError, value); }

    public TunnelPreset? Build() =>
        TunnelInfo.Build(_id, Name, ViaHostId, Method, LocalPort, RemoteHost, RemotePort, AutoReconnect, StartOnLaunch).Preset;

    /// Runs the first port check for an existing preset; the form calls it once when shown.
    public Task CheckPortAsync() => CheckPortAsync(TunnelInfo.ParsePort(LocalPort));

    private async Task CheckPortAsync(ushort? port)
    {
        if (port is null || port == _ownPort)
        {
            PortOwner = null;
            return;
        }
        var owner = await _checkPort(port.Value);
        // A newer keystroke may have changed the port while the check ran.
        if (TunnelInfo.ParsePort(LocalPort) == port) PortOwner = owner;
    }

    private void FixMethod()
    {
        if (!Methods.Contains(_method)) Method = Methods[0];
    }

    private void Validate()
    {
        SaveError = null;
        ErrorKey = TunnelInfo.Build(_id, Name, ViaHostId, Method, LocalPort, RemoteHost, RemotePort, AutoReconnect, StartOnLaunch).ErrorKey;
    }
}
