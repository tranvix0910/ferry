using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Windows.Graphics;
using Windows.Win32;

namespace Ferry.App;

/// Floating acrylic search opened by the global hotkey, centered on the active monitor (issue #28).
/// Same search view and view model type as the tray flyout; its own instance so each keeps its query and selection.
internal sealed partial class QuickSearchWindow : Window
{
    private const int Width = 640, Height = 440;

    public FlyoutViewModel ViewModel { get; }
    private readonly HostSearchView _search;

    public QuickSearchWindow(CoreBridge core, Action openSettings)
    {
        ViewModel = new FlyoutViewModel(core, () =>
        {
            AppWindow.Hide();
            openSettings();
        });
        InitializeComponent();
        _search = new HostSearchView(ViewModel, () => AppWindow.Hide());
        SearchSlot.Child = _search;
        Title = Strings.Get("QuickSearchWindowTitle");
        PopupWindow.Configure(this);
    }

    public void Toggle()
    {
        if (AppWindow.IsVisible)
        {
            AppWindow.Hide();
            return;
        }
        // The active monitor is the one holding the foreground window; fall back to the primary one.
        var foreground = Win32Interop.GetWindowIdFromWindow(PInvoke.GetForegroundWindow());
        var work = DisplayArea.GetFromWindowId(foreground, DisplayAreaFallback.Primary).WorkArea;
        // shortcut: scale from this window's last DPI; on mixed-DPI setups the first open on another monitor may be off a little.
        var scale = PInvoke.GetDpiForWindow(new(WinRT.Interop.WindowNative.GetWindowHandle(this))) / 96.0;
        int w = (int)(Width * scale), h = (int)(Height * scale);
        // A bit above center, like Windows search.
        AppWindow.MoveAndResize(new RectInt32(work.X + (work.Width - w) / 2, work.Y + (work.Height - h) / 3, w, h));
        ViewModel.Opened(refresh: false);
        AppWindow.Show();
        Activate();
        _search.FocusSearch();
    }
}
