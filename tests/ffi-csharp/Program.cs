// FFI spike proof (issue #2): hello, async ping, one callback, one typed error.
using System;
using System.Threading;
using uniffi.ferry_ffi;

class Listener : EventListener
{
    public readonly ManualResetEventSlim Got = new();
    public void OnEvent(CoreEvent @event)
    {
        if (@event is not CoreEvent.HostsChanged) throw new Exception($"unexpected event {@event}");
        Got.Set();
    }
}

static class Program
{
    static void Check(bool ok, string what) { if (!ok) throw new Exception($"FAILED: {what}"); }

    static async System.Threading.Tasks.Task<int> Main()
    {
        var listener = new Listener();
        using var core = new FerryCore(listener);

        var greeting = core.Hello("CSharp");
        Check(greeting == "Hello, CSharp!", greeting);
        Check(listener.Got.Wait(TimeSpan.FromSeconds(5)), "callback");

        try { core.Hello(""); Check(false, "expected FfiException"); }
        catch (FfiException.Invalid e) { Check(e.field == "name", "error field"); }

        var pong = await core.Ping(10);
        Check(pong == "pong after 10 ms", pong);
        Console.WriteLine($"csharp ffi ok: {greeting} / {pong} / callback received / typed error");
        return 0;
    }
}
