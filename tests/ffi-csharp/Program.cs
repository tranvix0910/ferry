// FFI proof: hello, async ping, one callback, one typed error, and the v0.1 surface (no network).
using System;
using System.IO;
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
        // Never touch the real per-user ferry.db.
        Environment.SetEnvironmentVariable("FERRY_DATA_DIR", Directory.CreateTempSubdirectory("ferry-test").FullName);
        using var core = new FerryCore(listener);

        var greeting = core.Hello("CSharp");
        Check(greeting == "Hello, CSharp!", greeting);
        Check(listener.Got.Wait(TimeSpan.FromSeconds(5)), "callback");

        try { core.Hello(""); Check(false, "expected FfiException"); }
        catch (FfiException.Invalid e) { Check(e.field == "name", "error field"); }

        var pong = await core.Ping(10);
        Check(pong == "pong after 10 ms", pong);
        core.Search("", HostFilter.All, 10);
        core.RecentHosts(5);
        Check(core.HostDetail("ssh:ferry-test-missing") == null, "unknown host detail");
        try { core.ConnectCommand("ssh:-oProxyCommand=x", null); Check(false, "expected FfiException.Invalid"); }
        catch (FfiException.Invalid e) { Check(e.field == "host id", $"field {e.field}"); }

        Console.WriteLine($"csharp ffi ok: {greeting} / {pong} / callback received / typed error");
        return 0;
    }
}
