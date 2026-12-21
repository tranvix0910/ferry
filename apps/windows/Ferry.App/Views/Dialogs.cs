using Ferry.App.Services;
using Ferry.App.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using uniffi.ferry_ffi;
using Windows.ApplicationModel.DataTransfer;

namespace Ferry.App;

/// ContentDialogs for v0.3: manual host, group name, power confirmation, SSO device code (issues #33-#35).
internal static class Dialogs
{
    private static ContentDialog Dialog(XamlRoot root, string title, object content, string primary,
        ContentDialogButton defaultButton = ContentDialogButton.Primary) => new()
    {
        XamlRoot = root,
        Title = title,
        Content = content,
        PrimaryButtonText = primary,
        CloseButtonText = Strings.Get("CancelButton"),
        DefaultButton = defaultButton,
    };

    /// Ctrl+N or Edit on a manual host. True when saved.
    public static async Task<bool> ManualHost(XamlRoot root, HostActionsViewModel vm, ManualHost? existing)
    {
        var editor = new ManualHostEditorViewModel(existing);
        var form = new ManualHostEditorView(editor);
        var dialog = Dialog(root, Strings.Get(editor.IsNew ? "ManualNewTitle" : "ManualEditTitle"), form, Strings.Get("ManualSaveButton"));
        dialog.IsPrimaryButtonEnabled = editor.CanSave;
        editor.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName == nameof(ManualHostEditorViewModel.CanSave)) dialog.IsPrimaryButtonEnabled = editor.CanSave;
        };
        // A core rejection keeps the dialog open with the reason shown.
        dialog.PrimaryButtonClick += (_, args) => args.Cancel = !vm.SaveManualHost(editor);
        dialog.Opened += (_, _) => form.FocusFirst();
        return await dialog.ShowAsync() == ContentDialogResult.Primary;
    }

    /// New or renamed group name; null when cancelled or blank.
    public static async Task<string?> GroupName(XamlRoot root, string title, string current = "")
    {
        var box = new TextBox { Text = current, Header = Strings.Get("GroupNameHeader"), MinWidth = 320 };
        var dialog = Dialog(root, title, box, Strings.Get("GroupSaveButton"));
        dialog.IsPrimaryButtonEnabled = current.Trim().Length > 0;
        box.TextChanged += (_, _) => dialog.IsPrimaryButtonEnabled = box.Text.Trim().Length > 0;
        dialog.Opened += (_, _) => box.Focus(FocusState.Programmatic);
        return await dialog.ShowAsync() == ContentDialogResult.Primary ? box.Text.Trim() : null;
    }

    public static async Task<bool> Confirm(XamlRoot root, string title, string text, string primary) =>
        await Dialog(root, title, new TextBlock { Text = text, TextWrapping = TextWrapping.Wrap }, primary,
            ContentDialogButton.Close).ShowAsync() == ContentDialogResult.Primary;

    /// Power confirmation (PLAN §8.4): name, account, region and instance always shown; production hosts need the
    /// name typed. Cancel is the default button, so Enter never powers anything off by accident.
    public static async Task Power(XamlRoot root, HostActionsViewModel vm, HostRow row, PowerAction action)
    {
        if (vm.PlanPower(row, action) is not { } plan) return;
        var verb = Strings.Get($"Power{plan.Action}");
        var body = new StackPanel { Spacing = 8, MinWidth = 380 };
        foreach (var (label, value) in new[]
        {
            ("FieldName", plan.HostName), ("FieldAccount", plan.AccountId), ("FieldRegion", plan.Region), ("FieldInstance", plan.InstanceId),
        })
        {
            var line = new TextBlock { Text = $"{Strings.Get(label)}: {value}", IsTextSelectionEnabled = true, TextWrapping = TextWrapping.Wrap };
            body.Children.Add(line);
        }
        TextBox? typed = null;
        if (plan.RequiresTypedName)
        {
            body.Children.Add(new InfoBar
            {
                Severity = InfoBarSeverity.Warning,
                IsOpen = true,
                IsClosable = false,
                Message = Strings.Get("PowerProductionText"),
            });
            typed = new TextBox { Header = string.Format(Strings.Get("PowerTypeNameFormat"), plan.HostName) };
            body.Children.Add(typed);
        }

        var dialog = Dialog(root, string.Format(Strings.Get("PowerTitleFormat"), verb, plan.HostName), body, verb, ContentDialogButton.Close);
        dialog.IsPrimaryButtonEnabled = HostFilters.CanConfirm(plan, null);
        if (typed is not null)
        {
            typed.TextChanged += (_, _) => dialog.IsPrimaryButtonEnabled = HostFilters.CanConfirm(plan, typed.Text);
            dialog.Opened += (_, _) => typed.Focus(FocusState.Programmatic);
        }
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) await vm.ExecutePower(plan, typed?.Text);
    }

    /// SSO device code (issue #34). The core already opened the browser; this shows the code to match there.
    /// Closes itself when sign-in ends (CoreBridge.SignInFinished).
    public static async Task DeviceCode(XamlRoot root, CoreBridge core, CoreEvent.DeviceCode code)
    {
        var codeText = new TextBlock
        {
            Text = code.UserCode,
            Style = (Style)Application.Current.Resources["TitleTextBlockStyle"],
            FontFamily = new Microsoft.UI.Xaml.Media.FontFamily("Cascadia Mono, Consolas"),
            IsTextSelectionEnabled = true,
            HorizontalAlignment = HorizontalAlignment.Center,
        };
        AutomationProperties.SetName(codeText, string.Format(Strings.Get("DeviceCodeAccessibleFormat"), string.Join(' ', code.UserCode.ToCharArray())));
        var copy = new Button { Content = Strings.Get("DeviceCodeCopyButton"), HorizontalAlignment = HorizontalAlignment.Center };
        copy.Click += (_, _) =>
        {
            var data = new DataPackage();
            data.SetText(code.UserCode);
            Clipboard.SetContent(data);
        };
        var body = new StackPanel { Spacing = 12, MinWidth = 380 };
        body.Children.Add(new TextBlock { Text = string.Format(Strings.Get("DeviceCodeTextFormat"), code.Profile), TextWrapping = TextWrapping.Wrap });
        body.Children.Add(codeText);
        body.Children.Add(copy);
        body.Children.Add(new ProgressBar { IsIndeterminate = true });

        var dialog = new ContentDialog
        {
            XamlRoot = root,
            Title = Strings.Get("DeviceCodeTitle"),
            Content = body,
            PrimaryButtonText = Strings.Get("DeviceCodeOpenButton"),
            CloseButtonText = Strings.Get("DeviceCodeHideButton"),
            DefaultButton = ContentDialogButton.Primary,
            IsPrimaryButtonEnabled = HostFilters.IsHttps(code.VerificationUri),
        };
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            args.Cancel = true; // Stay open until sign-in finishes.
            await Windows.System.Launcher.LaunchUriAsync(new Uri(code.VerificationUri));
        };
        void Finished() => dialog.DispatcherQueue.TryEnqueue(dialog.Hide);
        core.SignInFinished += Finished;
        try
        {
            await dialog.ShowAsync();
        }
        finally
        {
            core.SignInFinished -= Finished;
        }
    }

    /// Opens an https link (console deep link) in the default browser.
    public static async Task OpenUrl(string? url)
    {
        if (HostFilters.IsHttps(url)) await Windows.System.Launcher.LaunchUriAsync(new Uri(url!));
    }
    /// "New profile…" (terminal toolbar, Settings > AWS): SSO or access key. True when the core wrote the profile.
    /// The secret goes in a PasswordBox and only reaches the core; it is never logged or shown.
    public static async Task<bool> NewProfile(XamlRoot root, CoreBridge core)
    {
        var form = new NewProfileViewModel(Strings.Get);
        var kind = new RadioButtons { Header = Strings.Get("ProfileKindHeader"), SelectedIndex = 0, MaxColumns = 2 };
        kind.Items.Add(Strings.Get("ProfileKindSsoOption"));
        kind.Items.Add(Strings.Get("ProfileKindKeyOption"));
        TextBox Box(string header, Action<string> set, string? placeholder = null)
        {
            var box = new TextBox { Header = Strings.Get(header), PlaceholderText = placeholder is null ? "" : Strings.Get(placeholder) };
            box.TextChanged += (_, _) => set(box.Text);
            return box;
        }
        var name = Box("ProfileNameHeader", v => form.Name = v);
        var sso = new StackPanel { Spacing = 12 };
        sso.Children.Add(Box("ProfileStartUrlHeader", v => form.StartUrl = v, "ProfileStartUrlPlaceholder"));
        sso.Children.Add(Box("ProfileSsoRegionHeader", v => form.SsoRegion = v, "ProfileRegionPlaceholder"));
        sso.Children.Add(Box("ProfileAccountIdHeader", v => form.AccountId = v));
        sso.Children.Add(Box("ProfileRoleHeader", v => form.RoleName = v));
        var key = new StackPanel { Spacing = 12, Visibility = Visibility.Collapsed };
        key.Children.Add(Box("ProfileAccessKeyHeader", v => form.AccessKeyId = v));
        var secret = new PasswordBox { Header = Strings.Get("ProfileSecretHeader") };
        secret.PasswordChanged += (_, _) => form.SecretAccessKey = secret.Password;
        key.Children.Add(secret);
        kind.SelectionChanged += (_, _) =>
        {
            form.IsSso = kind.SelectedIndex == 0;
            sso.Visibility = form.IsSso ? Visibility.Visible : Visibility.Collapsed;
            key.Visibility = form.IsSso ? Visibility.Collapsed : Visibility.Visible;
        };
        var message = new TextBlock
        {
            Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
            TextWrapping = TextWrapping.Wrap,
            Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["TextFillColorSecondaryBrush"],
        };
        // Narrator reads the form problem as it changes.
        AutomationProperties.SetLiveSetting(message, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);

        var body = new StackPanel { Spacing = 12, MinWidth = 420 };
        body.Children.Add(kind);
        body.Children.Add(name);
        body.Children.Add(sso);
        body.Children.Add(key);
        body.Children.Add(Box("ProfileDefaultRegionHeader", v => form.Region = v, "ProfileOptionalPlaceholder"));
        body.Children.Add(message);
        body.Children.Add(new TextBlock
        {
            Text = Strings.Get("ProfileBackupText"),
            Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
            TextWrapping = TextWrapping.Wrap,
        });

        var dialog = Dialog(root, Strings.Get("ProfileNewTitle"), new ScrollViewer { Content = body }, Strings.Get("ProfileCreateButton"));
        void Update()
        {
            dialog.IsPrimaryButtonEnabled = form.CanSave;
            message.Text = form.SaveError ?? (form.ErrorKey is { } k ? Strings.Get(k) : "");
        }
        form.PropertyChanged += (_, _) => Update();
        Update();
        // A core rejection keeps the dialog open with the reason shown.
        dialog.PrimaryButtonClick += (_, args) => args.Cancel = !form.Save(core.CreateSsoProfile, core.CreateKeyProfile);
        dialog.Opened += (_, _) => name.Focus(FocusState.Programmatic);
        return await dialog.ShowAsync() == ContentDialogResult.Primary;
    }

    /// "Delete profile…": names the profile and says both AWS files are backed up. True when deleted.
    public static async Task<bool> DeleteProfile(XamlRoot root, CoreBridge core, string name, Action<string> showError)
    {
        if (!await Confirm(root, string.Format(Strings.Get("ProfileDeleteTitleFormat"), name),
                string.Format(Strings.Get("ProfileDeleteTextFormat"), name), Strings.Get("ProfileDeleteButton")))
            return false;
        try
        {
            core.DeleteProfile(name);
            return true;
        }
        catch (FfiException)
        {
            showError(string.Format(Strings.Get("ProfileDeleteErrorFormat"), name));
            return false;
        }
    }
}
