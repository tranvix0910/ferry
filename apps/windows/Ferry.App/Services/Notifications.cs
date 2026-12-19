using Microsoft.UI.Dispatching;
using Microsoft.Windows.AppNotifications;
using Microsoft.Windows.AppNotifications.Builder;

namespace Ferry.App.Services;

/// Toasts for tunnel failed / reconnected and SSO expiring (issue #31). Button arguments come back through Invoked,
/// on the UI thread.
internal sealed class Notifications : IDisposable
{
    public const string ActionKey = "action", ProfileKey = "profile";
    public const string SignIn = "signin", OpenTunnels = "tunnels";

    private readonly AppNotificationManager _manager = AppNotificationManager.Default;
    private readonly bool _registered;

    public event Action<IDictionary<string, string>>? Invoked;

    public Notifications(DispatcherQueue ui)
    {
        // The handler must be attached before Register (Windows App SDK rule).
        _manager.NotificationInvoked += (_, args) => ui.TryEnqueue(() => Invoked?.Invoke(args.Arguments));
        try
        {
            // shortcut: a click while Ferry is not running starts a new instance that ignores the arguments;
            // handle AppInstance activation (ExtendedActivationKind.AppNotification) when Ferry gets single-instance.
            _manager.Register();
            _registered = true;
        }
        catch (Exception)
        {
            // No notification platform (e.g. disabled by policy): the app works without toasts.
        }
    }

    /// Title, one line of text, and one button carrying `args`. Text is escaped by the builder.
    public void Show(string title, string text, string button, params (string Key, string Value)[] args)
    {
        if (!_registered) return;
        var action = new AppNotificationButton(button);
        var builder = new AppNotificationBuilder().AddText(title).AddText(text);
        foreach (var (k, v) in args)
        {
            builder.AddArgument(k, v);
            action.AddArgument(k, v);
        }
        try
        {
            _manager.Show(builder.AddButton(action).BuildNotification());
        }
        catch (Exception)
        {
            // Toasts are best effort; the app shows the same state in the UI.
        }
    }

    public void Dispose()
    {
        if (_registered) _manager.Unregister();
    }
}
