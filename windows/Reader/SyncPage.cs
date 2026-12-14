using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.Storage.Pickers;

namespace UntitledReader;

/// <summary>The "Sync" screen, opened from the library (docs/SYNC.md, "Connecting an app").</summary>
internal sealed class SyncPage : Grid
{
    private readonly Window window;
    private readonly State state;
    private readonly SyncManager sync;

    private readonly RadioButton off = new() { Content = "Off", GroupName = "SyncMode" };
    private readonly RadioButton folder = new() { Content = "Folder", GroupName = "SyncMode" };
    private readonly RadioButton webDav = new() { Content = "WebDAV", GroupName = "SyncMode" };
    private readonly StackPanel folderPanel = new() { Spacing = 8 };
    private readonly TextBlock folderPath = new() { TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
    private readonly StackPanel webDavPanel = new() { Spacing = 12 };
    private readonly TextBox address = new()
    {
        Header = "Server address",
        PlaceholderText = "https://cloud.example.org/remote.php/dav/files/NAME/Reader/",
        IsSpellCheckEnabled = false,
        IsTextPredictionEnabled = false,
    };
    private readonly TextBox user = new() { Header = "User name", IsSpellCheckEnabled = false, IsTextPredictionEnabled = false };
    private readonly PasswordBox password = new() { Header = "Password" };
    private readonly Button connect = new() { Content = "Connect" };
    private readonly Button syncNow = new() { Content = "Sync now" };
    private readonly TextBlock status = new() { TextWrapping = TextWrapping.Wrap };
    private string chosenFolder = "";

    public SyncPage(Window window, State state, SyncManager sync, Palette look, Action back)
    {
        this.window = window;
        this.state = state;
        this.sync = sync;
        // The look's colours (design/STYLE.md, "Look: Paper & Shelf").
        look.Apply(this);
        Background = Palette.Brush(look.Surface);

        var header = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(20, 16, 20, 8) };
        var backButton = new Button
        {
            Content = new FontIcon { Glyph = "\uE72B", FontSize = 16 },
            Background = new SolidColorBrush(Colors.Transparent),
            BorderThickness = new Thickness(0),
            Foreground = Palette.Brush(look.Text),
            MinWidth = 44,
            MinHeight = 44,
            CornerRadius = new CornerRadius(Palette.ControlRadius),
        };
        AutomationProperties.SetName(backButton, "Library");
        ToolTipService.SetToolTip(backButton, "Library");
        backButton.Click += (_, _) => back();
        look.Focus(backButton);
        header.Children.Add(backButton);
        var title = new TextBlock
        {
            Text = "Sync",
            FontFamily = Palette.Serif,
            FontSize = 30,
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Foreground = Palette.Brush(look.Text),
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetHeadingLevel(title, AutomationHeadingLevel.Level1);
        header.Children.Add(title);

        var body = new StackPanel { Spacing = 16, Padding = new Thickness(32, 8, 32, 32), MaxWidth = 640, HorizontalAlignment = HorizontalAlignment.Left };
        body.Children.Add(new TextBlock
        {
            Text = "Syncs your reading positions and theme between your devices through storage you choose. Books are not copied.",
            TextWrapping = TextWrapping.Wrap,
            Foreground = Palette.Brush(look.Secondary),
        });

        var modes = new StackPanel { Spacing = 4 };
        AutomationProperties.SetName(modes, "Sync with");
        modes.Children.Add(off);
        modes.Children.Add(folder);
        modes.Children.Add(webDav);
        body.Children.Add(modes);

        folderPanel.Children.Add(new TextBlock { Text = "A folder that a cloud app keeps in sync, like OneDrive, Dropbox, Nextcloud or Syncthing.", TextWrapping = TextWrapping.Wrap, Foreground = Palette.Brush(look.Secondary) });
        folderPanel.Children.Add(folderPath);
        var choose = new Button { Content = "Choose Folder…", CornerRadius = new CornerRadius(Palette.ControlRadius) };
        choose.Click += async (_, _) => await ChooseFolderAsync();
        folderPanel.Children.Add(choose);
        body.Children.Add(folderPanel);

        webDavPanel.Children.Add(address);
        webDavPanel.Children.Add(user);
        webDavPanel.Children.Add(password);
        webDavPanel.Children.Add(new TextBlock { Text = "For Nextcloud, create an app password under Settings → Security.", TextWrapping = TextWrapping.Wrap, Foreground = Palette.Brush(look.Secondary) });
        body.Children.Add(webDavPanel);

        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        connect.Style = (Style)Application.Current.Resources["AccentButtonStyle"];
        connect.CornerRadius = syncNow.CornerRadius = new CornerRadius(Palette.ControlRadius);
        foreach (var box in new Control[] { address, user, password }) box.CornerRadius = new CornerRadius(Palette.ControlRadius);
        connect.Click += (_, _) => Connect();
        syncNow.Click += (_, _) => sync.Run(user: true);
        buttons.Children.Add(connect);
        buttons.Children.Add(syncNow);
        body.Children.Add(buttons);

        AutomationProperties.SetLiveSetting(status, AutomationLiveSetting.Polite);
        body.Children.Add(status);

        RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        RowDefinitions.Add(new RowDefinition());
        Children.Add(header);
        var scroll = new ScrollViewer { Content = body };
        SetRow(scroll, 1);
        Children.Add(scroll);

        Refresh();
        off.Checked += (_, _) => ModeChosen();
        folder.Checked += (_, _) => ModeChosen();
        webDav.Checked += (_, _) => ModeChosen();
        sync.Changed += ShowStatus;
    }

    /// <summary>Stops following sync's status; call when the window replaces this screen.</summary>
    public void Detach() => sync.Changed -= ShowStatus;

    /// <summary>Shows the saved settings; call when the screen opens.</summary>
    public void Refresh()
    {
        var s = state.Sync;
        (s.Mode switch { SyncMode.Folder => folder, SyncMode.WebDav => webDav, _ => off }).IsChecked = true;
        chosenFolder = s.Folder;
        folderPath.Text = s.Folder.Length > 0 ? s.Folder : "No folder chosen.";
        address.Text = s.Address;
        user.Text = s.User;
        password.Password = "";
        password.PlaceholderText = s.Mode == SyncMode.WebDav && Passwords.Has(s.User) ? "Saved" : "";
        UpdatePanels();
        ShowStatus();
    }

    private void ModeChosen()
    {
        // Off takes effect at once; Folder and WebDAV on Connect.
        if (off.IsChecked == true && sync.IsOn) sync.TurnOff();
        UpdatePanels();
    }

    private void UpdatePanels()
    {
        folderPanel.Visibility = folder.IsChecked == true ? Visibility.Visible : Visibility.Collapsed;
        webDavPanel.Visibility = webDav.IsChecked == true ? Visibility.Visible : Visibility.Collapsed;
        connect.Visibility = off.IsChecked == true ? Visibility.Collapsed : Visibility.Visible;
        syncNow.Visibility = sync.IsOn ? Visibility.Visible : Visibility.Collapsed;
        syncNow.IsEnabled = !sync.IsRunning;
    }

    private void ShowStatus()
    {
        status.Text = sync.Status;
        UpdatePanels();
        FrameworkElementAutomationPeer.CreatePeerForElement(status)?.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
    }

    private async Task ChooseFolderAsync()
    {
        var picker = new FolderPicker();
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(window));
        picker.FileTypeFilter.Add("*");
        var picked = await picker.PickSingleFolderAsync();
        if (picked is null) return;
        chosenFolder = picked.Path;
        folderPath.Text = picked.Path;
    }

    /// <summary>Saves the settings (the password only in Credential Locker), then syncs at once.</summary>
    private void Connect()
    {
        var before = state.Sync;
        SyncSettings next;
        if (folder.IsChecked == true)
        {
            if (chosenFolder.Length == 0) { ShowMessage("Choose a folder first."); return; }
            next = before with { Mode = SyncMode.Folder, Folder = chosenFolder };
            Passwords.Remove();
        }
        else if (webDav.IsChecked == true)
        {
            var url = address.Text.Trim();
            var name = user.Text.Trim();
            if (url.Length == 0) { ShowMessage("Enter the server address."); return; }
            try
            {
                // An empty box keeps the saved password for the same user.
                if (password.Password.Length > 0) Passwords.Save(name, password.Password);
                else if (name != before.User || before.Mode != SyncMode.WebDav) Passwords.Remove();
            }
            catch (Exception)
            {
                ShowMessage("The password can't be saved in Windows Credential Locker. Try again.");
                return;
            }
            next = before with { Mode = SyncMode.WebDav, Address = url, User = name };
        }
        else
        {
            return;
        }
        state.Sync = next;
        state.Save();
        password.Password = "";
        password.PlaceholderText = next.Mode == SyncMode.WebDav && Passwords.Has(next.User) ? "Saved" : "";
        sync.Run(user: true);
        ShowStatus();
    }

    private void ShowMessage(string text)
    {
        status.Text = text;
        FrameworkElementAutomationPeer.CreatePeerForElement(status)?.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
    }
}
