using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;

namespace Ferry.App;

/// Borderless, always-on-top, hidden from Alt+Tab, hides when it loses focus. Tray flyout and Quick Search.
internal static class PopupWindow
{
    public static void Configure(Window window)
    {
        if (window.AppWindow.Presenter is OverlappedPresenter p)
        {
            p.SetBorderAndTitleBar(true, false);
            p.IsResizable = false;
            p.IsMaximizable = false;
            p.IsMinimizable = false;
            p.IsAlwaysOnTop = true;
        }
        window.AppWindow.IsShownInSwitchers = false;
        window.Activated += (_, e) =>
        {
            if (e.WindowActivationState == WindowActivationState.Deactivated) window.AppWindow.Hide();
        };
    }
}
