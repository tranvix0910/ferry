using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Windows.Graphics;

namespace Ferry.App;

/// Borderless acrylic panel shown from the tray icon, anchored above the taskbar's right end.
internal sealed partial class TrayFlyoutWindow : Window
{
    private const int Width = 360, Height = 480, Margin = 12;

    public TrayFlyoutWindow()
    {
        InitializeComponent();
        if (AppWindow.Presenter is OverlappedPresenter p)
        {
            p.SetBorderAndTitleBar(true, false);
            p.IsResizable = false;
            p.IsMaximizable = false;
            p.IsMinimizable = false;
            p.IsAlwaysOnTop = true;
        }
        AppWindow.IsShownInSwitchers = false;
        Activated += (_, e) =>
        {
            if (e.WindowActivationState == WindowActivationState.Deactivated) AppWindow.Hide();
        };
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
        AppWindow.Show();
        Activate();
    }
}
