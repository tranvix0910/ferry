using Microsoft.Windows.System.Power;
using Windows.Networking.Connectivity;

namespace Ferry.App.Services;

/// Forwards resume and network changes to the core so tunnels reconnect right away (issue #27, PLAN §4.7).
/// Uses the Windows App SDK PowerManager for resume: the same signal as PowerModeChanged without pulling in
/// Microsoft.Win32.SystemEvents. Both events fire on background threads; OnNetworkChange is thread-safe.
internal sealed class NetworkWatcher : IDisposable
{
    private readonly CoreBridge _core;

    public NetworkWatcher(CoreBridge core)
    {
        _core = core;
        NetworkInformation.NetworkStatusChanged += OnNetworkStatusChanged;
        PowerManager.SystemSuspendStatusChanged += OnSuspendStatusChanged;
    }

    private void OnNetworkStatusChanged(object sender) => _core.OnNetworkChange();

    private void OnSuspendStatusChanged(object? sender, object e)
    {
        if (PowerManager.SystemSuspendStatus is SystemSuspendStatus.AutoResume or SystemSuspendStatus.ManualResume)
            _core.OnNetworkChange();
    }

    public void Dispose()
    {
        NetworkInformation.NetworkStatusChanged -= OnNetworkStatusChanged;
        PowerManager.SystemSuspendStatusChanged -= OnSuspendStatusChanged;
    }
}
