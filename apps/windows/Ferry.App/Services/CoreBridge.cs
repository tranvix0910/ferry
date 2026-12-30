using Microsoft.UI.Dispatching;
using uniffi.ferry_ffi;

namespace Ferry.App.Services;

/// Owns the Rust core; view models talk to Rust only through this service (PLAN §5.3).
/// Core events arrive on Rust threads and are re-raised on the UI thread.
internal sealed class CoreBridge : EventListener, IDisposable
{
    private readonly DispatcherQueue _ui;
    /// Null when the core failed to start (StartupError says why); every call then throws FfiException.Storage.
    private readonly FerryCore? _core;

    public event Action<CoreEvent>? EventReceived;

    /// Why the core failed to start (store can't open, native library missing), or null when it runs.
    public string? StartupError { get; }

    public CoreBridge(DispatcherQueue ui)
    {
        _ui = ui;
        try
        {
            _core = new FerryCore(this);
        }
        catch (Exception e)
        {
            // Never crash the tray app: report it once view models have subscribed (they do during OnLaunched).
            StartupError = e is FfiException ? e.Message : e.GetType().Name;
            var error = new CoreEvent.Error("core", new ErrorInfo("Storage", StartupError));
            _ui.TryEnqueue(() => EventReceived?.Invoke(error));
        }
    }

    private FerryCore Ready() => _core ?? throw new FfiException.Storage(StartupError ?? "core not started");

    public string Hello(string name) => Ready().Hello(name);

    public HostSummary[] Search(string query, uint limit) => _core?.Search(query, HostFilter.All, limit) ?? [];
    public HostSummary[] RecentHosts(uint limit) => _core?.RecentHosts(limit) ?? [];
    public HostDetail? HostDetail(string id) => _core?.HostDetail(id);
    public Task Connect(string id, ConnectMethod? method) => Ready().Connect(id, method);
    /// Session values are redacted by the core, so this is safe for the clipboard.
    public string ConnectCommand(string id, ConnectMethod? method) => Ready().ConnectCommand(id, method);
    public Task<AwsProfile[]> Profiles() => Ready().Profiles();
    // Built-in terminal and AWS profile editing. Create/delete back up ~/.aws/config and credentials first (core contract).
    /// `ferry connect` argv for an in-app terminal tab; records the connect in Recent.
    public string[] ConnectArgv(string id, ConnectMethod? method) => Ready().ConnectArgv(id, method, null);
    /// EC2 hosts only (SSH over SSM). Key auth needs an existing absolute key path; passwords are never stored.
    public SshSettings SshSettings(string id) => Ready().SshSettings(id);
    public void SetSshSettings(string id, string user, SshAuth auth, string? identityFile) => Ready().SetSshSettings(id, user, auth, identityFile);
    public string ProfileSwitchCommand(string? profile, ShellFlavor shell) => Ready().ProfileSwitchCommand(profile, shell);
    public void CreateSsoProfile(SsoProfileInput input) => Ready().CreateSsoProfile(input);
    /// The input holds the secret access key: never log it.
    public void CreateKeyProfile(KeyProfileInput input) => Ready().CreateKeyProfile(input);
    public bool DeleteProfile(string name) => Ready().DeleteProfile(name);
    /// Raised with (tab title, argv) when Connect should open in Ferry's terminal window; App shows it.
    public event Action<string, string[]>? TerminalTabRequested;
    public void OpenTerminalTab(string title, string[] argv) => TerminalTabRequested?.Invoke(title, argv);
    public Task<ScanSummary> Refresh(RefreshScope scope) => Ready().Refresh(scope);
    /// Native device flow (sends CoreEvent.DeviceCode, falls back to the AWS CLI). SignInFinished fires either way.
    public async Task SsoLogin(string profile)
    {
        try
        {
            await Ready().SsoLoginNative(profile);
        }
        finally
        {
            SignInFinished?.Invoke();
        }
    }
    /// Lets the device code dialog close itself when sign-in ends.
    public event Action? SignInFinished;
    /// Null when unset or the store can't be read; callers then use the default. Writes still report errors.
    public string? Setting(string key)
    {
        try
        {
            return Ready().Setting(key);
        }
        catch (FfiException)
        {
            return null;
        }
    }
    public void SetSetting(string key, string value) => Ready().SetSetting(key, value);
    // Tunnels (issue #27). Reads return empty when the core failed to start, like Search.
    public TunnelView[] Tunnels() => _core?.Tunnels() ?? [];
    /// Empty id = new preset; returns it with its id.
    public TunnelPreset SaveTunnel(TunnelPreset preset) => Ready().SaveTunnel(preset);
    public void DeleteTunnel(string id) => Ready().DeleteTunnel(id);
    public Task StartTunnel(string id) => Ready().StartTunnel(id);
    public Task StopTunnel(string id) => Ready().StopTunnel(id);
    /// Who listens on 127.0.0.1:port, or null when free.
    public PortOwner? CheckPort(ushort port) => _core?.CheckPort(port);
    /// After resume or a network change: the core probes tunnels and retries waiting ones now.
    public void OnNetworkChange() => _core?.OnNetworkChange();
    // Library (issue #33). Reads return empty when the store can't be read, like Search.
    public HashSet<string> Favorites() => Read(c => c.Favorites().ToHashSet(), []);
    public Group[] Groups() => Read(c => c.Groups(), []);
    public ManualHost? ManualHost(string id) => Read(c => c.ManualHosts().FirstOrDefault(m => m.Id == id), null);
    public bool ToggleFavorite(string id) => Ready().ToggleFavorite(id);
    public Group CreateGroup(string name) => Ready().CreateGroup(name);
    public void RenameGroup(string id, string name) => Ready().RenameGroup(id, name);
    public void DeleteGroup(string id) => Ready().DeleteGroup(id);
    public void SetGroupMember(string groupId, string hostId, bool member)
    {
        if (member) Ready().AddToGroup(groupId, hostId);
        else Ready().RemoveFromGroup(groupId, hostId);
    }
    /// Empty id = new host; returns it with its `manual:` id.
    public ManualHost SaveManualHost(ManualHost host) => Ready().SaveManualHost(host);
    public void DeleteManualHost(string id) => Ready().DeleteManualHost(id);
    // Power, console, export (issues #35, #36).
    public PowerPlan PowerPlan(string id, PowerAction action) => Ready().PowerPlan(id, action);
    public Task PowerExecute(string planToken, string? typedName) => Ready().PowerExecute(planToken, typedName);
    public string? ConsoleUrl(string id) => Read(c => c.ConsoleUrl(id), null);
    public string ExportConfig() => Ready().ExportConfig();
    public void ImportConfig(string json, bool merge) => Ready().ImportConfig(json, merge);

    private T Read<T>(Func<FerryCore, T> read, T fallback)
    {
        if (_core is null) return fallback;
        try
        {
            return read(_core);
        }
        catch (FfiException)
        {
            return fallback;
        }
    }

    public Task Shutdown() => _core?.Shutdown() ?? Task.CompletedTask;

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

    public void Dispose() => _core?.Dispose();
}
