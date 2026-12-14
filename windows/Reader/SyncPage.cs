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
    private readonly Palette look;

    private readonly RadioButton off = new() { Content = "Off", GroupName = "SyncMode" };
    private readonly RadioButton folder = new() { Content = "Folder", GroupName = "SyncMode" };
    private readonly RadioButton webDav = new() { Content = "WebDAV", GroupName = "SyncMode" };
    private readonly StackPanel folderPanel = new() { Spacing = 8 };
    private readonly TextBlock folderPath = new() { TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
    // Cloud folders found on this computer (OneDrive, Dropbox, …), offered at the top.
    private readonly StackPanel suggestions = new() { Spacing = 8, Visibility = Visibility.Collapsed };
    private readonly StackPanel suggestionRows = new() { Spacing = 8 };
    private readonly List<Button> useButtons = new();
    private List<FoundFolder> found = new();
    private readonly StackPanel webDavPanel = new() { Spacing = 12 };
    // The WebDAV providers from the core; "Other WebDAV server" shows the full address field.
    private readonly List<SyncPreset> presets;
    private readonly ComboBox provider = new() { Header = "Provider", MinWidth = 280 };
    private readonly TextBox server = new()
    {
        Header = "Server",
        PlaceholderText = "cloud.example.com",
        IsSpellCheckEnabled = false,
        IsTextPredictionEnabled = false,
    };
    private readonly TextBox address = new()
    {
        Header = "Server address",
        PlaceholderText = "https://nas.example.org/Reader/",
        IsSpellCheckEnabled = false,
        IsTextPredictionEnabled = false,
    };
    private readonly TextBlock help = new() { TextWrapping = TextWrapping.Wrap };
    private readonly TextBox user = new() { Header = "User name", IsSpellCheckEnabled = false, IsTextPredictionEnabled = false };
    private readonly PasswordBox password = new() { Header = "Password" };
    private readonly Button connect = new() { Content = "Connect" };
    private readonly Button syncNow = new() { Content = "Sync now" };
    // Plain text, not a ProgressRing: adding the ring stopped this self-contained app inside WinUI
    // (no default style found; smoke test crash dump, 2026-12-14).
    private readonly TextBlock checking = new() { Text = "Checking the connection\u2026", Visibility = Visibility.Collapsed };
    // What the connection test found, next to the fields; separate from the sync status below.
    private readonly TextBlock problem = new() { TextWrapping = TextWrapping.Wrap, Visibility = Visibility.Collapsed };
    private readonly TextBlock status = new() { TextWrapping = TextWrapping.Wrap };
    private string chosenFolder = "";
    private bool busy;

    public SyncPage(Window window, State state, SyncManager sync, Palette look, Action back)
    {
        this.window = window;
        this.state = state;
        this.sync = sync;
        this.look = look;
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

        // Found cloud folders: one click creates the "Reader" folder inside, tests it, saves and syncs.
        var suggestionsTitle = new TextBlock
        {
            Text = "Found on this computer",
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Foreground = Palette.Brush(look.Text),
        };
        AutomationProperties.SetHeadingLevel(suggestionsTitle, AutomationHeadingLevel.Level2);
        suggestions.Children.Add(suggestionsTitle);
        suggestions.Children.Add(new TextBlock
        {
            Text = "Sync uses a folder called \u201CReader\u201D inside the one you pick.",
            TextWrapping = TextWrapping.Wrap,
            Foreground = Palette.Brush(look.Secondary),
        });
        suggestions.Children.Add(suggestionRows);
        body.Children.Add(suggestions);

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

        presets = CoreSync.Presets();
        if (!presets.Any(p => p.IsOther)) presets.Add(SyncPreset.Other);
        foreach (var p in presets)
        {
            var item = new ComboBoxItem { Content = p.Name, Tag = p.Id };
            AutomationProperties.SetName(item, p.Name);
            provider.Items.Add(item);
        }
        AutomationProperties.SetName(provider, "Provider");
        provider.SelectionChanged += (_, _) => PresetChosen();
        help.Foreground = Palette.Brush(look.Secondary);
        webDavPanel.Children.Add(provider);
        webDavPanel.Children.Add(server);
        webDavPanel.Children.Add(address);
        webDavPanel.Children.Add(user);
        webDavPanel.Children.Add(password);
        webDavPanel.Children.Add(help);
        body.Children.Add(webDavPanel);

        problem.Foreground = Palette.Brush(look.Text);
        AutomationProperties.SetLiveSetting(problem, AutomationLiveSetting.Assertive);
        body.Children.Add(problem);

        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        connect.Style = (Style)Application.Current.Resources["AccentButtonStyle"];
        connect.CornerRadius = syncNow.CornerRadius = new CornerRadius(Palette.ControlRadius);
        foreach (var box in new Control[] { provider, server, address, user, password }) box.CornerRadius = new CornerRadius(Palette.ControlRadius);
        connect.Click += async (_, _) => await ConnectAsync();
        syncNow.Click += (_, _) => sync.Run(user: true);
        checking.Foreground = Palette.Brush(look.Accent);
        checking.VerticalAlignment = VerticalAlignment.Center;
        AutomationProperties.SetLiveSetting(checking, AutomationLiveSetting.Polite);
        buttons.Children.Add(connect);
        buttons.Children.Add(checking);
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
        _ = FindFoldersAsync();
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
        // The provider picked last time; older settings with an address were "Other".
        var id = s.Preset is { Length: > 0 } p && presets.Any(x => x.Id == p) ? p
            : s.Address.Length > 0 ? SyncPreset.OtherId : presets[0].Id;
        provider.SelectedIndex = presets.FindIndex(x => x.Id == id);
        server.Text = s.Server ?? "";
        address.Text = s.Address;
        user.Text = s.User;
        password.Password = "";
        password.PlaceholderText = s.Mode == SyncMode.WebDav && Passwords.Has(s.User) ? "Saved" : "";
        ShowProblem("");
        PresetChosen();
        ShowSuggestions();
        UpdatePanels();
        ShowStatus();
    }

    private SyncPreset CurrentPreset =>
        provider.SelectedItem is ComboBoxItem { Tag: string id } && presets.Find(p => p.Id == id) is { } preset ? preset : SyncPreset.Other;

    /// <summary>Shows the fields the provider needs: the server only when its address has one, its own user label and help.</summary>
    private void PresetChosen()
    {
        var p = CurrentPreset;
        server.Visibility = p.NeedsServer && !p.IsOther ? Visibility.Visible : Visibility.Collapsed;
        address.Visibility = p.IsOther ? Visibility.Visible : Visibility.Collapsed;
        user.Header = p.UserLabel;
        help.Text = p.Help;
        help.Visibility = p.Help.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private async Task FindFoldersAsync()
    {
        found = await SyncManager.FindFoldersAsync();
        ShowSuggestions();
    }

    /// <summary>One row per cloud folder found: its name, where it is, and "Use".</summary>
    private void ShowSuggestions()
    {
        suggestionRows.Children.Clear();
        useButtons.Clear();
        var s = state.Sync;
        foreach (var f in found)
        {
            var inUse = s.Mode == SyncMode.Folder && s.SamePlace(s with { Folder = f.Path });
            var row = new Grid
            {
                ColumnSpacing = 12,
                Padding = new Thickness(12, 8, 12, 8),
                Background = Palette.Brush(look.SurfaceRaised),
                CornerRadius = new CornerRadius(Palette.CardRadius),
            };
            row.ColumnDefinitions.Add(new ColumnDefinition());
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var text = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock { Text = f.Name, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Foreground = Palette.Brush(look.Text), TextWrapping = TextWrapping.Wrap });
            text.Children.Add(new TextBlock { Text = f.Root, Foreground = Palette.Brush(look.Secondary), TextWrapping = TextWrapping.Wrap });
            row.Children.Add(text);
            var use = new Button
            {
                Content = inUse ? "In use" : "Use",
                IsEnabled = !inUse && !busy,
                MinWidth = 64,
                MinHeight = 32,
                VerticalAlignment = VerticalAlignment.Center,
                CornerRadius = new CornerRadius(Palette.ControlRadius),
                Tag = inUse,
            };
            AutomationProperties.SetName(use, inUse ? $"{f.Name} is in use" : $"Use {f.Name}");
            AutomationProperties.SetHelpText(use, f.Path);
            ToolTipService.SetToolTip(use, f.Path);
            look.Focus(use);
            use.Click += async (_, _) => await UseFoundAsync(f);
            Grid.SetColumn(use, 1);
            row.Children.Add(use);
            useButtons.Add(use);
            suggestionRows.Children.Add(row);
        }
        suggestions.Visibility = found.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private async Task UseFoundAsync(FoundFolder f)
    {
        if (busy) return;
        folder.IsChecked = true;
        chosenFolder = f.Path;
        folderPath.Text = f.Path;
        await ConnectFolderAsync(f.Path, create: true);
    }

    private void ModeChosen()
    {
        ShowProblem("");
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
        var others = sync.OtherDevices;
        status.Text = others.Length == 0 ? sync.Status : $"{sync.Status}\n{others}";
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

    /// <summary>
    /// Tests the place first (off the UI thread); only if it works, saves the settings (the
    /// password only in Credential Locker) and syncs at once. A problem is shown next to the fields.
    /// </summary>
    private async Task ConnectAsync()
    {
        if (busy) return;
        if (folder.IsChecked == true)
        {
            if (chosenFolder.Length == 0) { ShowProblem("Choose a folder first."); return; }
            await ConnectFolderAsync(chosenFolder, create: false);
        }
        else if (webDav.IsChecked == true)
        {
            await ConnectWebDavAsync();
        }
    }

    private async Task ConnectFolderAsync(string path, bool create)
    {
        SetBusy(true);
        SetupAnswer answer;
        try { answer = await sync.CheckFolderAsync(path, create); }
        finally { SetBusy(false); }
        if (!answer.Ok) { ShowProblem(answer.Message); return; }
        Passwords.Remove();
        Save(state.Sync with { Mode = SyncMode.Folder, Folder = path });
        // A books folder: offer its books to the library too (read where they are).
        if (SyncManager.HoldsBooks(path) && !state.LibraryFolders.Contains(path, StringComparer.OrdinalIgnoreCase))
        {
            var answer2 = await new ContentDialog
            {
                Title = "Show these books in your library?",
                Content = new TextBlock { Text = $"\u201c{Path.GetFileName(path.TrimEnd('\\'))}\u201d has books in it. Sync keeps its own files in a \u201cReader\u201d folder there. The books stay where they are.", TextWrapping = TextWrapping.Wrap },
                PrimaryButtonText = "Show Books",
                CloseButtonText = "Not Now",
                DefaultButton = ContentDialogButton.Primary,
                XamlRoot = XamlRoot,
            }.ShowAsync();
            if (answer2 == ContentDialogResult.Primary)
            {
                state.LibraryFolders.Add(path);
                state.Save();
                LibraryFoldersChanged?.Invoke();
            }
        }
    }

    /// <summary>The library folders changed here (a books folder was added).</summary>
    public Action? LibraryFoldersChanged { get; set; }

    private async Task ConnectWebDavAsync()
    {
        var preset = CurrentPreset;
        var name = user.Text.Trim();
        var typedServer = (preset.IsOther ? address.Text : server.Text).Trim();
        // The address is made by the core from what was typed (Other: completed with https:// and a final /).
        var made = CoreSync.PresetAddress(preset.Id, typedServer, name);
        if (!made.Ok) { ShowProblem(made.Message); return; }
        var url = made.Address;
        var typed = password.Password;
        // An empty box uses the password saved for the same user.
        var saved = typed.Length > 0 ? null : Passwords.Load(name);
        SetBusy(true);
        SetupAnswer answer;
        try { answer = await sync.CheckWebDavAsync(url, name, typed.Length > 0 ? typed : saved ?? ""); }
        finally { SetBusy(false); }
        if (!answer.Ok) { ShowProblem(answer.Message); return; }
        try
        {
            if (typed.Length > 0) Passwords.Save(name, typed);
            else if (saved is null) Passwords.Remove();
        }
        catch (Exception)
        {
            ShowProblem("The password can't be saved in Windows Credential Locker. Try again.");
            return;
        }
        if (preset.IsOther) address.Text = url;
        Save(state.Sync with { Mode = SyncMode.WebDav, Address = url, User = name, Preset = preset.Id, Server = preset.IsOther ? "" : typedServer });
    }

    /// <summary>Saves a place that passed the test and syncs; a different place than before joins its library.</summary>
    private void Save(SyncSettings next)
    {
        var before = state.Sync;
        state.Sync = next;
        state.Save();
        password.Password = "";
        password.PlaceholderText = next.Mode == SyncMode.WebDav && Passwords.Has(next.User) ? "Saved" : "";
        ShowProblem("");
        // This device's entries go up again to the new place (docs/SYNC.md).
        if (before.SamePlace(next)) sync.Run(user: true);
        else sync.JoinLibrary();
        ShowSuggestions();
        ShowStatus();
    }

    /// <summary>While a place is tested: a progress ring, and nothing that could start a second test.</summary>
    private void SetBusy(bool on)
    {
        busy = on;
        checking.Visibility = on ? Visibility.Visible : Visibility.Collapsed;
        connect.IsEnabled = !on;
        foreach (var b in new Control[] { off, folder, webDav }) b.IsEnabled = !on;
        foreach (var b in useButtons) b.IsEnabled = !on && b.Tag is false;
        if (on) ShowProblem("Checking the connection\u2026");
    }

    private void ShowProblem(string text)
    {
        problem.Text = text;
        problem.Visibility = text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        if (text.Length > 0) FrameworkElementAutomationPeer.CreatePeerForElement(problem)?.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
    }
}
