using Ferry.App.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Ferry.App;

/// Picks the header or host template for a flyout row.
internal sealed partial class RowTemplateSelector : DataTemplateSelector
{
    public DataTemplate? HeaderTemplate { get; set; }
    public DataTemplate? HostTemplate { get; set; }

    protected override DataTemplate? SelectTemplateCore(object item) => item is HeaderRow ? HeaderTemplate : HostTemplate;
    protected override DataTemplate? SelectTemplateCore(object item, DependencyObject container) => SelectTemplateCore(item);
}
