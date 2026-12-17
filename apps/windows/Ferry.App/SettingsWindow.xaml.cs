using System.Diagnostics;
using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Ferry.App;

/// Settings: General, AWS, SSH, Advanced (issue #23). One window, reused; closing hides it.
internal sealed partial class SettingsWindow : Window
{
    public SettingsViewModel ViewModel { get; }

    public SettingsWindow(CoreBridge core)
    {
        ViewModel = new SettingsViewModel(core);
        InitializeComponent();
        Title = Strings.Get("SettingsWindowTitle");
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        AppWindow.Resize(new Windows.Graphics.SizeInt32(860, 600));

        foreach (var t in ViewModel.Terminals) TerminalBox.Items.Add(Strings.Get($"Terminal{t}"));
        TerminalBox.SelectedIndex = Math.Max(0, Array.IndexOf(ViewModel.Terminals, ViewModel.Terminal));

        AppWindow.Closing += (_, e) =>
        {
            e.Cancel = true;
            AppWindow.Hide();
        };
    }

    public async void Show()
    {
        AppWindow.Show();
        Activate();
        await ViewModel.LoadProfiles();
    }

    private void OnNavSelectionChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        if (args.SelectedItem is not NavigationViewItem item) return;
        var tag = (string)item.Tag;
        PageTitle.Text = item.Content as string ?? "";
        GeneralPage.Visibility = tag == "General" ? Visibility.Visible : Visibility.Collapsed;
        AwsPage.Visibility = tag == "Aws" ? Visibility.Visible : Visibility.Collapsed;
        SshPage.Visibility = tag == "Ssh" ? Visibility.Visible : Visibility.Collapsed;
        AdvancedPage.Visibility = tag == "Advanced" ? Visibility.Visible : Visibility.Collapsed;
    }

    private void OnTerminalChanged(object sender, SelectionChangedEventArgs e)
    {
        if (TerminalBox.SelectedIndex >= 0) ViewModel.Terminal = ViewModel.Terminals[TerminalBox.SelectedIndex];
    }

    private void OnOpenDataFolder(object sender, RoutedEventArgs e)
    {
        Directory.CreateDirectory(ViewModel.DataFolder);
        // Absolute explorer.exe, folder path as a single argument (PLAN §8.2).
        Process.Start(new ProcessStartInfo(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "explorer.exe"))
        {
            ArgumentList = { ViewModel.DataFolder },
            UseShellExecute = false,
        });
    }

    private void OnErrorClosed(InfoBar sender, InfoBarClosedEventArgs args) => ViewModel.Error = null;
}
