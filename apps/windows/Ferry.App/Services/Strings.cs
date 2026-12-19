using Microsoft.Windows.ApplicationModel.Resources;

namespace Ferry.App.Services;

/// Code-side access to Strings/en-US/Resources.resw. XAML uses x:Uid.
internal static class Strings
{
    // shortcut: assumes the unpackaged build emits resources.pri next to Ferry.exe (MRT Core default); verify on Windows.
    private static readonly ResourceLoader Loader = new();

    public static string Get(string key) => Loader.GetString(key);
}
