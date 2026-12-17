using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using uniffi.ferry_ffi;
using Windows.Graphics;
using Windows.System;
using Windows.UI.Core;

namespace Ferry.App;

/// Borderless acrylic panel shown from the tray icon, anchored above the taskbar's right end (issue #22).
/// Keys: Up/Down select, Enter connects, Ctrl+Enter picks the method, Ctrl+C copies the command, Esc hides.
internal sealed partial class TrayFlyoutWindow : Window
{
    private const int Width = 380, Height = 520, Margin = 12;

    public FlyoutViewModel ViewModel { get; }
    private readonly Action _quit;

    public TrayFlyoutWindow(CoreBridge core, Action openSettings, Action quit)
    {
        _quit = quit;
        ViewModel = new FlyoutViewModel(core, () =>
        {
            AppWindow.Hide();
            openSettings();
        });
        InitializeComponent();
        Title = Strings.Get("AppDisplayName");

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
        ViewModel.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName == nameof(FlyoutViewModel.SelectedIndex)) SyncSelection();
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
        ViewModel.Query = "";
        ViewModel.Opened();
        AppWindow.Show();
        Activate();
        SearchBox.Focus(FocusState.Programmatic);
    }

    // x:Bind helper: InfoBar.IsOpen from a nullable message.
    public static bool IsSet(string? value) => !string.IsNullOrEmpty(value);

    private void OnSearchTextChanged(AutoSuggestBox sender, AutoSuggestBoxTextChangedEventArgs args)
    {
        if (args.Reason == AutoSuggestionBoxTextChangeReason.UserInput) ViewModel.Query = sender.Text;
    }

    // Focus stays in the search box; it drives the list.
    private async void OnSearchKeyDown(object sender, KeyRoutedEventArgs e)
    {
        var ctrl = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control).HasFlag(CoreVirtualKeyStates.Down);
        switch (e.Key)
        {
            case VirtualKey.Down:
                ViewModel.Move(1);
                break;
            case VirtualKey.Up:
                ViewModel.Move(-1);
                break;
            case VirtualKey.Enter when ctrl:
                if (ViewModel.Selected is { } row) ShowConnectWith(row);
                break;
            case VirtualKey.Enter:
                if (ViewModel.Selected is { } r) await Connect(r, null);
                break;
            // Ctrl+C copies the host command only when no search text is selected, so normal copy still works.
            case VirtualKey.C when ctrl && SearchBoxSelectionEmpty():
                ViewModel.CopyCommandCommand.Execute(null);
                break;
            case VirtualKey.Escape:
                AppWindow.Hide();
                break;
            default:
                return;
        }
        e.Handled = true;
    }

    private bool SearchBoxSelectionEmpty() =>
        FindTextBox(SearchBox) is not { } box || box.SelectionLength == 0;

    private static TextBox? FindTextBox(DependencyObject parent)
    {
        for (var i = 0; i < Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChildrenCount(parent); i++)
        {
            var child = Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChild(parent, i);
            if (child is TextBox box) return box;
            if (FindTextBox(child) is { } found) return found;
        }
        return null;
    }

    private async void OnItemInvoked(ItemsView sender, ItemsViewItemInvokedEventArgs e)
    {
        if (e.InvokedItem is HostRow row) await Connect(row, null);
    }

    private void OnSelectionChanged(ItemsView sender, ItemsViewSelectionChangedEventArgs e)
    {
        // Mouse selection flows back into the view model; headers are disabled, so SelectedItem is a host.
        if (sender.SelectedItem is HostRow row) ViewModel.SelectedIndex = ViewModel.Rows.IndexOf(row);
    }

    private void SyncSelection()
    {
        var i = ViewModel.SelectedIndex;
        if (i < 0 || i >= ViewModel.Rows.Count)
        {
            HostList.DeselectAll();
            return;
        }
        HostList.Select(i);
        HostList.StartBringItemIntoView(i, new BringIntoViewOptions());
    }

    private async Task Connect(HostRow row, ConnectMethod? method)
    {
        if (await ViewModel.Connect(row, method)) AppWindow.Hide();
    }

    private void ShowConnectWith(HostRow row)
    {
        var menu = new MenuFlyout();
        foreach (var method in FlyoutViewModel.Methods(row))
        {
            var m = method;
            var item = new MenuFlyoutItem
            {
                Text = Strings.Get(m == ConnectMethod.SsmShell ? "ConnectWithSsm" : "ConnectWithSsh"),
                Icon = new FluentIcons.WinUI.FluentIcon
                {
                    Icon = m == ConnectMethod.SsmShell ? FluentIcons.Common.Icon.Cloud : FluentIcons.Common.Icon.WindowConsole,
                },
            };
            item.Click += async (_, _) => await Connect(row, m);
            menu.Items.Add(item);
        }
        var copy = new MenuFlyoutItem
        {
            Text = Strings.Get("CopyCommand"),
            Icon = new FluentIcons.WinUI.FluentIcon { Icon = FluentIcons.Common.Icon.Copy },
            Command = ViewModel.CopyCommandCommand,
        };
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(copy);

        // shortcut: anchored under the search box; ItemsView exposes no row element to anchor to the selected host.
        menu.ShowAt(SearchBox, new FlyoutShowOptions { Placement = FlyoutPlacementMode.BottomEdgeAlignedLeft });
    }

    private void OnErrorClosed(InfoBar sender, InfoBarClosedEventArgs args) => ViewModel.ErrorMessage = null;

    private void OnQuitClick(object sender, RoutedEventArgs e) => _quit();
}
