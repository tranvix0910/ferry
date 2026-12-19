using CommunityToolkit.Mvvm.ComponentModel;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// Add/edit form for a manual SSH host (issue #33). No WinUI types: the test project links this file.
/// The checks give quick feedback only; the core validates again on save (same rules as connect).
internal sealed partial class ManualHostEditorViewModel : ObservableObject
{
    private const ushort DefaultPort = 22;
    private readonly string _id;

    public ManualHostEditorViewModel(ManualHost? existing)
    {
        _id = existing?.Id ?? "";
        _name = existing?.Name ?? "";
        _hostname = existing?.Hostname ?? "";
        _user = existing?.User ?? "";
        _port = existing is null || existing.Port == DefaultPort ? "" : existing.Port.ToString(System.Globalization.CultureInfo.InvariantCulture);
        _identity = existing?.Identity ?? "";
        Validate();
    }

    public bool IsNew => _id.Length == 0;

    private string _name;
    public string Name { get => _name; set { if (SetProperty(ref _name, value ?? "")) Validate(); } }

    private string _hostname;
    public string Hostname { get => _hostname; set { if (SetProperty(ref _hostname, value ?? "")) Validate(); } }

    private string _user;
    /// Empty = ssh's default user.
    public string User { get => _user; set { if (SetProperty(ref _user, value ?? "")) Validate(); } }

    private string _port;
    /// Empty = 22.
    public string Port { get => _port; set { if (SetProperty(ref _port, value ?? "")) Validate(); } }

    private string _identity;
    /// Empty = ssh's default keys; else an absolute path to a private key file.
    public string Identity { get => _identity; set { if (SetProperty(ref _identity, value ?? "")) Validate(); } }

    private string? _errorKey;
    /// resw key of the first form problem; null when the form can be saved.
    public string? ErrorKey { get => _errorKey; private set { if (SetProperty(ref _errorKey, value)) OnPropertyChanged(nameof(CanSave)); } }
    public bool CanSave => ErrorKey is null;

    /// Field the core rejected on save (FfiException.Invalid), shown until the next edit.
    private string? _saveError;
    public string? SaveError { get => _saveError; set => SetProperty(ref _saveError, value); }

    public ManualHost? Build() => CanSave
        ? new ManualHost(_id, Name.Trim(), Hostname.Trim(), Empty(User), PortValue() ?? DefaultPort, Empty(Identity))
        : null;

    private static string? Empty(string s) => s.Trim() is { Length: > 0 } t ? t : null;

    private ushort? PortValue() => Port.Trim().Length == 0 ? DefaultPort : TunnelInfo.ParsePort(Port);

    private void Validate()
    {
        SaveError = null;
        ErrorKey = Name.Trim().Length == 0 ? "ManualNameRequired"
            // A leading '-' would be read by ssh as an option.
            : Hostname.Trim() is not { Length: > 0 } h || h.StartsWith('-') || h.Any(char.IsWhiteSpace) ? "ManualHostnameInvalid"
            : User.Trim().StartsWith('-') || User.Trim().Any(char.IsWhiteSpace) ? "ManualUserInvalid"
            : PortValue() is null ? "ManualPortInvalid"
            : Empty(Identity) is { } p && !Path.IsPathFullyQualified(p) ? "ManualIdentityInvalid"
            : null;
    }
}
