using System.Text.Json;
using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.Web.WebView2.Core;
using uniffi.ferry_ffi;
using Icon = FluentIcons.Common.Icon;

namespace Ferry.App;

/// In-app terminal (Settings > SSH > Terminal = Built-in): tabs of xterm.js in WebView2, each on a ConPTY session.
/// The toolbar switches AWS_PROFILE in the active shell tab and creates or deletes profiles.
/// Built in code (like Dialogs) so the C# type-checks without the XAML compiler.
internal sealed partial class TerminalWindow : Window
{
    // Served from Assets/Terminal through SetVirtualHostNameToFolderMapping; .example never resolves on the network.
    private const string VirtualHost = "ferry-terminal.example";
    private static Task<CoreWebView2Environment>? s_environment;

    private readonly CoreBridge _core;
    private readonly TerminalProfilesViewModel _profiles = new();
    private readonly TabView _tabs = new() { VerticalAlignment = VerticalAlignment.Stretch };
    private readonly ComboBox _profileBox = new() { MinWidth = 200, VerticalAlignment = VerticalAlignment.Center };
    private readonly Button _deleteProfile;
    private readonly InfoBar _error = new() { Severity = InfoBarSeverity.Error, Margin = new Thickness(8, 0, 8, 4) };
    private bool _syncing;

    public bool IsClosed { get; private set; }

    public TerminalWindow(CoreBridge core)
    {
        _core = core;
        Title = Strings.Get("TerminalWindowTitle");
        SystemBackdrop = new MicaBackdrop();
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "ferry.ico"));
        AppWindow.Resize(new Windows.Graphics.SizeInt32(1000, 640));

        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(_profileBox, Strings.Get("TerminalProfileBoxName"));
        _profileBox.SelectionChanged += OnProfilePicked;
        var newProfile = ToolbarButton(Icon.PersonAdd, "TerminalNewProfileButton");
        newProfile.Click += OnNewProfileClick;
        _deleteProfile = ToolbarButton(Icon.Delete, "TerminalDeleteProfileButton");
        _deleteProfile.Click += OnDeleteProfileClick;

        var toolbar = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Padding = new Thickness(12, 8, 12, 8) };
        toolbar.Children.Add(new TextBlock { Text = Strings.Get("TerminalProfileLabel"), VerticalAlignment = VerticalAlignment.Center });
        toolbar.Children.Add(_profileBox);
        toolbar.Children.Add(newProfile);
        toolbar.Children.Add(_deleteProfile);

        _tabs.AddTabButtonClick += (_, _) => AddTab(null, null);
        _tabs.TabCloseRequested += (_, e) => CloseTab(e.Tab);
        _tabs.SelectionChanged += (_, _) => ((_tabs.SelectedItem as TabViewItem)?.Content as WebView2)?.Focus(FocusState.Programmatic);

        var root = new Grid { RowDefinitions = { new() { Height = GridLength.Auto }, new() { Height = GridLength.Auto }, new() } };
        Grid.SetRow(_error, 1);
        Grid.SetRow(_tabs, 2);
        root.Children.Add(toolbar);
        root.Children.Add(_error);
        root.Children.Add(_tabs);
        Content = root;

        Closed += (_, _) =>
        {
            IsClosed = true;
            foreach (var tab in _tabs.TabItems.OfType<TabViewItem>()) (tab.Tag as TerminalTab)?.Dispose();
        };
        _ = LoadProfiles();
    }

    private static Button ToolbarButton(Icon icon, string key)
    {
        var text = Strings.Get(key);
        var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        content.Children.Add(new FluentIcons.WinUI.FluentIcon { Icon = icon, FontSize = 16 });
        content.Children.Add(new TextBlock { Text = text });
        return new Button { Content = content, Style = (Style)Application.Current.Resources["SubtleButtonStyle"], VerticalAlignment = VerticalAlignment.Center };
    }

    public void ShowWindow()
    {
        AppWindow.Show();
        Activate();
        if (_tabs.TabItems.Count == 0) AddTab(null, null);
    }

    /// Connect from the main window, flyout or Quick Search with the built-in terminal: `argv` is FerryCore.ConnectArgv.
    public void OpenConnect(string title, string[] argv)
    {
        AppWindow.Show();
        Activate();
        AddTab(title, argv);
    }

    private async Task LoadProfiles()
    {
        AwsProfile[] list;
        try
        {
            list = await _core.Profiles();
        }
        catch (FfiException)
        {
            list = [];
            ShowError(Strings.Get("AwsConfigErrorText"));
        }
        _profiles.Load(list, Strings.Get("TerminalNoProfile"));
        _syncing = true;
        _profileBox.Items.Clear();
        foreach (var c in _profiles.Choices) _profileBox.Items.Add(c.Label);
        _profileBox.SelectedIndex = _profiles.SelectedIndex;
        _syncing = false;
        _deleteProfile.IsEnabled = _profiles.Current is not null;
    }

    private void OnProfilePicked(object sender, SelectionChangedEventArgs e)
    {
        if (_syncing) return;
        var active = (_tabs.SelectedItem as TabViewItem)?.Tag as TerminalTab;
        try
        {
            if (_profiles.Pick(_profileBox.SelectedIndex, active is { IsShell: true }, p => _core.ProfileSwitchCommand(p, ShellFlavor.PowerShell)) is { } line)
                active!.Type(line);
        }
        catch (FfiException)
        {
            ShowError(Strings.Get("TerminalProfileSwitchErrorText"));
        }
        _deleteProfile.IsEnabled = _profiles.Current is not null;
    }

    private async void OnNewProfileClick(object sender, RoutedEventArgs e)
    {
        if (await Dialogs.NewProfile(Content.XamlRoot, _core)) await LoadProfiles();
    }

    private async void OnDeleteProfileClick(object sender, RoutedEventArgs e)
    {
        if (_profiles.Current is not { } name) return;
        if (await Dialogs.DeleteProfile(Content.XamlRoot, _core, name, ShowError)) await LoadProfiles();
    }

    private void ShowError(string message)
    {
        _error.Message = message;
        _error.IsOpen = true;
    }

    /// `argv` null = a plain shell with the last picked profile; else a connect tab (title = host name).
    private void AddTab(string? title, string[]? argv)
    {
        var shell = TerminalLaunch.Shell(Environment.GetEnvironmentVariable("PATH"),
            Environment.GetFolderPath(Environment.SpecialFolder.Windows), File.Exists);
        var commandLine = argv is null ? TerminalLaunch.CommandLine([shell, "-NoLogo"]) : TerminalLaunch.CommandLine(argv);
        // Connect tabs run ferry, which picks the host's own profile.
        var profile = argv is null ? _profiles.Current : null;
        var web = new WebView2();
        var item = new TabViewItem
        {
            Header = title ?? Path.GetFileNameWithoutExtension(shell),
            IconSource = new FluentIcons.WinUI.FluentIconSource { Icon = argv is null ? Icon.WindowConsole : Icon.Server },
            Content = web,
        };
        var tab = new TerminalTab(web, commandLine, profile, isShell: argv is null, ShowError);
        item.Tag = tab;
        _tabs.TabItems.Add(item);
        _tabs.SelectedItem = item;
        _ = tab.Start(s_environment ??= CreateEnvironment());
    }

    private void CloseTab(TabViewItem item)
    {
        (item.Tag as TerminalTab)?.Dispose();
        _tabs.TabItems.Remove(item);
        if (_tabs.TabItems.Count == 0) Close();
    }

    // One WebView2 profile for all tabs, under Ferry's data folder (the install folder is replaced on update).
    private static async Task<CoreWebView2Environment> CreateEnvironment() =>
        await CoreWebView2Environment.CreateWithOptionsAsync(null,
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Ferry", "WebView2"),
            new CoreWebView2EnvironmentOptions());

    /// One tab: the page and its ConPTY session. The session starts when xterm.js reports its size.
    private sealed class TerminalTab(WebView2 web, string commandLine, string? awsProfile, bool isShell, Action<string> showError) : IDisposable
    {
        private PseudoConsole? _console;
        private bool _disposed;

        public bool IsShell { get; } = isShell;

        public async Task Start(Task<CoreWebView2Environment> environment)
        {
            try
            {
                await web.EnsureCoreWebView2Async(await environment);
            }
            // WebView2 runtime missing or its data folder unusable; WinRT maps those HRESULTs to several exception types.
            catch (Exception)
            {
                showError(Strings.Get("TerminalWebViewErrorText"));
                return;
            }
            if (_disposed) return;
            var core = web.CoreWebView2;
            var s = core.Settings;
            s.AreDefaultContextMenusEnabled = false;
            s.AreDevToolsEnabled = false;
            s.IsStatusBarEnabled = false;
            s.IsZoomControlEnabled = false;
            s.AreBrowserAcceleratorKeysEnabled = false; // F5, Ctrl+F, Ctrl+P go to the shell, not the browser
            s.IsPasswordAutosaveEnabled = false;
            s.IsGeneralAutofillEnabled = false;
            core.SetVirtualHostNameToFolderMapping(VirtualHost, Path.Combine(AppContext.BaseDirectory, "Assets", "Terminal"),
                CoreWebView2HostResourceAccessKind.Deny);
            // The page never leaves the local terminal files.
            core.NavigationStarting += (_, e) => e.Cancel = !e.Uri.StartsWith($"https://{VirtualHost}/", StringComparison.OrdinalIgnoreCase);
            core.NewWindowRequested += (_, e) => e.Handled = true;
            core.WebMessageReceived += OnMessage;
            core.Navigate($"https://{VirtualHost}/terminal.html");
        }

        private void OnMessage(CoreWebView2 sender, CoreWebView2WebMessageReceivedEventArgs e)
        {
            if (_disposed || !e.Source.StartsWith($"https://{VirtualHost}/", StringComparison.OrdinalIgnoreCase)) return;
            try
            {
                using var doc = JsonDocument.Parse(e.WebMessageAsJson);
                var m = doc.RootElement;
                switch (m.GetProperty("t").GetString())
                {
                    case "in":
                        _console?.Write(m.GetProperty("d").GetString() ?? "");
                        break;
                    case "size":
                        _console?.Resize(Size(m, "c"), Size(m, "r"));
                        break;
                    case "ready" when _console is null:
                        StartConsole(Size(m, "c"), Size(m, "r"));
                        break;
                }
            }
            catch (Exception ex) when (ex is JsonException or KeyNotFoundException or InvalidOperationException)
            {
                // Not one of ours; ignore.
            }
        }

        private static short Size(JsonElement m, string key) => (short)Math.Clamp(m.GetProperty(key).GetInt32(), 1, short.MaxValue);

        private void StartConsole(short cols, short rows)
        {
            var ui = web.DispatcherQueue;
            var exited = Strings.Get("TerminalExitedFormat");
            void Post(string text) => ui.TryEnqueue(() =>
            {
                if (!_disposed) web.CoreWebView2?.PostWebMessageAsString(text);
            });
            try
            {
                var env = TerminalLaunch.EnvironmentBlock(Environment.GetEnvironmentVariables(), awsProfile);
                _console = new PseudoConsole(commandLine, env, Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
                    cols, rows, Post, code => Post($"\r\n{string.Format(exited, code)}\r\n"));
            }
            catch (Exception ex) when (ex is System.ComponentModel.Win32Exception or System.Runtime.InteropServices.COMException or ArgumentException)
            {
                showError(Strings.Get("TerminalStartErrorText"));
            }
        }

        /// Types a line into the shell, as if the user had (profile switch).
        public void Type(string text) => _console?.Write(text);

        public void Dispose()
        {
            if (_disposed) return;
            _disposed = true;
            _console?.Dispose();
            web.Close();
        }
    }
}
