using System.Diagnostics;
using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.Storage;
using Windows.Storage.Pickers;
using Windows.System;
using Windows.UI.Core;

namespace Ferry.App;

/// Settings: General, AWS, SSH, Advanced (issue #23). One window, reused; closing hides it.
internal sealed partial class SettingsWindow : Window
{
    public SettingsViewModel ViewModel { get; }
    private readonly CoreBridge _core;

    public SettingsWindow(CoreBridge core, HotkeyService hotkey)
    {
        _core = core;
        ViewModel = new SettingsViewModel(core, hotkey);
        InitializeComponent();
        Title = Strings.Get("SettingsWindowTitle");
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "ferry.ico"));
        AppWindow.Resize(new Windows.Graphics.SizeInt32(860, 600));

        foreach (var t in ViewModel.Terminals) TerminalBox.Items.Add(Strings.Get($"Terminal{t}"));
        TerminalBox.SelectedIndex = Math.Max(0, Array.IndexOf(ViewModel.Terminals, ViewModel.Terminal));
        foreach (var m in Settings.Ec2Methods) Ec2MethodBox.Items.Add(Strings.Get($"Ec2Method{m}"));
        Ec2MethodBox.SelectedIndex = Array.IndexOf(Settings.Ec2Methods, ViewModel.Ec2Method);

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

    private void OnEc2MethodChanged(object sender, SelectionChangedEventArgs e)
    {
        if (Ec2MethodBox.SelectedIndex >= 0) ViewModel.Ec2Method = Settings.Ec2Methods[Ec2MethodBox.SelectedIndex];
    }

    private async void OnNewProfileClick(object sender, RoutedEventArgs e)
    {
        if (await Dialogs.NewProfile(Content.XamlRoot, _core)) await ViewModel.LoadProfiles();
    }

    private async void OnDeleteProfileClick(object sender, RoutedEventArgs e)
    {
        if (sender is not FrameworkElement { DataContext: ProfileItem item }) return;
        if (await Dialogs.DeleteProfile(Content.XamlRoot, _core, item.Name, m => ViewModel.Error = m)) await ViewModel.LoadProfiles();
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

    private void OnNoticeClosed(InfoBar sender, InfoBarClosedEventArgs args) => ViewModel.Notice = null;

    // Unpackaged app: pickers need the owner window handle (InitializeWithWindow).
    private T Owned<T>(T picker)
    {
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(this));
        return picker;
    }

    private async void OnExportClick(object sender, RoutedEventArgs e)
    {
        if (ViewModel.Export() is not { } json) return;
        var picker = Owned(new FileSavePicker { SuggestedFileName = "ferry-config", SuggestedStartLocation = PickerLocationId.DocumentsLibrary });
        picker.FileTypeChoices.Add(Strings.Get("ExportFileType"), [".json"]);
        if (await picker.PickSaveFileAsync() is not { } file) return;
        try
        {
            await FileIO.WriteTextAsync(file, json);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            ViewModel.Error = Strings.Get("ExportErrorText");
        }
    }

    private async void OnImportClick(object sender, RoutedEventArgs e)
    {
        var picker = Owned(new FileOpenPicker { SuggestedStartLocation = PickerLocationId.DocumentsLibrary });
        picker.FileTypeFilter.Add(".json");
        if (await picker.PickSingleFileAsync() is not { } file) return;
        string json;
        try
        {
            json = await FileIO.ReadTextAsync(file);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or ArgumentOutOfRangeException)
        {
            ViewModel.Error = Strings.Get("ImportErrorText");
            return;
        }
        // Merge keeps what is here and adds the file's items; replace makes this install match the file.
        var dialog = new ContentDialog
        {
            XamlRoot = Content.XamlRoot,
            Title = Strings.Get("ImportTitle"),
            Content = new TextBlock { Text = Strings.Get("ImportText"), TextWrapping = TextWrapping.Wrap },
            PrimaryButtonText = Strings.Get("ImportMergeButton"),
            SecondaryButtonText = Strings.Get("ImportReplaceButton"),
            CloseButtonText = Strings.Get("CancelButton"),
            DefaultButton = ContentDialogButton.Primary,
        };
        var result = await dialog.ShowAsync();
        if (result != ContentDialogResult.None && await ViewModel.Import(json, merge: result == ContentDialogResult.Primary))
            Ec2MethodBox.SelectedIndex = Array.IndexOf(Settings.Ec2Methods, ViewModel.Ec2Method);
    }
}
