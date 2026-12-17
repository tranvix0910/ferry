using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Ferry.App.Services;
using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

internal sealed partial class MainViewModel : ObservableObject
{
    private readonly CoreBridge _core;

    // Plain SetProperty: field-based [ObservableProperty] is not WinRT/AOT-safe (MVVMTK0045) and partial properties need C# 13.
    private string _greeting = "";
    public string Greeting { get => _greeting; set => SetProperty(ref _greeting, value); }

    private string _lastEvent = "";
    public string LastEvent { get => _lastEvent; set => SetProperty(ref _lastEvent, value); }

    public MainViewModel(CoreBridge core)
    {
        _core = core;
        _core.EventReceived += e => LastEvent = string.Format(Strings.Get("LastEventFormat"), Describe(e));
        SayHello();
    }

    [RelayCommand]
    private void SayHello()
    {
        try
        {
            Greeting = _core.Hello("Windows");
        }
        catch (FfiException)
        {
            Greeting = Strings.Get("CoreErrorText");
        }
    }

    private static string Describe(CoreEvent e) => e switch
    {
        CoreEvent.HostsChanged => Strings.Get("EventHostsChanged"),
        CoreEvent.Error => Strings.Get("EventError"),
        _ => e.GetType().Name,
    };
}
