using Ferry.App.DesignSystem;
using Ferry.App.Services;
using FluentIcons.Common;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// One row in the flyout list: a group header or a host. ItemsView has no groups, so headers are rows too.
internal abstract class FlyoutRow;

internal sealed class HeaderRow(string title, Icon icon) : FlyoutRow
{
    public string Title { get; } = title;
    public Icon Icon { get; } = icon;
}

internal sealed class HostRow(HostSummary host, bool isFavorite = false) : FlyoutRow
{
    public HostSummary Host { get; } = host;
    public bool IsFavorite { get; } = isFavorite;
    // Star shown next to the name; the accessible name says "favorite" too, so it is never icon alone.
    public Visibility FavoriteVisibility => IsFavorite ? Visibility.Visible : Visibility.Collapsed;
    public string Name => Host.Name;
    public Icon Icon => Icons.For(Host.Kind switch
    {
        HostKind.Ec2 => IconKey.HostEc2,
        HostKind.Ssh => IconKey.HostSsh,
        _ => IconKey.HostManual,
    });

    /// "prod · eu-west-1 · 10.0.1.5" for EC2, the address for SSH.
    public string Detail => string.Join(" · ", new[] { Host.Profile, Host.Region, Host.Address }.Where(s => !string.IsNullOrEmpty(s)));

    public string KindName => Strings.Get(Host.Kind switch
    {
        HostKind.Ec2 => "HostKindEc2",
        HostKind.Ssh => "HostKindSsh",
        _ => "HostKindManual",
    });

    // SSM pill: EC2 only. Icon plus text so status is never color alone (icon-map rules).
    public Visibility SsmVisibility => Host.Kind == HostKind.Ec2 ? Visibility.Visible : Visibility.Collapsed;
    public string SsmText => Strings.Get(Host.Ssm switch
    {
        SsmStatus.Online => "SsmOnline",
        SsmStatus.ConnectionLost => "SsmConnectionLost",
        _ => "SsmNotManaged",
    });
    public Icon SsmIcon => Host.Ssm switch
    {
        SsmStatus.Online => Icon.CheckmarkCircle,
        SsmStatus.ConnectionLost => Icon.Warning,
        _ => Icon.SubtractCircle,
    };
    public string SsmBrushKey => Host.Ssm switch
    {
        SsmStatus.Online => "SystemFillColorSuccessBrush",
        SsmStatus.ConnectionLost => "SystemFillColorCautionBrush",
        _ => "TextFillColorTertiaryBrush",
    };
    // shortcut: resolved once per row for the current theme; rows are rebuilt on every reload, so a theme switch shows on the next one.
    public Brush? SsmBrush => Application.Current.Resources.TryGetValue(SsmBrushKey, out var b) ? b as Brush : null;

    // Main window columns (issue #29).
    public string InstanceOrHost => HostFilters.InstanceOrHost(Host);
    public string PrivateIp => HostFilters.PrivateIp(Host);
    public string Region => Host.Region ?? "";
    public string StateText => Strings.Get($"State{Host.State}");
    // State is icon plus text, never color alone.
    public Icon StateIcon => Host.State switch
    {
        HostState.Running => Icon.PlayCircle,
        HostState.Stopped => Icon.RecordStop,
        HostState.Pending => Icon.Hourglass,
        _ => Icon.QuestionCircle,
    };

    /// Screen readers read the row as one sentence.
    public string AccessibleName => string.Join(", ", new[]
    {
        Name, IsFavorite ? Strings.Get("FavoriteAccessible") : null, KindName, Host.Kind == HostKind.Ec2 ? SsmText : null,
    }.Where(s => s is not null));
}
