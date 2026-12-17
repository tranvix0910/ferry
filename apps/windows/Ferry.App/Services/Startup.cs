using Microsoft.Win32;

namespace Ferry.App.Services;

/// Launch at login through HKCU\...\Run (unpackaged app, PLAN §5.3).
internal static class Startup
{
    /// Passed by the Run entry so a login start goes straight to the tray.
    public const string BackgroundArg = "--background";

    private const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string ValueName = "Ferry";

    public static bool IsEnabled
    {
        get
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunKey);
            return key?.GetValue(ValueName) is string;
        }
    }

    public static void Set(bool enabled)
    {
        using var key = Registry.CurrentUser.CreateSubKey(RunKey);
        // Velopack keeps the exe at a stable path (%LocalAppData%\Ferry\current), so updates keep the entry valid.
        if (enabled) key.SetValue(ValueName, $"\"{Environment.ProcessPath}\" {BackgroundArg}");
        else key.DeleteValue(ValueName, throwOnMissingValue: false);
    }
}
