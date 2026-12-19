using Microsoft.UI.Dispatching;
using uniffi.ferry_ffi;

namespace Ferry.App.Services;

/// Owns the Rust core. Core events arrive on Rust threads and are re-raised on the UI thread.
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

    void EventListener.OnEvent(CoreEvent @event) =>
        // TryEnqueue returns false only while the app is shutting down; dropping the event is fine then.
        _ui.TryEnqueue(() => EventReceived?.Invoke(@event));

    public void Dispose() => _core.Dispose();
}
