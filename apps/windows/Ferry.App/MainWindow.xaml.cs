using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Xaml;

namespace Ferry.App;

internal sealed partial class MainWindow : Window
{
    public MainViewModel ViewModel { get; }

    public MainWindow(CoreBridge core)
    {
        ViewModel = new MainViewModel(core);
        InitializeComponent();
        Title = Strings.Get("AppDisplayName");
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        // shortcut: AppWindow.SetIcon needs an .ico; set it once design/app-icon has ferry.ico (issue #7).
        AppWindow.Resize(new Windows.Graphics.SizeInt32(960, 640));

        // Closing hides to the tray; Quit in the tray menu exits.
        AppWindow.Closing += (_, e) =>
        {
            e.Cancel = true;
            AppWindow.Hide();
        };
    }
}
