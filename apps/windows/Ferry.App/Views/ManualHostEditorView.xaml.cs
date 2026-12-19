using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Xaml.Controls;

namespace Ferry.App;

/// Form body of the manual host dialog.
internal sealed partial class ManualHostEditorView : UserControl
{
    public ManualHostEditorViewModel ViewModel { get; }

    public ManualHostEditorView(ManualHostEditorViewModel viewModel)
    {
        ViewModel = viewModel;
        InitializeComponent();
    }

    public void FocusFirst() => NameBox.Focus(Microsoft.UI.Xaml.FocusState.Programmatic);

    public static string Message(string? errorKey, string? saveError) =>
        saveError ?? (errorKey is null ? "" : Strings.Get(errorKey));
}
