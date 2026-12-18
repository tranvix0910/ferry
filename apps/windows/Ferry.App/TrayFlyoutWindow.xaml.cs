using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Windows.Graphics;

namespace Ferry.App;

/// Borderless acrylic panel shown from the tray icon, anchored above the taskbar's right end (issue #22).
internal sealed partial class TrayFlyoutWindow : Window
{
    private const int Width = 380, Height = 520, Margin = 12;

    public FlyoutViewModel ViewModel { get; }
    public TunnelsViewModel Tunnels { get; }
    private readonly HostSearchView _search;
    private readonly Action _quit, _openTunnels;

    public TrayFlyoutWindow(CoreBridge core, TunnelsViewModel tunnels, Action openSettings, Action openTunnels, Action quit)
    {
        _quit = quit;
        _openTunnels = openTunnels;
        Tunnels = tunnels;
        ViewModel = new FlyoutViewModel(core, () =>
        {
            AppWindow.Hide();
            openSettings();
        });
        InitializeComponent();
        _search = new HostSearchView(ViewModel, () => AppWindow.Hide());
        SearchSlot.Child = _search;
        Title = Strings.Get("AppDisplayName");
        PopupWindow.Configure(this);
    }

    public void Toggle()
    {
        if (AppWindow.IsVisible)
        {
            AppWindow.Hide();
            return;
        }
        // shortcut: assumes a bottom taskbar with the tray on the right; use Shell_NotifyIconGetRect when that matters.
        var work = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Primary).WorkArea;
        var scale = Content.XamlRoot?.RasterizationScale ?? 1.0;
        int w = (int)(Width * scale), h = (int)(Height * scale), m = (int)(Margin * scale);
        AppWindow.MoveAndResize(new RectInt32(work.X + work.Width - w - m, work.Y + work.Height - h - m, w, h));
        ViewModel.Opened();
        foreach (var r in Tunnels.Active) r.Refresh(); // Uptime text.
        AppWindow.Show();
        Activate();
        _search.FocusSearch();
    }

    private void OnQuitClick(object sender, RoutedEventArgs e) => _quit();

    private void OnManageTunnelsClick(object sender, RoutedEventArgs e)
    {
        AppWindow.Hide();
        _openTunnels();
    }

    private async void OnTunnelToggled(object sender, RoutedEventArgs e)
    {
        if (sender is Microsoft.UI.Xaml.Controls.ToggleSwitch { DataContext: TunnelRow row } t) await Tunnels.Toggle(row, t.IsOn);
    }
}
