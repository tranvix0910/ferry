using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.Input;
using Ferry.App.DesignSystem;
using Ferry.App.Services;

namespace Ferry.App.ViewModels;

/// Search list for the tray flyout (issue #22) and Quick Search (issue #28): recent hosts, then one group per source.
internal sealed partial class FlyoutViewModel : HostActionsViewModel
{
    private const uint SearchLimit = 50, RecentLimit = 5;

    private readonly Action _openSettings;

    public ObservableCollection<FlyoutRow> Rows { get; } = [];

    private string _query = "";
    public string Query
    {
        get => _query;
        set
        {
            if (SetProperty(ref _query, value)) Reload();
        }
    }

    private int _selectedIndex = -1;
    /// Index into Rows; always a HostRow or -1.
    public int SelectedIndex { get => _selectedIndex; set => SetProperty(ref _selectedIndex, value); }
    public override HostRow? Selected => SelectedIndex >= 0 && SelectedIndex < Rows.Count ? Rows[SelectedIndex] as HostRow : null;

    private bool _isEmpty;
    public bool IsEmpty { get => _isEmpty; set => SetProperty(ref _isEmpty, value); }

    private string _emptyText = "";
    public string EmptyText { get => _emptyText; set => SetProperty(ref _emptyText, value); }

    public FlyoutViewModel(CoreBridge core, Action openSettings) : base(core)
    {
        _openSettings = openSettings;
        Reload();
    }

    /// Called each time the flyout opens. Quick Search passes refresh: false so the hotkey never waits on AWS.
    public void Opened(bool refresh = true)
    {
        if (Query.Length > 0) Query = ""; // The setter reloads.
        else Reload();
        if (refresh && Core.Setting(Settings.RefreshOnOpen) != "false") RefreshCommand.Execute(null);
    }

    public override void Reload()
    {
        var keep = Selected?.Host.Id;
        var recent = string.IsNullOrEmpty(Query) ? Core.RecentHosts(RecentLimit) : [];
        var favorites = Core.Favorites();
        var groups = HostGroups.Build(recent, Core.Search(Query, SearchLimit), favorites, Core.Groups());

        Rows.Clear();
        foreach (var (kind, name, hosts) in groups)
        {
            Rows.Add(new HeaderRow(name ?? Strings.Get($"Group{kind}"), Icons.For(kind switch
            {
                HostGroupKind.Favorites => IconKey.Favorite,
                HostGroupKind.Recent => IconKey.Recent,
                HostGroupKind.Group => IconKey.Group,
                HostGroupKind.Ec2 => IconKey.HostEc2,
                HostGroupKind.Ssh => IconKey.HostSsh,
                _ => IconKey.HostManual,
            })));
            foreach (var h in hosts) Rows.Add(new HostRow(h, favorites.Contains(h.Id)));
        }

        var kept = keep is null ? -1 : IndexOf(keep);
        SelectedIndex = kept >= 0 ? kept : HostGroups.Step(Rows.Count, -1, 1, IsHost);
        IsEmpty = Rows.Count == 0;
        EmptyText = Strings.Get(string.IsNullOrEmpty(Query) ? "FlyoutEmptyText" : "FlyoutNoMatchesText");
    }

    private int IndexOf(string id)
    {
        for (var i = 0; i < Rows.Count; i++)
            if (Rows[i] is HostRow r && r.Host.Id == id) return i;
        return -1;
    }

    private bool IsHost(int i) => Rows[i] is HostRow;

    public void Move(int delta) => SelectedIndex = HostGroups.Step(Rows.Count, SelectedIndex, delta, IsHost);

    [RelayCommand]
    private void OpenSettings() => _openSettings();
}
