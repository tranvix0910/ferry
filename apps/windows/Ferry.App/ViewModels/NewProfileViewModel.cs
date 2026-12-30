using CommunityToolkit.Mvvm.ComponentModel;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// "New profile" form: SSO or access key (terminal toolbar, Settings > AWS). No WinUI types: the test project links this file.
/// The checks give quick feedback only; the core validates again and writes the AWS files (backup first).
/// The secret access key is only held here until Save; it is never logged or shown.
internal sealed partial class NewProfileViewModel : ObservableObject
{
    private readonly Func<string, string> _text;

    /// `text` looks up resw copy (Strings.Get in the app).
    public NewProfileViewModel(Func<string, string> text)
    {
        _text = text;
        Validate();
    }

    private bool _isSso = true;
    public bool IsSso { get => _isSso; set { if (SetProperty(ref _isSso, value)) Validate(); } }

    private string _name = "";
    public string Name { get => _name; set { if (SetProperty(ref _name, value ?? "")) Validate(); } }

    private string _startUrl = "";
    public string StartUrl { get => _startUrl; set { if (SetProperty(ref _startUrl, value ?? "")) Validate(); } }

    private string _ssoRegion = "";
    public string SsoRegion { get => _ssoRegion; set { if (SetProperty(ref _ssoRegion, value ?? "")) Validate(); } }

    private string _accountId = "";
    public string AccountId { get => _accountId; set { if (SetProperty(ref _accountId, value ?? "")) Validate(); } }

    private string _roleName = "";
    public string RoleName { get => _roleName; set { if (SetProperty(ref _roleName, value ?? "")) Validate(); } }

    private string _accessKeyId = "";
    public string AccessKeyId { get => _accessKeyId; set { if (SetProperty(ref _accessKeyId, value ?? "")) Validate(); } }

    private string _secretAccessKey = "";
    public string SecretAccessKey { get => _secretAccessKey; set { if (SetProperty(ref _secretAccessKey, value ?? "")) Validate(); } }

    private string _sessionToken = "";
    /// Only for temporary keys (ASIA…).
    public string SessionToken { get => _sessionToken; set { if (SetProperty(ref _sessionToken, value ?? "")) Validate(); } }

    private string _region = "";
    /// Optional default region.
    public string Region { get => _region; set { if (SetProperty(ref _region, value ?? "")) Validate(); } }

    private string? _errorKey;
    /// resw key of the first form problem; null when the form can be saved.
    public string? ErrorKey { get => _errorKey; private set { if (SetProperty(ref _errorKey, value)) OnPropertyChanged(nameof(CanSave)); } }
    public bool CanSave => ErrorKey is null;

    private string? _saveError;
    /// Why the core refused the last save, shown until the next edit.
    public string? SaveError { get => _saveError; set => SetProperty(ref _saveError, value); }

    /// Calls the matching FerryCore create method. False keeps the dialog open with SaveError set.
    public bool Save(Action<SsoProfileInput> createSso, Action<KeyProfileInput> createKey)
    {
        if (!CanSave) return false;
        var region = Region.Trim() is { Length: > 0 } r ? r : null;
        try
        {
            if (IsSso) createSso(new SsoProfileInput(Name.Trim(), StartUrl.Trim(), SsoRegion.Trim(), AccountId.Trim(), RoleName.Trim(), region));
            else createKey(new KeyProfileInput(Name.Trim(), AccessKeyId.Trim(), SecretAccessKey.Trim(), SessionToken.Trim() is { Length: > 0 } t ? t : null, region));
            return true;
        }
        catch (FfiException.Invalid e)
        {
            // Field name only: the core hides a bad secret, and other values are what the user just typed.
            SaveError = string.Format(_text("ProfileSaveInvalidFormat"), e.@field);
        }
        catch (FfiException.AwsConfig)
        {
            SaveError = _text("ProfileSaveConfigText");
        }
        catch (FfiException)
        {
            SaveError = _text("CoreErrorText");
        }
        return false;
    }

    private void Validate()
    {
        SaveError = null;
        var name = Name.Trim();
        ErrorKey = name.Length == 0 || name.Any(char.IsWhiteSpace) || name.StartsWith('-') ? "ProfileNameInvalid"
            : IsSso && !StartUrl.Trim().StartsWith("https://", StringComparison.OrdinalIgnoreCase) ? "ProfileStartUrlInvalid"
            : IsSso && SsoRegion.Trim().Length == 0 ? "ProfileSsoRegionRequired"
            : IsSso && !(AccountId.Trim() is { Length: 12 } a && a.All(char.IsAsciiDigit)) ? "ProfileAccountIdInvalid"
            : IsSso && RoleName.Trim().Length == 0 ? "ProfileRoleRequired"
            : !IsSso && AccessKeyId.Trim().Length == 0 ? "ProfileAccessKeyRequired"
            : !IsSso && SecretAccessKey.Trim().Length == 0 ? "ProfileSecretRequired"
            : null;
    }
}
