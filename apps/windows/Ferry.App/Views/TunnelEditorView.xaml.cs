using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Xaml.Controls;
using uniffi.ferry_ffi;

namespace Ferry.App;

/// Form body of the tunnel editor dialog.
internal sealed partial class TunnelEditorView : UserControl
{
    public TunnelEditorViewModel ViewModel { get; }
    private bool _syncingMethods;

    public TunnelEditorView(TunnelEditorViewModel viewModel)
    {
        ViewModel = viewModel;
        InitializeComponent();
        SyncMethods();
        ViewModel.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName is nameof(TunnelEditorViewModel.Methods) or nameof(TunnelEditorViewModel.Method)) SyncMethods();
        };
        _ = ViewModel.CheckPortAsync();
    }

    public void FocusFirst() => NameBox.Focus(Microsoft.UI.Xaml.FocusState.Programmatic);

    // x:Bind helpers.
    public static bool HasOwner(PortOwner? owner) => owner is not null;
    public static string PortMessage(PortOwner? owner) =>
        owner is null ? "" : string.Format(Strings.Get("TunnelPortTakenFormat"), owner.Name, owner.Pid);
    public static string Message(string? errorKey, string? saveError) =>
        saveError ?? (errorKey is null ? "" : Strings.Get(errorKey));

    private void SyncMethods()
    {
        _syncingMethods = true;
        MethodBox.Items.Clear();
        foreach (var m in ViewModel.Methods) MethodBox.Items.Add(Strings.Get(m == TunnelMethod.Ssm ? "TunnelMethodSsm" : "TunnelMethodSsh"));
        MethodBox.SelectedIndex = Array.IndexOf(ViewModel.Methods, ViewModel.Method);
        _syncingMethods = false;
    }

    private void OnMethodChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!_syncingMethods && MethodBox.SelectedIndex >= 0) ViewModel.Method = ViewModel.Methods[MethodBox.SelectedIndex];
    }
}
