using Windows.Win32;
using Windows.Win32.Foundation;
using Windows.Win32.UI.Input.KeyboardAndMouse;
using Windows.Win32.UI.Shell;

namespace Ferry.App.Services;

/// The Quick Search global shortcut (RegisterHotKey on a hidden app window, PLAN §5.3). WM_HOTKEY arrives through
/// the window's message loop, so Pressed fires on the UI thread.
internal sealed class HotkeyService : IDisposable
{
    private const int HotkeyId = 1;
    private const nuint SubclassId = 1;

    private readonly HWND _hwnd;
    // Held in a field so the GC keeps the native callback alive.
    private readonly SUBCLASSPROC _proc;

    public event Action? Pressed;

    /// Last shortcut asked for; IsRegistered says whether Windows gave it to us (another app may own it).
    public Hotkey Current { get; private set; } = Hotkey.Default;
    public bool IsRegistered { get; private set; }

    public HotkeyService(nint hwnd)
    {
        _hwnd = (HWND)hwnd;
        _proc = WndProc;
        PInvoke.SetWindowSubclass(_hwnd, _proc, SubclassId, 0);
    }

    /// Swaps to `key`. On failure the previous shortcut stays active and false comes back.
    public bool Register(Hotkey key)
    {
        Suspend();
        if (TryRegister(key))
        {
            Current = key;
            return IsRegistered = true;
        }
        if (Current != key && TryRegister(Current)) IsRegistered = true;
        else Current = key;
        return false;
    }

    /// While Settings records a new shortcut, so pressing the current one doesn't open Quick Search.
    public void Suspend()
    {
        PInvoke.UnregisterHotKey(_hwnd, HotkeyId);
        IsRegistered = false;
    }

    public void Resume()
    {
        if (!IsRegistered) IsRegistered = TryRegister(Current);
    }

    private bool TryRegister(Hotkey key) =>
        PInvoke.RegisterHotKey(_hwnd, HotkeyId, (HOT_KEY_MODIFIERS)key.Modifiers | HOT_KEY_MODIFIERS.MOD_NOREPEAT, key.Key);

    private LRESULT WndProc(HWND hwnd, uint msg, WPARAM wParam, LPARAM lParam, nuint id, nuint data)
    {
        if (msg == PInvoke.WM_HOTKEY && wParam.Value == HotkeyId) Pressed?.Invoke();
        return PInvoke.DefSubclassProc(hwnd, msg, wParam, lParam);
    }

    public void Dispose()
    {
        Suspend();
        PInvoke.RemoveWindowSubclass(_hwnd, _proc, SubclassId);
    }
}
