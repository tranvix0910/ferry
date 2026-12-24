using CommunityToolkit.Mvvm.ComponentModel;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// "SSH Settings…" form for one EC2 host (SSH over SSM). No WinUI types: the test project links this file.
/// The core checks the user and the key file again; passwords are typed in the terminal and never reach Ferry.
internal sealed partial class SshSettingsViewModel : ObservableObject
{
    /// Order of the Authentication choices in the dialog.
    public static readonly SshAuth[] Auths = [SshAuth.Default, SshAuth.Key, SshAuth.Password];

    private readonly Func<string, string> _text;

    /// `text` looks up resw copy (Strings.Get in the app).
    public SshSettingsViewModel(SshSettings current, Func<string, string> text)
    {
        _text = text;
        _user = current.User;
        _auth = current.Auth;
        _identityFile = current.IdentityFile ?? "";
    }

    private string _user;
    public string User { get => _user; set { if (SetProperty(ref _user, value ?? "")) Changed(); } }

    private SshAuth _auth;
    public SshAuth Auth
    {
        get => _auth;
        set
        {
            if (!SetProperty(ref _auth, value)) return;
            OnPropertyChanged(nameof(IsKey));
            Changed();
        }
    }
    public bool IsKey => Auth == SshAuth.Key;

    private string _identityFile;
    public string IdentityFile { get => _identityFile; set { if (SetProperty(ref _identityFile, value ?? "")) Changed(); } }

    public bool CanSave => User.Trim().Length > 0 && (!IsKey || IdentityFile.Trim().Length > 0);

    private string? _saveError;
    /// Why the core refused the last save, shown until the next edit.
    public string? SaveError { get => _saveError; set => SetProperty(ref _saveError, value); }

    /// Calls FerryCore.SetSshSettings with (user, auth, identity file). False keeps the dialog open with SaveError set.
    public bool Save(Action<string, SshAuth, string?> set)
    {
        if (!CanSave) return false;
        try
        {
            set(User.Trim(), Auth, IsKey ? IdentityFile.Trim() : null);
            return true;
        }
        catch (FfiException.Invalid e)
        {
            SaveError = string.Format(_text("SshSaveInvalidFormat"), e.@field);
        }
        catch (FfiException)
        {
            SaveError = _text("CoreErrorText");
        }
        return false;
    }

    private void Changed()
    {
        SaveError = null;
        OnPropertyChanged(nameof(CanSave));
    }
}
