using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using uniffi.ferry_ffi;
using Windows.System;
using Windows.UI.Core;

namespace Ferry.App;

/// Keyboard-first host search. Focus stays in the search box; it drives the list.
/// Keys: Up/Down select, Enter connects, Ctrl+Enter picks the method, Ctrl+C copies the command, Ctrl+D stars the host,
/// Esc dismisses.
internal sealed partial class HostSearchView : UserControl
{
    public FlyoutViewModel ViewModel { get; }
    private readonly Action _dismiss;

    /// `dismiss` hides the hosting window: after a connect and on Esc.
    public HostSearchView(FlyoutViewModel viewModel, Action dismiss)
    {
        ViewModel = viewModel;
        _dismiss = dismiss;
        InitializeComponent();
        ViewModel.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName == nameof(FlyoutViewModel.SelectedIndex)) SyncSelection();
        };
    }

    public void FocusSearch() => SearchBox.Focus(FocusState.Programmatic);

    // x:Bind helper: InfoBar.IsOpen from a nullable message.
    public static bool IsSet(string? value) => !string.IsNullOrEmpty(value);

    private void OnSearchTextChanged(AutoSuggestBox sender, AutoSuggestBoxTextChangedEventArgs args)
    {
        if (args.Reason == AutoSuggestionBoxTextChangeReason.UserInput) ViewModel.Query = sender.Text;
    }

    private async void OnSearchKeyDown(object sender, KeyRoutedEventArgs e)
    {
        var ctrl = IsCtrlDown();
        switch (e.Key)
        {
            case VirtualKey.Down:
                ViewModel.Move(1);
                break;
            case VirtualKey.Up:
                ViewModel.Move(-1);
                break;
            case VirtualKey.Enter when ctrl:
                if (ViewModel.Selected is { } row) ShowConnectWith(SearchBox, ViewModel, row, Connect);
                break;
            case VirtualKey.Enter:
                if (ViewModel.Selected is { } r) await Connect(r, null);
                break;
            // Ctrl+C copies the host command only when no search text is selected, so normal copy still works.
            case VirtualKey.C when ctrl && SelectionEmpty(SearchBox):
                ViewModel.CopyCommandCommand.Execute(null);
                break;
            case VirtualKey.D when ctrl:
                ViewModel.ToggleFavoriteCommand.Execute(null);
                break;
            case VirtualKey.Escape:
                _dismiss();
                break;
            default:
                return;
        }
        e.Handled = true;
    }

    public static bool IsCtrlDown() =>
        InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control).HasFlag(CoreVirtualKeyStates.Down);

    public static bool IsShiftDown() =>
        InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(CoreVirtualKeyStates.Down);

    /// True when the text box inside `parent` (an AutoSuggestBox) has no selected text.
    public static bool SelectionEmpty(DependencyObject parent) => FindTextBox(parent) is not { } box || box.SelectionLength == 0;

    private static TextBox? FindTextBox(DependencyObject parent)
    {
        if (parent is TextBox self) return self;
        for (var i = 0; i < Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChildrenCount(parent); i++)
        {
            if (FindTextBox(Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChild(parent, i)) is { } found) return found;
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
        if (await Dialogs.Connect(XamlRoot, ViewModel, row, method)) _dismiss();
    }

    /// "Connect with…" menu, shared with the main window.
    public static void ShowConnectWith(FrameworkElement anchor, HostActionsViewModel vm, HostRow row, Func<HostRow, ConnectMethod?, Task> connect)
    {
        var menu = new MenuFlyout();
        foreach (var method in HostFilters.Methods(row.Host.Kind))
        {
            var m = method;
            var item = new MenuFlyoutItem
            {
                Text = Strings.Get(m switch
                {
                    ConnectMethod.SsmShell => "ConnectWithSsm",
                    ConnectMethod.SshOverSsm => "ConnectWithSshOverSsm",
                    _ => "ConnectWithSsh",
                }),
                Icon = new FluentIcons.WinUI.FluentIcon
                {
                    Icon = m == ConnectMethod.SsmShell ? FluentIcons.Common.Icon.Cloud : FluentIcons.Common.Icon.WindowConsole,
                },
            };
            item.Click += async (_, _) => await connect(row, m);
            menu.Items.Add(item);
        }
        menu.Items.Add(new MenuFlyoutSeparator());
        if (row.Host.Kind == HostKind.Ec2)
        {
            var ssh = new MenuFlyoutItem
            {
                Text = Strings.Get("SshSettingsMenu"),
                Icon = new FluentIcons.WinUI.FluentIcon { Icon = FluentIcons.Common.Icon.Key },
            };
            ssh.Click += async (_, _) => await Dialogs.SshSettings(anchor.XamlRoot, vm, row);
            menu.Items.Add(ssh);
        }
        menu.Items.Add(new MenuFlyoutItem
        {
            Text = Strings.Get("CopyCommand"),
            Icon = new FluentIcons.WinUI.FluentIcon { Icon = FluentIcons.Common.Icon.Copy },
            Command = vm.CopyCommandCommand,
        });

        // shortcut: anchored under the given element; ItemsView exposes no row element to anchor to the selected host.
        menu.ShowAt(anchor, new FlyoutShowOptions { Placement = FlyoutPlacementMode.BottomEdgeAlignedLeft });
    }

    private void OnErrorClosed(InfoBar sender, InfoBarClosedEventArgs args) => ViewModel.ErrorMessage = null;
}
