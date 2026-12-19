using System.Diagnostics;
using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using Windows.UI.Core;

namespace Ferry.App;

/// Settings: General, AWS, SSH, Advanced (issue #23). One window, reused; closing hides it.
internal sealed partial class SettingsWindow : Window
{
    public SettingsViewModel ViewModel { get; }

    public SettingsWindow(CoreBridge core, HotkeyService hotkey)
    {
        ViewModel = new SettingsViewModel(core, hotkey);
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

    private void OnHotkeyClick(object sender, RoutedEventArgs e)
    {
        ViewModel.BeginRecording();
        HotkeyButton.Focus(FocusState.Programmatic);
    }

    // While recording, the next non-modifier key with its modifiers becomes the shortcut. Esc cancels.
    private void OnHotkeyKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (!ViewModel.IsRecording) return;
        // Tab still moves focus, so the recorder is never a keyboard trap.
        if (e.Key == VirtualKey.Tab)
        {
            ViewModel.CancelRecording();
            return;
        }
        e.Handled = true;
        if (e.Key == VirtualKey.Escape)
        {
            ViewModel.CancelRecording();
            return;
        }
        static bool Down(VirtualKey k) => InputKeyboardSource.GetKeyStateForCurrentThread(k).HasFlag(CoreVirtualKeyStates.Down);
        var mods = (Down(VirtualKey.Control) ? HotkeyModifiers.Ctrl : 0)
            | (Down(VirtualKey.Menu) ? HotkeyModifiers.Alt : 0)
            | (Down(VirtualKey.Shift) ? HotkeyModifiers.Shift : 0)
            | (Down(VirtualKey.LeftWindows) || Down(VirtualKey.RightWindows) ? HotkeyModifiers.Win : 0);
        ViewModel.Record(mods, (uint)e.Key);
    }

    private void OnHotkeyLostFocus(object sender, RoutedEventArgs e) => ViewModel.CancelRecording();

    private void OnHotkeyResetClick(object sender, RoutedEventArgs e) => ViewModel.ResetHotkey();

    private void OnErrorClosed(InfoBar sender, InfoBarClosedEventArgs args) => ViewModel.Error = null;
}
