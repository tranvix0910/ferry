using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Velopack;
using Velopack.Sources;

namespace Ferry.App;

/// Custom entry point (DISABLE_XAML_GENERATED_MAIN): Velopack handles install/update/uninstall hooks first.
public static class Program
{
    private const string RepoUrl = "https://github.com/tranvix0910/ferry";

    [STAThread]
    private static void Main()
    {
        // A WinUI app that dies before its first window shows nothing; leave a trace the user can send.
        AppDomain.CurrentDomain.UnhandledException += (_, e) => WriteCrashLog(e.ExceptionObject);
        // Exits the process for Velopack hook invocations; applies an update downloaded by a previous run.
        VelopackApp.Build().Run();
        _ = DownloadUpdateAsync();

        WinRT.ComWrappersSupport.InitializeComWrappers();
        Application.Start(_args =>
        {
            SynchronizationContext.SetSynchronizationContext(
                new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread()));
            _ = new App();
        });
    }

    /// %LOCALAPPDATA%\Ferry\logs\startup-crash.log, next to the core's log files.
    internal static void WriteCrashLog(object error)
    {
        try
        {
            var dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Ferry", "logs");
            Directory.CreateDirectory(dir);
            File.AppendAllText(Path.Combine(dir, "startup-crash.log"), $"{DateTime.Now:O} {error}{Environment.NewLine}");
        }
        catch (Exception)
        {
            // Nothing else to report to.
        }
    }

    // shortcut: silent download, applied on the next start; add a "Restart to update" prompt when users ask.
    private static async Task DownloadUpdateAsync()
    {
        try
        {
            // Channel defaults to the installed one (win-x64 / win-arm64, set by scripts/release/build-windows.ps1).
            var updates = new UpdateManager(new GithubSource(RepoUrl, null, false));
            if (!updates.IsInstalled) return; // dev build run from bin/
            var info = await updates.CheckForUpdatesAsync().ConfigureAwait(false);
            if (info is not null) await updates.DownloadUpdatesAsync(info).ConfigureAwait(false);
        }
        catch (Exception)
        {
            // Offline or GitHub unreachable: try again next start.
        }
    }
}
