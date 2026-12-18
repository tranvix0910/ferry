using System.Collections.ObjectModel;
using Ferry.App.Services;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// Main window (issue #29): sidebar of sources, host list, detail pane.
internal sealed partial class MainViewModel : HostActionsViewModel
{
    // shortcut: one capped search feeds the sidebar counts and the list; page through the core past 5000 hosts.
    private const uint Limit = 5000, RecentLimit = 50;

    public MainViewModel(CoreBridge core) : base(core) => Reload();

    /// Sidebar entries; the window rebuilds its NavigationView items when this changes.
    private IReadOnlyList<SidebarSource> _sources = [];
    public IReadOnlyList<SidebarSource> Sources { get => _sources; private set => SetProperty(ref _sources, value); }

    private string _sourceKey = HostFilters.AllKey;
    public string SourceKey
    {
        get => _sourceKey;
        set
        {
            if (value is not null && SetProperty(ref _sourceKey, value)) Reload();
        }
    }

    private string _query = "";
    public string Query
    {
        get => _query;
        set
        {
            if (SetProperty(ref _query, value ?? "")) Reload();
        }
    }

    public ObservableCollection<HostRow> Hosts { get; } = [];

    private HostRow? _selected;
    public override HostRow? Selected => _selected;
    public HostRow? SelectedHost
    {
        get => _selected;
        set
        {
            if (!SetProperty(ref _selected, value)) return;
            OnPropertyChanged(nameof(Selected));
            OnPropertyChanged(nameof(HasSelection));
            Detail = value is null ? null : Core.HostDetail(value.Host.Id) is { } d
                ? new HostDetailModel(d, value.IsFavorite, HostFilters.PowerActions(d.Summary, IsReadOnly)) : null;
        }
    }
    public bool HasSelection => _selected is not null;

    private HostDetailModel? _detail;
    public HostDetailModel? Detail { get => _detail; private set => SetProperty(ref _detail, value); }

    private bool _isDetailOpen = true;
    /// Ctrl+I toggles the detail pane.
    public bool IsDetailOpen { get => _isDetailOpen; set => SetProperty(ref _isDetailOpen, value); }

    private bool _isEmpty;
    public bool IsEmpty { get => _isEmpty; set => SetProperty(ref _isEmpty, value); }

    private string _emptyText = "";
    public string EmptyText { get => _emptyText; set => SetProperty(ref _emptyText, value); }

    public override void Reload()
    {
        var all = Core.Search("", Limit);
        var recent = Core.RecentHosts(RecentLimit);
        var favorites = Core.Favorites();
        var groups = Core.Groups();
        var sources = HostFilters.Sidebar(all, recent.Length, favorites, groups);
        // Records compare by value, so a rename or a count change rebuilds the sidebar.
        if (!sources.SequenceEqual(Sources)) Sources = sources;
        // The source vanished (profile removed): fall back to All hosts. The setter reloads.
        if (sources.All(s => s.Key != SourceKey))
        {
            SourceKey = HostFilters.AllKey;
            return;
        }

        var ranked = Query.Length > 0;
        var rows = HostFilters.Apply(SourceKey, ranked ? Core.Search(Query, Limit) : all, recent, ranked, favorites, groups);
        var keep = _selected?.Host.Id;
        Hosts.Clear();
        foreach (var h in rows) Hosts.Add(new HostRow(h, favorites.Contains(h.Id)));
        // Keep the selection across refreshes; else select the first host so Enter works right away.
        // Rows are new objects, so the setter always rebuilds the detail (favorite star, power actions).
        SelectedHost = Hosts.FirstOrDefault(r => r.Host.Id == keep) ?? Hosts.FirstOrDefault();
        IsEmpty = Hosts.Count == 0;
        EmptyText = Strings.Get(ranked ? "FlyoutNoMatchesText" : "FlyoutEmptyText");
    }

    /// Up/Down from the search box.
    public void Move(int delta)
    {
        if (Hosts.Count == 0) return;
        var i = _selected is null ? -1 : Hosts.IndexOf(_selected);
        SelectedHost = Hosts[Math.Clamp(i + delta, 0, Hosts.Count - 1)];
    }

    public static string SourceTitle(SidebarSource s) => s.Kind switch
    {
        SourceKind.All => Strings.Get("NavAllHosts"),
        SourceKind.Recent => Strings.Get("GroupRecent"),
        SourceKind.Favorites => Strings.Get("GroupFavorites"),
        SourceKind.Group => s.Name ?? "",
        SourceKind.Aws => string.IsNullOrEmpty(s.Name) ? Strings.Get("GroupEc2") : s.Name,
        SourceKind.Ssh => Strings.Get("GroupSsh"),
        _ => Strings.Get("GroupManual"),
    };
}

/// Detail pane content for one host.
internal sealed class HostDetailModel(HostDetail d, bool isFavorite, PowerAction[] powerActions)
{
    public HostRow Row { get; } = new(d.Summary, isFavorite);
    public bool IsFavorite => isFavorite;
    public string FavoriteLabel => Strings.Get(isFavorite ? "UnfavoriteLabel" : "FavoriteLabel");
    /// Empty in read-only mode and for non-EC2 hosts; the Power button is hidden then.
    public PowerAction[] PowerActions { get; } = powerActions;
    public bool HasPower => PowerActions.Length > 0;
    public bool IsEc2 => d.Summary.Kind == HostKind.Ec2;
    public bool IsManual => d.Summary.Kind == HostKind.Manual;
    // Arrays: ItemsRepeater needs an IList source.
    public DetailField[] Context { get; } = Fields(HostFilters.Context(d));
    public DetailField[] Addresses { get; } = Fields(HostFilters.Addresses(d));
    public DetailField[] Tags { get; } = [.. d.Tags.OrderBy(t => t.Key, StringComparer.OrdinalIgnoreCase).Select(t => new DetailField(t.Key, t.Value))];
    public bool HasTags => Tags.Length > 0;

    /// "Default: SSM session" or "Not reachable via SSM" when the core has no method (PLAN §4.6).
    public string DefaultMethodText { get; } = Strings.Get(d.DefaultMethod switch
    {
        ConnectMethod.SsmShell => "DefaultMethodSsm",
        ConnectMethod.Ssh => "DefaultMethodSsh",
        ConnectMethod.SshOverSsm => "DefaultMethodSshOverSsm",
        _ => "DefaultMethodNone",
    });

    private static DetailField[] Fields(List<(string Label, string Value)> f) =>
        [.. f.Select(x => new DetailField(Strings.Get(x.Label), x.Value))];
}

internal sealed record DetailField(string Label, string Value)
{
    public string AccessibleName => $"{Label}: {Value}";
}
