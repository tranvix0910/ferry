using Microsoft.UI.Dispatching;
using uniffi.ferry_ffi;

namespace Ferry.App.Services;

/// Owns the Rust core; view models talk to Rust only through this service (PLAN §5.3).
/// Core events arrive on Rust threads and are re-raised on the UI thread.
internal sealed class CoreBridge : EventListener, IDisposable
{
    private readonly DispatcherQueue _ui;
    private readonly FerryCore _core;

    public event Action<CoreEvent>? EventReceived;

    public CoreBridge(DispatcherQueue ui)
    {
        _ui = ui;
        _core = new FerryCore(this);
    }

    public string Hello(string name) => _core.Hello(name);

    public HostSummary[] Search(string query, uint limit) => _core.Search(query, HostFilter.All, limit);
    public HostSummary[] RecentHosts(uint limit) => _core.RecentHosts(limit);
    public HostDetail? HostDetail(string id) => _core.HostDetail(id);
    public Task Connect(string id, ConnectMethod? method) => _core.Connect(id, method);
    /// Session values are redacted by the core, so this is safe for the clipboard.
    public string ConnectCommand(string id, ConnectMethod? method) => _core.ConnectCommand(id, method);
    public Task<AwsProfile[]> Profiles() => _core.Profiles();
    public Task<ScanSummary> Refresh(RefreshScope scope) => _core.Refresh(scope);
    public Task SsoLogin(string profile) => _core.SsoLogin(profile);
    /// Null when unset or the store can't be read; callers then use the default. Writes still report errors.
    public string? Setting(string key)
    {
        try
        {
            return _core.Setting(key);
        }
        catch (FfiException)
        {
            return null;
        }
    }
    public void SetSetting(string key, string value) => _core.SetSetting(key, value);
    public Task Shutdown() => _core.Shutdown();

    /// Refresh scope from the profiles the user left included in Settings.
    public async Task<RefreshScope> RefreshScope()
    {
        var excluded = Settings.ParseList(Setting(Settings.ExcludedProfiles));
        if (excluded.Count == 0) return new RefreshScope.All();
        try
        {
            return Settings.Scope((await Profiles()).Select(p => p.Name), excluded);
        }
        catch (FfiException)
        {
            // Broken AWS config: scan everything so the core reports the error as a source failure.
            return new RefreshScope.All();
        }
    }

    void EventListener.OnEvent(CoreEvent @event) =>
        // TryEnqueue returns false only while the app is shutting down; dropping the event is fine then.
        _ui.TryEnqueue(() => EventReceived?.Invoke(@event));

    public void Dispose() => _core.Dispose();
}
