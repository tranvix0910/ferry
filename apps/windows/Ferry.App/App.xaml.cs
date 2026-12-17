using CommunityToolkit.Mvvm.Input;
using Ferry.App.Services;
using H.NotifyIcon;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.Win32;

namespace Ferry.App;

public partial class App : Application
{
    private CoreBridge? _core;
    private MainWindow? _main;
    private TrayFlyoutWindow? _flyout;
    private SettingsWindow? _settings;
    private TaskbarIcon? _tray;

    public App() => InitializeComponent();

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        _core = new CoreBridge(DispatcherQueue.GetForCurrentThread());
        _main = new MainWindow(_core);
        _flyout = new TrayFlyoutWindow(_core, ShowSettings, Quit);
        _tray = CreateTray();
        // The Run entry passes --background so a login start stays in the tray.
        if (!Environment.GetCommandLineArgs().Contains(Startup.BackgroundArg)) _main.Activate();
    }

    private TaskbarIcon CreateTray()
    {
        var menu = new MenuFlyout();
        menu.Items.Add(new MenuFlyoutItem { Text = Strings.Get("TrayOpen"), Command = new RelayCommand(ShowMain) });
        menu.Items.Add(new MenuFlyoutItem { Text = Strings.Get("TraySettings"), Command = new RelayCommand(ShowSettings) });
        menu.Items.Add(new MenuFlyoutItem { Text = Strings.Get("TrayQuit"), Command = new RelayCommand(Quit) });

        var tray = new TaskbarIcon
        {
            ToolTipText = Strings.Get("TrayTooltip"),
            IconSource = new BitmapImage(new Uri($"ms-appx:///Assets/tray-{TaskbarTheme()}-theme-32.png")),
            ContextFlyout = menu,
            NoLeftClickDelay = true,
            LeftClickCommand = new RelayCommand(() => _flyout?.Toggle()),
        };
        tray.ForceCreate();
        return tray;
    }

    // The taskbar follows the system theme, not the app theme.
    // shortcut: read once at launch; listen for theme changes (UISettings.ColorValuesChanged) when the tray gets state icons.
    private static string TaskbarTheme() =>
        Registry.GetValue(@"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "SystemUsesLightTheme", 0) is int and not 0 ? "light" : "dark";

    private void ShowMain()
    {
        _main?.AppWindow.Show();
        _main?.Activate();
    }

    private void ShowSettings() => (_settings ??= new SettingsWindow(_core!)).Show();

    private async void Quit()
    {
        _tray?.Dispose();
        // Let an in-flight refresh finish writing the cache before the core goes away.
        if (_core is not null) await _core.Shutdown();
        _core?.Dispose();
        Exit();
    }
}
