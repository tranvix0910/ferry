using Microsoft.Windows.ApplicationModel.Resources;

namespace Ferry.App.Services;

/// Code-side access to Strings/en-US/Resources.resw. XAML uses x:Uid.
internal static class Strings
{
    // MRT Core loads Ferry.pri (unpackaged PRI is named after the assembly) from next to Ferry.exe.
    private static readonly ResourceLoader Loader = new();

    public static string Get(string key) => Loader.GetString(key);
}
