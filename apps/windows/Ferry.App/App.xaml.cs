using CommunityToolkit.Mvvm.Input;
using Ferry.App.Services;
using Ferry.App.ViewModels;
using H.NotifyIcon;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.Win32;

namespace Ferry.App;

public partial class App : Application
{
    private CoreBridge? _core;
    private MainWindow? _main;
    private TrayFlyoutWindow? _flyout;
    private QuickSearchWindow? _quickSearch;
    private HotkeyService? _hotkey;
    private SettingsWindow? _settings;
    private TerminalWindow? _terminal;
    private TaskbarIcon? _tray;
    private TunnelsViewModel? _tunnels;
    private Notifications? _notifications;
    private NetworkWatcher? _network;
    private Windows.UI.ViewManagement.UISettings? _ui;

    public App()
    {
        UnhandledException += (_, e) => Program.WriteCrashLog(e.Exception);
        InitializeComponent();
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        var dispatcher = DispatcherQueue.GetForCurrentThread();
        _core = new CoreBridge(dispatcher);
        _tunnels = new TunnelsViewModel(_core);
        _main = new MainWindow(_core, _tunnels, ShowSettings);
        _flyout = new TrayFlyoutWindow(_core, _tunnels, ShowSettings, ShowTunnels, Quit);
        _quickSearch = new QuickSearchWindow(_core, ShowSettings);
        _tray = CreateTray();

        // Tray glyph follows tunnel state and the taskbar theme (light/dark).
        _tunnels.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName == nameof(TunnelsViewModel.Tray)) UpdateTrayIcon();
        };
        _ui = new Windows.UI.ViewManagement.UISettings();
        _ui.ColorValuesChanged += (_, _) => dispatcher.TryEnqueue(UpdateTrayIcon);

        _notifications = new Notifications(dispatcher);
        _notifications.Invoked += OnNotificationInvoked;
        _tunnels.Notice += OnTunnelNotice;
        _core.EventReceived += OnCoreEvent;
        _core.TerminalTabRequested += (title, argv) => Terminal().OpenConnect(title, argv);
        _network = new NetworkWatcher(_core);

        // The main window lives (hidden) until Quit, so its HWND receives WM_HOTKEY.
        _hotkey = new HotkeyService(WinRT.Interop.WindowNative.GetWindowHandle(_main));
        _hotkey.Pressed += () => _quickSearch.Toggle();
        // A taken shortcut is reported in Settings, where it can be changed.
        _hotkey.Register(Hotkey.FromSetting(_core.Setting(Settings.QuickSearchHotkey)));

        // The Run entry passes --background so a login start stays in the tray.
        if (!Environment.GetCommandLineArgs().Contains(Startup.BackgroundArg)) _main.Show();
    }

    private TaskbarIcon CreateTray()
    {
        var menu = new MenuFlyout();
        menu.Items.Add(new MenuFlyoutItem { Text = Strings.Get("TrayOpen"), Command = new RelayCommand(ShowMain) });
        menu.Items.Add(new MenuFlyoutItem { Text = Strings.Get("TrayTerminal"), Command = new RelayCommand(() => Terminal().ShowWindow()) });
        menu.Items.Add(new MenuFlyoutItem { Text = Strings.Get("TraySettings"), Command = new RelayCommand(ShowSettings) });
        menu.Items.Add(new MenuFlyoutItem { Text = Strings.Get("TrayQuit"), Command = new RelayCommand(Quit) });

        var tray = new TaskbarIcon
        {
            ToolTipText = Strings.Get("TrayTooltip"),
            Icon = TrayIcon(),
            ContextFlyout = menu,
            NoLeftClickDelay = true,
            LeftClickCommand = new RelayCommand(() => _flyout?.Toggle()),
        };
        tray.ForceCreate();
        return tray;
    }

    // The taskbar follows the system theme, not the app theme.
    private static bool LightTaskbar() =>
        Registry.GetValue(@"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "SystemUsesLightTheme", 0) is int and not 0;

    // .ico per theme and state (16-32 px frames); the shell picks the frame for the small-icon size and DPI.
    private System.Drawing.Icon TrayIcon()
    {
        var size = (int)Windows.Win32.PInvoke.GetSystemMetrics(Windows.Win32.UI.WindowsAndMessaging.SYSTEM_METRICS_INDEX.SM_CXSMICON);
        return new(Path.Combine(AppContext.BaseDirectory, "Assets",
            TunnelInfo.TrayIconFile(LightTaskbar(), _tunnels?.Tray ?? TrayState.Idle)), size, size);
    }

    private void UpdateTrayIcon()
    {
        if (_tray is null) return;
        var old = _tray.Icon;
        _tray.Icon = TrayIcon();
        old?.Dispose();
    }

    private void OnTunnelNotice(TunnelNotice notice, uniffi.ferry_ffi.TunnelView view)
    {
        var name = view.Preset.Name;
        if (notice == TunnelNotice.Failed)
        {
            var detail = view.Status is uniffi.ferry_ffi.TunnelStatus.Failed f ? Strings.Get(TunnelInfo.StatusKey(f)) : "";
            _notifications?.Show(string.Format(Strings.Get("NotifyTunnelFailedFormat"), name), detail,
                Strings.Get("NotifyOpenTunnels"), (Notifications.ActionKey, Notifications.OpenTunnels));
        }
        else if (notice == TunnelNotice.Reconnected)
        {
            _notifications?.Show(string.Format(Strings.Get("NotifyTunnelReconnectedFormat"), name), TunnelInfo.Route(view.Preset),
                Strings.Get("NotifyOpenTunnels"), (Notifications.ActionKey, Notifications.OpenTunnels));
        }
    }

    private void OnCoreEvent(uniffi.ferry_ffi.CoreEvent e)
    {
        // Device flow sign-in (issue #34): show the code over the main window, whichever surface started it.
        if (e is uniffi.ferry_ffi.CoreEvent.DeviceCode code && _main is not null && _core is not null)
        {
            _main.Show();
            _ = Dialogs.DeviceCode(_main.Content.XamlRoot, _core, code);
            return;
        }
        // The core sends one SsoExpiring per token and expiry.
        if (e is uniffi.ferry_ffi.CoreEvent.SsoExpiring s)
            _notifications?.Show(string.Format(Strings.Get("NotifySsoExpiringFormat"), s.Profile),
                string.Format(Strings.Get("NotifySsoExpiringText"), s.MinutesLeft), Strings.Get("NotifySignIn"),
                (Notifications.ActionKey, Notifications.SignIn), (Notifications.ProfileKey, s.Profile));
    }

    private async void OnNotificationInvoked(IDictionary<string, string> args)
    {
        if (!args.TryGetValue(Notifications.ActionKey, out var action)) return;
        if (action == Notifications.OpenTunnels) ShowTunnels();
        else if (action == Notifications.SignIn && args.TryGetValue(Notifications.ProfileKey, out var profile) && _core is not null)
        {
            try
            {
                await _core.SsoLogin(profile);
            }
            catch (uniffi.ferry_ffi.FfiException)
            {
                // The browser flow failed or was cancelled; the next refresh or tunnel failure reports it in the UI.
            }
        }
    }

    private void ShowMain() => _main?.Show();

    private void ShowTunnels() => _main?.ShowTunnels();

    // Closing the terminal window ends its sessions; the next open starts a new one.
    private TerminalWindow Terminal() => _terminal is { IsClosed: false } t ? t : _terminal = new TerminalWindow(_core!);

    private void ShowSettings() => (_settings ??= new SettingsWindow(_core!, _hotkey!)).Show();

    private async void Quit()
    {
        _tray?.Dispose();
        _hotkey?.Dispose();
        _network?.Dispose();
        _notifications?.Dispose();
        // Closing the window disposes every tab, which ends its pseudo console and process.
        if (_terminal is { IsClosed: false }) _terminal.Close();
        // Let an in-flight refresh finish writing the cache before the core goes away.
        if (_core is not null) await _core.Shutdown();
        _core?.Dispose();
        Exit();
    }
}
