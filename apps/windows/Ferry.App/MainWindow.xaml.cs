using Ferry.App.DesignSystem;
using Ferry.App.Services;
using Ferry.App.ViewModels;
using FluentIcons.Common;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using uniffi.ferry_ffi;
using Windows.System;

namespace Ferry.App;

/// Main window (issue #29): sources sidebar, host table, detail pane. Keys per PLAN §5.1:
/// Enter connect, Ctrl+Enter connect with, Ctrl+C copy command, Ctrl+I details, F5 / Ctrl+R refresh, Ctrl+F search,
/// Ctrl+, settings, Ctrl+D favorite, Ctrl+N add host, Shift+F10 / Menu key host actions.
internal sealed partial class MainWindow : Window
{
    private const string HostsTag = "hosts:";

    public MainViewModel ViewModel { get; }
    private readonly Action _openSettings;
    // Set while the sidebar is rebuilt in code, so SelectionChanged doesn't feed back into the view model.
    private bool _syncingNav;

    public MainWindow(CoreBridge core, TunnelsViewModel tunnels, Action openSettings)
    {
        _openSettings = openSettings;
        ViewModel = new MainViewModel(core);
        InitializeComponent();
        TunnelsView.Attach(tunnels);
        Title = Strings.Get("AppDisplayName");
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "ferry.ico"));
        AppWindow.Resize(new Windows.Graphics.SizeInt32(1200, 720));
        if (AppWindow.Presenter is Microsoft.UI.Windowing.OverlappedPresenter p)
        {
            // Below this the fixed table columns start to clip.
            p.PreferredMinimumWidth = 1040;
            p.PreferredMinimumHeight = 480;
        }

        // Window-level shortcuts work wherever focus is; list keys (Enter, Ctrl+C) are handled on the list and search box.
        AddAccelerator(VirtualKey.F5, VirtualKeyModifiers.None, () => ViewModel.RefreshCommand.Execute(null));
        AddAccelerator(VirtualKey.R, VirtualKeyModifiers.Control, () => ViewModel.RefreshCommand.Execute(null));
        AddAccelerator(VirtualKey.I, VirtualKeyModifiers.Control, ToggleDetails);
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () => SearchBox.Focus(FocusState.Keyboard));
        AddAccelerator((VirtualKey)0xBC, VirtualKeyModifiers.Control, _openSettings); // VK_OEM_COMMA
        AddAccelerator(VirtualKey.D, VirtualKeyModifiers.Control, () => ViewModel.ToggleFavoriteCommand.Execute(null));
        AddAccelerator(VirtualKey.N, VirtualKeyModifiers.Control, AddHost);

        BuildNav();
        ViewModel.PropertyChanged += (_, e) =>
        {
            switch (e.PropertyName)
            {
                case nameof(MainViewModel.Sources):
                    BuildNav();
                    break;
                case nameof(MainViewModel.SelectedHost):
                    SyncSelection();
                    break;
            }
        };

        // Closing hides to the tray; Quit in the tray menu exits.
        AppWindow.Closing += (_, e) =>
        {
            e.Cancel = true;
            AppWindow.Hide();
        };
    }

    /// Opens the window on the Tunnels page (tray flyout, notification button).
    public void ShowTunnels()
    {
        Show();
        Nav.SelectedItem = TunnelsItem;
    }

    public void Show()
    {
        AppWindow.Show();
        Activate();
        ViewModel.Reload();
        HostList.Focus(FocusState.Programmatic);
    }

    // x:Bind helpers.
    public static IconVariant Variant(bool active) => Icons.Variant(active);
    public static Visibility VisibleIf(bool value) => value ? Visibility.Visible : Visibility.Collapsed;
    public static Visibility DetailVisible(bool open, HostDetailModel? detail) => VisibleIf(open && detail is not null);

    private void AddAccelerator(VirtualKey key, VirtualKeyModifiers modifiers, Action action)
    {
        var a = new KeyboardAccelerator { Key = key, Modifiers = modifiers };
        a.Invoked += (_, e) =>
        {
            action();
            e.Handled = true;
        };
        Root.KeyboardAccelerators.Add(a);
    }

    // Sidebar: All hosts, Recent, then Sources with counts. Rebuilt only when the set or a count changes.
    private void BuildNav()
    {
        _syncingNav = true;
        Nav.MenuItems.Clear();
        NavigationViewItem? selected = null;
        var headerAdded = false;
        foreach (var s in ViewModel.Sources)
        {
            if (s.Kind is SourceKind.Aws or SourceKind.Ssh or SourceKind.Manual && !headerAdded)
            {
                Nav.MenuItems.Add(new NavigationViewItemHeader { Content = Strings.Get("NavSources") });
                headerAdded = true;
            }
            var title = MainViewModel.SourceTitle(s);
            // Count as quiet trailing text: an InfoBadge would read as a notification.
            var content = new Grid { ColumnSpacing = 8 };
            content.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            content.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            content.Children.Add(new TextBlock { Text = title, TextTrimming = TextTrimming.CharacterEllipsis });
            var count = new TextBlock
            {
                Text = s.Count.ToString(System.Globalization.CultureInfo.CurrentCulture),
                Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["TextFillColorSecondaryBrush"],
                Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
                VerticalAlignment = VerticalAlignment.Center,
            };
            Grid.SetColumn(count, 1);
            content.Children.Add(count);
            var label = string.Format(Strings.Get("NavSourceFormat"), title, s.Count);
            var item = new NavigationViewItem
            {
                Content = content,
                Tag = HostsTag + s.Key,
                Icon = new FluentIcons.WinUI.FluentIcon { Icon = Icons.For(s.Kind switch
                {
                    SourceKind.All => IconKey.Host,
                    SourceKind.Favorites => IconKey.Favorite,
                    SourceKind.Group => IconKey.Group,
                    SourceKind.Recent => IconKey.Recent,
                    SourceKind.Aws => IconKey.HostEc2,
                    SourceKind.Ssh => IconKey.HostSsh,
                    _ => IconKey.HostManual,
                }) },
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
            };
            // The compact pane shows icons only, so the tooltip carries the name.
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(item, label);
            ToolTipService.SetToolTip(item, label);
            if (HostFilters.GroupId(s.Key) is { } gid) item.ContextFlyout = GroupMenu(gid, title);
            if (s.Key == ViewModel.SourceKey) selected = item;
            Nav.MenuItems.Add(item);
        }
        if (TunnelsView.Visibility != Visibility.Visible) Nav.SelectedItem = selected;
        _syncingNav = false;
    }

    // Group sidebar items: right-click, Shift+F10 or the Menu key.
    private MenuFlyout GroupMenu(string id, string name)
    {
        var menu = new MenuFlyout();
        menu.Items.Add(MenuItem("GroupRenameMenu", Icon.Rename, async () =>
        {
            if (await Dialogs.GroupName(Content.XamlRoot, Strings.Get("GroupRenameTitle"), name) is { } n) ViewModel.RenameGroup(id, n);
        }));
        menu.Items.Add(MenuItem("GroupDeleteMenu", Icon.Delete, async () =>
        {
            if (await Dialogs.Confirm(Content.XamlRoot, string.Format(Strings.Get("GroupDeleteTitleFormat"), name),
                    Strings.Get("GroupDeleteText"), Strings.Get("GroupDeleteButton")))
                ViewModel.DeleteGroup(id);
        }));
        return menu;
    }

    private static MenuFlyoutItem MenuItem(string key, Icon icon, Func<Task> action, string? text = null)
    {
        var item = new MenuFlyoutItem { Text = text ?? Strings.Get(key), Icon = new FluentIcons.WinUI.FluentIcon { Icon = icon } };
        item.Click += async (_, _) => await action();
        return item;
    }

    private async void AddHost()
    {
        if (Content.XamlRoot is { } root) await Dialogs.ManualHost(root, ViewModel, null);
    }

    private void OnAddHostClick(object sender, RoutedEventArgs e) => AddHost();

    private void OnMoreClick(object sender, RoutedEventArgs e) => ShowHostMenu((FrameworkElement)sender);

    /// Host actions menu: power (hidden in read-only mode), AWS console, groups, edit/delete for manual hosts.
    private void ShowHostMenu(FrameworkElement anchor)
    {
        if (ViewModel.SelectedHost is not { } row || ViewModel.Detail is not { } detail) return;
        var root = Content.XamlRoot;
        var menu = new MenuFlyout();
        foreach (var action in detail.PowerActions)
        {
            var a = action;
            menu.Items.Add(MenuItem($"Power{a}Menu", a switch
            {
                PowerAction.Start => Icon.Play,
                PowerAction.Stop => Icon.Stop,
                _ => Icon.ArrowClockwise,
            }, () => Dialogs.Power(root, ViewModel, row, a)));
        }
        if (detail.IsEc2 && ViewModel.ConsoleUrl(row) is { } url)
            menu.Items.Add(MenuItem("OpenConsoleMenu", Icons.For(IconKey.Console), () => Dialogs.OpenUrl(url)));
        if (detail.IsEc2) menu.Items.Add(MenuItem("SshSettingsMenu", Icon.Key, () => Dialogs.SshSettings(root, ViewModel, row)));
        if (menu.Items.Count > 0) menu.Items.Add(new MenuFlyoutSeparator());

        var groups = new MenuFlyoutSubItem { Text = Strings.Get("AddToGroupMenu"), Icon = new FluentIcons.WinUI.FluentIcon { Icon = Icons.For(IconKey.Group) } };
        foreach (var g in ViewModel.Groups().OrderBy(g => g.Name, StringComparer.OrdinalIgnoreCase))
        {
            var member = g.HostIds.Contains(row.Host.Id);
            var item = new ToggleMenuFlyoutItem { Text = g.Name, IsChecked = member };
            item.Click += (_, _) => ViewModel.SetGroupMember(row, g.Id, !member);
            groups.Items.Add(item);
        }
        if (groups.Items.Count > 0) groups.Items.Add(new MenuFlyoutSeparator());
        groups.Items.Add(MenuItem("NewGroupMenu", Icon.FolderAdd, async () =>
        {
            if (await Dialogs.GroupName(root, Strings.Get("GroupNewTitle")) is { } n) ViewModel.SetGroupMember(row, null, true, n);
        }));
        menu.Items.Add(groups);

        if (ViewModel.ManualHost(row) is { } manual)
        {
            menu.Items.Add(new MenuFlyoutSeparator());
            menu.Items.Add(MenuItem("ManualEditMenu", Icon.Edit, () => Dialogs.ManualHost(root, ViewModel, manual)));
            menu.Items.Add(MenuItem("ManualDeleteMenu", Icon.Delete, async () =>
            {
                if (await Dialogs.Confirm(root, string.Format(Strings.Get("ManualDeleteTitleFormat"), row.Name),
                        Strings.Get("ManualDeleteText"), Strings.Get("ManualDeleteButton")))
                    ViewModel.DeleteManualHost(row);
            }));
        }
        menu.ShowAt(anchor, new FlyoutShowOptions { Placement = FlyoutPlacementMode.BottomEdgeAlignedLeft });
    }

    private void OnNavSelectionChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        if (_syncingNav || args.SelectedItem is not NavigationViewItem { Tag: string tag }) return;
        var tunnels = tag == "tunnels";
        HostsPane.Visibility = VisibleIf(!tunnels);
        TunnelsView.Visibility = VisibleIf(tunnels);
        if (!tunnels) ViewModel.SourceKey = tag[HostsTag.Length..];
    }

    private void OnSearchTextChanged(AutoSuggestBox sender, AutoSuggestBoxTextChangedEventArgs args)
    {
        if (args.Reason == AutoSuggestionBoxTextChangeReason.UserInput) ViewModel.Query = sender.Text;
    }

    // Shared by the search box and the list, so the keyboard flow works from either.
    private async void OnListKeyDown(object sender, KeyRoutedEventArgs e)
    {
        var ctrl = HostSearchView.IsCtrlDown();
        var inSearch = ReferenceEquals(sender, SearchBox);
        switch (e.Key)
        {
            case VirtualKey.Down when inSearch:
                ViewModel.Move(1);
                break;
            case VirtualKey.Up when inSearch:
                ViewModel.Move(-1);
                break;
            case VirtualKey.Enter when ctrl:
                ShowConnectWith();
                break;
            case VirtualKey.Enter:
                if (ViewModel.SelectedHost is { } r) await Connect(r, null);
                break;
            // In the search box, Ctrl+C copies the host command only when no text is selected.
            case VirtualKey.C when ctrl && (!inSearch || HostSearchView.SelectionEmpty(SearchBox)):
                ViewModel.CopyCommandCommand.Execute(null);
                break;
            // Shift+F10 / Menu key: host actions, anchored like Connect with.
            case VirtualKey.Application:
            case VirtualKey.F10 when HostSearchView.IsShiftDown():
                ShowHostMenu(ViewModel.IsDetailOpen ? MoreButton : SearchBox);
                break;
            case VirtualKey.Escape when inSearch && ViewModel.Query.Length > 0:
                ViewModel.Query = "";
                break;
            default:
                return;
        }
        e.Handled = true;
    }

    private async void OnItemInvoked(ItemsView sender, ItemsViewItemInvokedEventArgs e)
    {
        if (e.InvokedItem is HostRow row) await Connect(row, null);
    }

    private void OnSelectionChanged(ItemsView sender, ItemsViewSelectionChangedEventArgs e)
    {
        if (sender.SelectedItem is HostRow row && row != ViewModel.SelectedHost) ViewModel.SelectedHost = row;
    }

    private void SyncSelection()
    {
        var i = ViewModel.SelectedHost is { } row ? ViewModel.Hosts.IndexOf(row) : -1;
        if (i < 0)
        {
            HostList.DeselectAll();
            return;
        }
        if (HostList.SelectedItem != ViewModel.SelectedHost) HostList.Select(i);
        HostList.StartBringItemIntoView(i, new BringIntoViewOptions());
    }

    private void ToggleDetails() => ViewModel.IsDetailOpen = !ViewModel.IsDetailOpen;

    private void ShowConnectWith()
    {
        if (ViewModel.SelectedHost is not { } row) return;
        // Anchor to the detail pane button when visible, else under the search box.
        FrameworkElement anchor = ViewModel.IsDetailOpen ? ConnectWithButton : SearchBox;
        HostSearchView.ShowConnectWith(anchor, ViewModel, row, Connect);
    }

    private async void OnConnectClick(object sender, RoutedEventArgs e)
    {
        if (ViewModel.SelectedHost is { } row) await Connect(row, null);
    }

    private async Task Connect(HostRow row, ConnectMethod? method) => await Dialogs.Connect(Content.XamlRoot, ViewModel, row, method);

    private void OnConnectWithClick(object sender, RoutedEventArgs e) => ShowConnectWith();

    private void OnSettingsClick(object sender, RoutedEventArgs e) => _openSettings();

    private void OnErrorClosed(InfoBar sender, InfoBarClosedEventArgs args) => ViewModel.ErrorMessage = null;
}
