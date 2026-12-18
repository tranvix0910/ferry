using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Ferry.App;

/// Tunnels screen in the main window (issue #27): list, toggles, editor dialog, delete confirmation.
internal sealed partial class TunnelsPage : Page
{
    // Set by the main window right after construction; x:Bind initializes on Loading, which comes later.
    public TunnelsViewModel ViewModel { get; private set; } = null!;
    // Uptime text ticks while the page is visible.
    private readonly DispatcherTimer _tick = new() { Interval = TimeSpan.FromSeconds(1) };

    public TunnelsPage() => InitializeComponent();

    public void Attach(TunnelsViewModel viewModel)
    {
        ViewModel = viewModel;
        Bindings.Update();
        _tick.Tick += (_, _) =>
        {
            foreach (var r in ViewModel.Rows.Where(r => r.View.Status is uniffi.ferry_ffi.TunnelStatus.Up)) r.Refresh();
        };
        RegisterPropertyChangedCallback(VisibilityProperty, (_, _) => SyncTimer());
        SyncTimer();
    }

    private void SyncTimer()
    {
        if (Visibility == Visibility.Visible) _tick.Start();
        else _tick.Stop();
    }

    public static bool IsSet(string? value) => !string.IsNullOrEmpty(value);

    private async void OnToggled(object sender, RoutedEventArgs e)
    {
        if (sender is ToggleSwitch { DataContext: TunnelRow row } t) await ViewModel.Toggle(row, t.IsOn);
    }

    private async void OnNewClick(object sender, RoutedEventArgs e) => await Edit(null);

    private async void OnEditClick(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { DataContext: TunnelRow row }) await Edit(row);
    }

    private async Task Edit(TunnelRow? row)
    {
        var editor = ViewModel.Editor(row);
        var form = new TunnelEditorView(editor);
        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = Strings.Get(editor.IsNew ? "TunnelNewTitle" : "TunnelEditTitle"),
            Content = form,
            PrimaryButtonText = Strings.Get("TunnelSaveButton"),
            CloseButtonText = Strings.Get("CancelButton"),
            DefaultButton = ContentDialogButton.Primary,
            IsPrimaryButtonEnabled = editor.CanSave,
        };
        editor.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName == nameof(TunnelEditorViewModel.CanSave)) dialog.IsPrimaryButtonEnabled = editor.CanSave;
        };
        // A core rejection keeps the dialog open with the reason shown.
        dialog.PrimaryButtonClick += (_, args) => args.Cancel = !ViewModel.Save(editor);
        dialog.Opened += (_, _) => form.FocusFirst();
        await dialog.ShowAsync();
    }

    private async void OnDeleteClick(object sender, RoutedEventArgs e)
    {
        if (sender is not FrameworkElement { DataContext: TunnelRow row }) return;
        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = string.Format(Strings.Get("TunnelDeleteTitleFormat"), row.Name),
            Content = Strings.Get(row.IsOn ? "TunnelDeleteRunningText" : "TunnelDeleteText"),
            PrimaryButtonText = Strings.Get("TunnelDeleteButton"),
            CloseButtonText = Strings.Get("CancelButton"),
            DefaultButton = ContentDialogButton.Close,
        };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) await ViewModel.Delete(row);
    }

    private void OnErrorClosed(InfoBar sender, InfoBarClosedEventArgs args) => ViewModel.ErrorMessage = null;
}
