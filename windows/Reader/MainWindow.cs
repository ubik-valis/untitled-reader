using System.Diagnostics;
using System.Text.Json;
using System.Text.Json.Serialization;
using Microsoft.UI;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.Web.WebView2.Core;
using Windows.Storage.Pickers;
using Windows.Storage.Streams;
using Windows.UI.ViewManagement;

namespace UntitledReader;

/// <summary>
/// The whole app in one window: the library, the reading view for an open book, Sync and
/// Settings, under a title bar the app draws itself. Every request the web view makes for
/// https://book.local/... is answered by the core from inside the book; nothing else is loaded.
/// The shared page script reports back with messages.
/// </summary>
public sealed class MainWindow : Window
{
    private enum Screen { Library, Reader, Sync, Settings }

    // Title bar: Library (reading only), the app's name or the book's title, Contents (reading only).
    private readonly Grid titleBar = new() { MinHeight = 48 };
    private readonly Grid dragArea = new() { Background = new SolidColorBrush(Colors.Transparent) };
    private readonly StackPanel appLabel = new() { Orientation = Orientation.Horizontal, Spacing = 12, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(16, 0, 0, 0) };
    private readonly TextBlock appName = new() { Text = "Untitled Reader", FontSize = 12, VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBlock titleText = new() { FontSize = 13, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis, Margin = new Thickness(12, 0, 12, 0) };
    private readonly ColumnDefinition leftInset = new() { Width = new GridLength(0) };
    private readonly ColumnDefinition rightInset = new() { Width = new GridLength(0) };
    private readonly Button backButton = new();
    private readonly Button contentsButton = new();

    private readonly Grid screens = new();
    private LibraryView? library;
    private LibraryView.Section section = LibraryView.Section.Library;
    private string query = "";
    private SettingsPage? settingsPage;
    private SyncPage? syncPage;
    private bool syncPageStale;
    private Screen screen = Screen.Library;

    private readonly Grid reader = new() { Visibility = Visibility.Collapsed };
    private readonly WebView2 web = new();
    // Status line: chapter on the left, "Page 4 of 54, 27%" on the right (design/STYLE.md).
    private readonly Grid statusRow = new() { Padding = new Thickness(24, 4, 24, 8) };
    private readonly TextBlock chapterText = new() { FontSize = 12, TextTrimming = TextTrimming.CharacterEllipsis };
    private readonly TextBlock statusText = new() { FontSize = 12 };
    // The bar shown on a tap in the middle of the page: previous page, A-, the four themes, A+, next page.
    private readonly Border bottomBar = new()
    {
        Visibility = Visibility.Collapsed,
        HorizontalAlignment = HorizontalAlignment.Center,
        VerticalAlignment = VerticalAlignment.Bottom,
        Margin = new Thickness(16, 0, 16, 12),
        Padding = new Thickness(8, 6, 8, 6),
        BorderThickness = new Thickness(1),
    };
    private readonly Border themeGroup = new() { Padding = new Thickness(3), CornerRadius = new CornerRadius(12) };
    private readonly List<Button> barButtons = new();
    private readonly List<(Theme Theme, RadioButton Button)> themeButtons = new();
    private bool showingTheme;

    private CoreBook? book;
    private string bookId = "";
    private int spine, page, pages = 1;
    // Reached by the reader (link, contents, next chapter), not by opening: counts as reading.
    private bool movedThere;
    private double progression;
    private bool webReady;
    // The page's note editor or notes list is open: keys belong to the page then.
    private bool notesOpen;
    private readonly Stopwatch opened = new();
    private readonly State state = State.Load();
    // Sync (docs/SYNC.md): the position key of the open book, and each book file's own identifier.
    private readonly SyncManager sync;
    private string syncKey = "";
    private readonly Dictionary<string, string> identifiers = new();
    private bool syncDialogOpen;

    // The look (design/STYLE.md, "Look: Paper & Shelf") and what Windows says about colours.
    private readonly UISettings ui = new();
    private Palette look;
    private (string, bool, bool, bool) lookKey;

    public MainWindow()
    {
        Title = "Untitled Reader";
        try { AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "AppIcon.ico")); } catch { }
        look = Palette.Resolve(state.Appearance, ui, HighContrast);

        BuildTitleBar();
        BuildReader();

        sync = new SyncManager(state, DispatcherQueue, KnownPositions);
        sync.Finished += OnSynced;
        sync.Changed += () => library?.SetSync(SyncLineNow());
        // "2 min ago" moves on by itself.
        var clock = DispatcherQueue.CreateTimer();
        clock.Interval = TimeSpan.FromSeconds(30);
        clock.Tick += (_, _) => library?.SetSync(SyncLineNow());
        clock.Start();

        var root = new Grid();
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition());
        root.Children.Add(titleBar);
        Grid.SetRow(updateBar, 1);
        root.Children.Add(updateBar);
        Grid.SetRow(screens, 2);
        root.Children.Add(screens);
        screens.Children.Add(reader);
        Content = root;

        // A modern title bar: the app draws it, Windows keeps the caption buttons.
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(dragArea);
        try
        {
            if (AppWindowTitleBar.IsCustomizationSupported()) AppWindow.TitleBar.PreferredHeightOption = TitleBarHeightOption.Tall;
        }
        catch { }
        root.Loaded += (_, _) => UpdateInsets();
        root.SizeChanged += (_, _) => UpdateInsets();

        ApplyLook(force: true);
        // Follow Windows: light or dark mode, high contrast, transparency effects. These come on
        // another thread.
        var queue = DispatcherQueue;
        ui.ColorValuesChanged += (_, _) => queue.TryEnqueue(() => ApplyLook());
        ui.AdvancedEffectsEnabledChanged += (_, _) => queue.TryEnqueue(() => ApplyLook());

        updater = new Updater(state);
        updater.Ready += v => queue.TryEnqueue(() => ShowUpdate(v));
        root.Loaded += async (_, _) => await StartUpdatesAsync();

        Closed += (_, _) =>
        {
            // A downloaded update installs as the app closes: the next start is the new version.
            updater.Install(relaunch: false);
            FreeBook();
            sync.Dispose();
            clock.Stop();
        };
        // Sync when the app starts and whenever it comes to the front.
        Activated += (_, e) =>
        {
            if (e.WindowActivationState == WindowActivationState.Deactivated) return;
            sync.Run();
            // New books in the library folders show up when the app comes to the front.
            if (screen == Screen.Library) Reload();
        };
        sync.Run();
        Reload();
    }

    // ---- Updates (Updater.cs): asked once, then a quiet daily check ----

    private readonly Updater updater;
    // A plain bar, not InfoBar: like ProgressRing (67db3c4), InfoBar finds no default style in
    // this self-contained app and stopped the packaged app at start (release test, 2026-12-14).
    private readonly Border updateBar = new() { Visibility = Visibility.Collapsed, Margin = new Thickness(12, 0, 12, 4), Padding = new Thickness(12, 8, 8, 8), CornerRadius = new CornerRadius(8), BorderThickness = new Thickness(1) };
    private readonly TextBlock updateText = new() { TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center };
    private readonly StackPanel updateButtons = new() { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };

    private void ShowUpdateBar(string text, Button? action)
    {
        if (updateBar.Child is null)
        {
            var row = new Grid { ColumnSpacing = 12 };
            row.ColumnDefinitions.Add(new ColumnDefinition());
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(updateText);
            Grid.SetColumn(updateButtons, 1);
            row.Children.Add(updateButtons);
            updateBar.Child = row;
            AutomationProperties.SetLiveSetting(updateText, AutomationLiveSetting.Polite);
        }
        updateBar.Background = Palette.Brush(look.Surface);
        updateBar.BorderBrush = Palette.Brush(look.Separator);
        updateText.Foreground = Palette.Brush(look.Text);
        updateText.Text = text;
        updateButtons.Children.Clear();
        if (action is not null) updateButtons.Children.Add(action);
        var close = new Button { Content = "Close" };
        close.Click += (_, _) => updateBar.Visibility = Visibility.Collapsed;
        updateButtons.Children.Add(close);
        updateBar.Visibility = Visibility.Visible;
    }

    private async Task StartUpdatesAsync()
    {
        if (state.Update.JustUpdatedFrom.Length > 0)
        {
            var from = state.Update.JustUpdatedFrom;
            state.Update = state.Update with { JustUpdatedFrom = "" };
            state.Save();
            if (from != Updater.CurrentVersion)
            {
                ShowUpdateBar($"Updated to version {Updater.CurrentVersion}.", null);
            }
        }
        if (!Updater.Possible) return;
        if (state.Update.Automatic is null)
        {
            var answer = await new ContentDialog
            {
                Title = "Check for updates automatically?",
                Content = new TextBlock
                {
                    Text = "Once a day, Untitled Reader asks GitHub (where it is published) whether there is a new version. " +
                           "GitHub sees your internet address and the app's version; nothing else is sent. A new version downloads " +
                           "in the background, is checked against the app's signature, and installs when you close the app.\n\n" +
                           "You can change this any time in Settings.",
                    TextWrapping = TextWrapping.Wrap,
                },
                PrimaryButtonText = "Check Automatically",
                CloseButtonText = "Not Now",
                DefaultButton = ContentDialogButton.Primary,
                XamlRoot = Content.XamlRoot,
                RequestedTheme = look.ElementTheme,
            }.ShowAsync();
            state.Update = state.Update with { Automatic = answer == ContentDialogResult.Primary };
            state.Save();
        }
        if (updater.Pending is not null) ShowUpdate(state.Update.PendingVersion);
        else await updater.CheckAsync();
    }

    private void ShowUpdate(string version)
    {
        var restart = new Button { Content = "Restart Now" };
        restart.Click += (_, _) => { if (updater.Install(relaunch: true)) { FreeBook(); Application.Current.Exit(); } };
        ShowUpdateBar($"Version {version} is ready. It installs when you close the app.", restart);
    }

    /// <summary>Settings: turn automatic updates on or off, or check now.</summary>
    internal bool UpdatesPossible => Updater.Possible;
    internal bool UpdatesAutomatic
    {
        get => state.Update.Automatic == true;
        set { state.Update = state.Update with { Automatic = value }; state.Save(); if (value) _ = updater.CheckAsync(now: true); }
    }

    private static bool HighContrast
    {
        get
        {
            try { return new AccessibilitySettings().HighContrast; }
            catch { return false; }
        }
    }

    // ---- Title bar ----

    private void BuildTitleBar()
    {
        titleBar.ColumnDefinitions.Add(leftInset);
        titleBar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        titleBar.ColumnDefinitions.Add(new ColumnDefinition());
        titleBar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        titleBar.ColumnDefinitions.Add(rightInset);

        var backRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
        var chevron = new FontIcon { Glyph = "\uE76B", FontSize = 14 };
        AutomationProperties.SetAccessibilityView(chevron, AccessibilityView.Raw);
        backRow.Children.Add(chevron);
        backRow.Children.Add(new TextBlock { Text = "Library", FontSize = 13 });
        backButton.Content = backRow;
        TitleButton(backButton, "Library");
        backButton.Margin = new Thickness(6, 0, 0, 0);
        backButton.Click += (_, _) => CloseBook();
        Grid.SetColumn(backButton, 1);
        titleBar.Children.Add(backButton);

        // The drag area: the app's icon and name, or the open book's title.
        try
        {
            var icon = new Image { Width = 16, Height = 16, Source = new BitmapImage(new Uri(Path.Combine(AppContext.BaseDirectory, "Assets", "AppIcon.ico"))) };
            AutomationProperties.SetAccessibilityView(icon, AccessibilityView.Raw);
            appLabel.Children.Add(icon);
        }
        catch { }
        appLabel.Children.Add(appName);
        dragArea.Children.Add(appLabel);
        dragArea.Children.Add(titleText);
        Grid.SetColumn(dragArea, 2);
        titleBar.Children.Add(dragArea);

        contentsButton.Content = new FontIcon { Glyph = "\uE8FD", FontSize = 16 };
        TitleButton(contentsButton, "Contents");
        contentsButton.Margin = new Thickness(0, 0, 4, 0);
        contentsButton.Click += (_, _) => ShowContents();
        Grid.SetColumn(contentsButton, 3);
        titleBar.Children.Add(contentsButton);
    }

    private static void TitleButton(Button b, string name)
    {
        b.Background = new SolidColorBrush(Colors.Transparent);
        b.BorderThickness = new Thickness(0);
        b.MinWidth = 40;
        b.MinHeight = 36;
        b.Padding = new Thickness(10, 0, 10, 0);
        b.CornerRadius = new CornerRadius(Palette.ControlRadius);
        b.VerticalAlignment = VerticalAlignment.Center;
        b.Visibility = Visibility.Collapsed;
        AutomationProperties.SetName(b, name);
        ToolTipService.SetToolTip(b, name);
    }

    /// <summary>Keeps the app's title bar clear of the window's caption buttons.</summary>
    private void UpdateInsets()
    {
        try
        {
            if (Content?.XamlRoot is not { } xr || xr.RasterizationScale <= 0) return;
            var tb = AppWindow.TitleBar;
            leftInset.Width = new GridLength(tb.LeftInset / xr.RasterizationScale);
            rightInset.Width = new GridLength(tb.RightInset / xr.RasterizationScale);
        }
        catch { }
    }

    /// <summary>Title bar colours for the screen shown: the page's while reading, the look's otherwise.</summary>
    private void UpdateTitleBar()
    {
        var reading = screen == Screen.Reader;
        backButton.Visibility = contentsButton.Visibility = reading ? Visibility.Visible : Visibility.Collapsed;
        titleText.Visibility = reading ? Visibility.Visible : Visibility.Collapsed;
        appLabel.Visibility = reading ? Visibility.Collapsed : Visibility.Visible;

        Windows.UI.Color background, text, secondary, accent;
        if (reading && !look.HighContrast)
        {
            var theme = ThemeStyle.Of(PageTheme);
            background = Palette.Hex(theme.Background);
            text = Palette.Hex(theme.Text);
            secondary = Palette.Hex(theme.Secondary);
            accent = Palette.Hex(theme.Accent);
            titleBar.Background = Palette.Brush(background);
            titleBar.RequestedTheme = PageTheme == Theme.Night ? ElementTheme.Dark : ElementTheme.Light;
        }
        else
        {
            background = look.HighContrast ? look.Background : look.Glass ? Colors.Transparent : look.SurfaceRaised;
            text = look.Text;
            secondary = look.Secondary;
            accent = look.Accent;
            titleBar.Background = look.WindowBrush;
            titleBar.RequestedTheme = look.ElementTheme;
        }
        titleText.Foreground = Palette.Brush(text);
        appName.Foreground = Palette.Brush(secondary);
        foreach (var b in new[] { backButton, contentsButton })
        {
            b.Foreground = Palette.Brush(look.HighContrast ? text : accent);
            if (!look.HighContrast)
            {
                b.FocusVisualPrimaryBrush = Palette.Brush(text);
                b.FocusVisualSecondaryBrush = Palette.Brush(Windows.UI.Color.FromArgb(255, background.R, background.G, background.B));
            }
        }

        // The caption buttons (minimise, maximise, close) in the same colours.
        try
        {
            if (!AppWindowTitleBar.IsCustomizationSupported()) return;
            var tb = AppWindow.TitleBar;
            if (look.HighContrast)
            {
                tb.ButtonBackgroundColor = tb.ButtonInactiveBackgroundColor = null;
                tb.ButtonForegroundColor = tb.ButtonInactiveForegroundColor = null;
                tb.ButtonHoverBackgroundColor = tb.ButtonPressedBackgroundColor = null;
                tb.ButtonHoverForegroundColor = tb.ButtonPressedForegroundColor = null;
                return;
            }
            tb.ButtonBackgroundColor = tb.ButtonInactiveBackgroundColor = Colors.Transparent;
            tb.ButtonForegroundColor = tb.ButtonHoverForegroundColor = tb.ButtonPressedForegroundColor = text;
            tb.ButtonInactiveForegroundColor = secondary;
            tb.ButtonHoverBackgroundColor = Palette.Mix(Windows.UI.Color.FromArgb(0, text.R, text.G, text.B), text, 0.09);
            tb.ButtonPressedBackgroundColor = Palette.Mix(Windows.UI.Color.FromArgb(0, text.R, text.G, text.B), text, 0.16);
        }
        catch { }
    }

    // ---- Look ----

    /// <summary>Picks the look from the setting and Windows, and rebuilds the screens if it changed.</summary>
    private void ApplyLook(bool force = false)
    {
        var next = Palette.Resolve(state.Appearance, ui, HighContrast);
        var key = (next.Look.Key, next.Glass, next.HighContrast, next.Dark);
        // High contrast themes change colours without changing the key.
        if (!force && key == lookKey && !next.HighContrast) return;
        var pageBefore = book is null ? (Theme?)null : PageTheme;
        look = next;
        lookKey = key;

        SystemBackdrop = look.Glass ? SystemBackdrop as MicaBackdrop ?? new MicaBackdrop() : null;
        if (Content is FrameworkElement root)
        {
            root.RequestedTheme = look.ElementTheme;
            ((Panel)root).Background = look.WindowBrush;
        }

        BuildLibrary();
        if (settingsPage is not null)
        {
            screens.Children.Remove(settingsPage);
            settingsPage = null;
            if (screen == Screen.Settings) ShowScreen(Screen.Settings);
        }
        // The Sync screen keeps what someone is typing: it changes its look when next opened.
        if (screen == Screen.Sync) syncPageStale = true;
        else DropSyncPage();

        ApplyColors();
        if (book is not null && pageBefore != PageTheme) Restyle();
        UpdateTitleBar();
    }

    private void BuildLibrary()
    {
        if (library is not null)
        {
            section = library.Current;
            query = library.Query;
            screens.Children.Remove(library);
        }
        library = new LibraryView(look, section, query, b => _ = OpenAsync(b.Path), () => _ = ImportAsync(), AddSample,
            () => ShowScreen(Screen.Sync), () => ShowScreen(Screen.Settings))
        {
            Visibility = screen == Screen.Library ? Visibility.Visible : Visibility.Collapsed,
            AddFolder = () => _ = AddFolderAsync(),
            ManageFolders = () => _ = ManageFoldersAsync(),
            DropBooks = paths => _ = AddAsync(paths),
            Order = state.LibrarySort,
            OrderChanged = order => { state.LibrarySort = order; state.Save(); },
            SeriesChoices = state.SeriesChoices,
            SeriesChoicesChanged = c => { state.SeriesChoices = c; state.Save(); },
            CanRemove = b => Path.GetFullPath(b.Path).StartsWith(Path.GetFullPath(BooksFolder) + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase),
            Remove = b => _ = RemoveAsync(b),
        };
        screens.Children.Insert(0, library);
        library.SetBooks(Entries());
        library.SetSync(SyncLineNow());
    }

    private void DropSyncPage()
    {
        if (syncPage is null) return;
        syncPage.Detach();
        screens.Children.Remove(syncPage);
        syncPage = null;
        syncPageStale = false;
    }

    private void ShowScreen(Screen next)
    {
        if (next != Screen.Sync && syncPageStale) DropSyncPage();
        if (next == Screen.Sync && syncPage is null)
        {
            syncPage = new SyncPage(this, state, sync, look, () => ShowScreen(Screen.Library)) { LibraryFoldersChanged = Reload };
            screens.Children.Add(syncPage);
        }
        if (next == Screen.Settings && settingsPage is null)
        {
            settingsPage = new SettingsPage(look, state.Appearance, ui, ChooseAppearance, () => ShowScreen(Screen.Library),
                UpdatesPossible, UpdatesAutomatic, on => UpdatesAutomatic = on);
            screens.Children.Add(settingsPage);
        }
        if (next == Screen.Sync) syncPage!.Refresh();
        var was = screen;
        screen = next;
        if (library is not null) library.Visibility = next == Screen.Library ? Visibility.Visible : Visibility.Collapsed;
        reader.Visibility = next == Screen.Reader ? Visibility.Visible : Visibility.Collapsed;
        if (syncPage is not null) syncPage.Visibility = next == Screen.Sync ? Visibility.Visible : Visibility.Collapsed;
        if (settingsPage is not null) settingsPage.Visibility = next == Screen.Settings ? Visibility.Visible : Visibility.Collapsed;
        UpdateTitleBar();
        if (next == Screen.Library && was != Screen.Library && was != Screen.Reader) library?.FocusSection();
    }

    private void ChooseAppearance(string key)
    {
        if (key == state.Appearance) return;
        state.Appearance = key;
        // The new look's page theme applies until someone picks another in the reader.
        state.ThemeChosen = false;
        state.Save();
        ApplyLook(force: true);
        settingsPage?.FocusChoice(key);
    }

    // ---- Library ----

    /// <summary>Every saved position as a sync key and value, for books still in the library.</summary>
    private List<(string Key, string Value)> KnownPositions() =>
        state.Positions
            .Where(p => identifiers.ContainsKey(p.Key))
            .Select(p => (CoreSync.BookKey(identifiers[p.Key], p.Key), CoreSync.PositionValue(p.Value.Spine, p.Value.Progression)))
            .ToList();

    private static string ThemeName(Theme t) => t.ToString().ToLowerInvariant();

    /// <summary>After a sync: apply a newly synced theme, or ask what to do when the library changed.</summary>
    private async void OnSynced(SyncResult result, string? theme)
    {
        if (result.Ok)
        {
            // Only a theme someone picked since the last sync; the look's own page theme stays otherwise.
            if (theme is not null && theme != state.SyncedTheme)
            {
                state.SyncedTheme = theme;
                if (ThemeStyle.FromKey(theme) is Theme chosen && (chosen != PageTheme || !state.ThemeIsChosen)) ChooseTheme(chosen, fromSync: true);
                else state.Save();
            }
            return;
        }
        if (!result.LibraryChanged || syncDialogOpen || Content.XamlRoot is null) return;
        syncDialogOpen = true;
        try
        {
            var dialog = new ContentDialog
            {
                Title = "This folder holds a different library. Sync with it?",
                PrimaryButtonText = "Sync with this folder",
                SecondaryButtonText = "Turn off sync",
                XamlRoot = Content.XamlRoot,
                RequestedTheme = look.ElementTheme,
            };
            var answer = await dialog.ShowAsync();
            if (answer == ContentDialogResult.Primary) sync.JoinLibrary();
            else if (answer == ContentDialogResult.Secondary)
            {
                sync.TurnOff();
                if (screen == Screen.Sync) syncPage?.Refresh();
            }
        }
        catch (Exception)
        {
            // Another dialog is open; the status line on the Sync screen still says what happened.
        }
        finally
        {
            syncDialogOpen = false;
        }
    }

    /// <summary>The sidebar's sync line: tick, "Synced", "OneDrive, 2 min ago" (design/STYLE.md).</summary>
    private SyncLine SyncLineNow()
    {
        if (!sync.IsOn) return new SyncLine(SyncLineKind.Off, "Sync is off", "Set up sync");
        var where = Provider(state.Sync);
        if (sync.IsRunning) return new SyncLine(SyncLineKind.Running, "Syncing\u2026", where);
        if (sync.Last is { Ok: false }) return new SyncLine(SyncLineKind.Problem, "Not synced", "Open Sync to see why");
        if (sync.LastSynced is DateTime at) return new SyncLine(SyncLineKind.Synced, "Synced", $"{where} \u00B7 {Ago(at)}");
        return new SyncLine(SyncLineKind.Off, "Not synced yet", where);
    }

    private static string Provider(SyncSettings s)
    {
        if (s.Mode == SyncMode.WebDav) return "WebDAV";
        foreach (var known in new[] { "OneDrive", "Dropbox", "Nextcloud", "ownCloud", "Syncthing", "Google Drive", "iCloud Drive", "pCloud", "Box" })
            if (s.Folder.Contains(known, StringComparison.OrdinalIgnoreCase)) return known;
        var name = Path.GetFileName(s.Folder.TrimEnd('\\', '/'));
        return name.Length > 0 ? name : "Folder";
    }

    private static string Ago(DateTime at)
    {
        var d = DateTime.Now - at;
        if (d < TimeSpan.FromMinutes(1)) return "just now";
        if (d < TimeSpan.FromHours(1)) return $"{(int)d.TotalMinutes} min ago";
        if (d < TimeSpan.FromDays(1)) return $"{(int)d.TotalHours} h ago";
        return at.ToString("d");
    }

    private static string Folder
    {
        get
        {
            var dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "UntitledReader");
            Directory.CreateDirectory(Path.Combine(dir, "Books"));
            return dir;
        }
    }

    private static string BooksFolder => Path.Combine(Folder, "Books");

    // ---- The library: the app's own Books folder and any number of library folders ----
    // Books in library folders are read where they are (nothing is copied), and new books there
    // show up by themselves. Finding the files and reading each book's details run off the UI
    // thread, so a big library never freezes the window.

    private static readonly string[] BookKinds = [".epub"];
    private static readonly string[] PdfKinds = [".pdf"];
    private static readonly string[] OtherKinds = [".mobi", ".azw3", ".azw", ".cbz", ".fb2", ".djvu"];

    /// <summary>What a book says about itself, read once (by file name, size and date).</summary>
    private sealed record Meta(string Title, string Authors, string Identifier, byte[]? Cover, string CoverMime,
        string Series = "", double? SeriesIndex = null, string AuthorSort = "");

    private readonly System.Collections.Concurrent.ConcurrentDictionary<string, Meta> metas = new();
    private readonly Dictionary<string, ImageSource?> covers = new();
    private List<string> files = [];
    private int reloadRound;
    private bool reading;

    private static string KeyOf(string path)
    {
        try { var f = new FileInfo(path); return $"{f.Name}|{f.Length}|{f.LastWriteTimeUtc.Ticks}"; }
        catch { return Path.GetFileName(path); }
    }

    /// <summary>The book files: the app's folder first, then each library folder and its folders.
    /// The same book (name and size) in two places shows once.</summary>
    private static List<string> FindBooks(IEnumerable<string> folders)
    {
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var list = new List<string>();
        void Take(string f)
        {
            try { var fi = new FileInfo(f); if (seen.Add(fi.Name + "|" + fi.Length)) list.Add(f); } catch { }
        }
        foreach (var f in Directory.EnumerateFiles(BooksFolder, "*.epub")) Take(f);
        var options = new EnumerationOptions { RecurseSubdirectories = true, IgnoreInaccessible = true, AttributesToSkip = FileAttributes.Hidden | FileAttributes.System };
        foreach (var dir in folders)
        {
            if (!Directory.Exists(dir)) continue;
            try { foreach (var f in Directory.EnumerateFiles(dir, "*.epub", options)) Take(f); } catch { }
        }
        return list;
    }

    private void Reload()
    {
        var round = ++reloadRound;
        var folders = state.LibraryFolders.ToList();
        var queue = DispatcherQueue;
        Task.Run(() =>
        {
            List<string> found;
            try { found = FindBooks(folders); } catch { found = []; }
            queue.TryEnqueue(() =>
            {
                if (round != reloadRound) return;
                files = found;
                library?.SetBooks(Entries());
                ReadMissing();
            });
        });
    }

    /// <summary>Reads the details of books not read yet, 10 at a time, in the background.</summary>
    private void ReadMissing()
    {
        if (reading) return;
        var missing = files.Where(f => !metas.ContainsKey(KeyOf(f))).ToList();
        if (missing.Count == 0) return;
        reading = true;
        var queue = DispatcherQueue;
        Task.Run(() =>
        {
            for (var i = 0; i < missing.Count; i++)
            {
                var path = missing[i];
                metas[KeyOf(path)] = ReadMeta(path);
                if (i % 10 == 9 || i == missing.Count - 1) queue.TryEnqueue(() => library?.SetBooks(Entries()));
            }
            queue.TryEnqueue(() => { reading = false; ReadMissing(); });
        });
    }

    /// <summary>The core keeps book details and the app small cover pictures between launches,
    /// so a big library shows without opening every book again.</summary>
    private static string ShelfCache => Path.Combine(Folder, "Cache", "Shelf");
    /// <summary>Dictionaries the person added (Windows has no system dictionary to look words up in).</summary>
    private static string DictionaryFolder => Path.Combine(Folder, "Dictionaries");

    private static Meta ReadMeta(string path)
    {
        try
        {
            var info = CoreBook.Shelf(ShelfCache, path);
            byte[]? cover = null;
            var mime = "";
            if (info.Thumb.Length > 0 && File.Exists(info.Thumb))
            {
                cover = File.ReadAllBytes(info.Thumb);
                mime = "image/png";
            }
            else if (info.Cover)
            {
                using var b = CoreBook.Open(path);
                if (b.Cover is not null && b.Resource("/" + b.Cover) is { } found)
                {
                    cover = found.Bytes;
                    mime = found.Mime;
                    if (info.Thumb.Length > 0 && !mime.StartsWith("image/svg", StringComparison.OrdinalIgnoreCase) && Thumbnail(cover) is { } small)
                    {
                        try
                        {
                            Directory.CreateDirectory(Path.GetDirectoryName(info.Thumb)!);
                            File.WriteAllBytes(info.Thumb, small);
                        }
                        catch (IOException) { }
                        catch (UnauthorizedAccessException) { }
                    }
                }
            }
            return new Meta(info.Title, string.Join(", ", info.Authors), info.Identifier, cover, mime, info.Series, info.SeriesIndex, info.AuthorSort);
        }
        catch
        {
            return new Meta("", "", "", null, "");
        }
    }

    /// <summary>A cover picture made small (PNG, 264 px wide, as the library shows it), or null.
    /// Runs on a background thread.</summary>
    private static byte[]? Thumbnail(byte[] picture)
    {
        try
        {
            using var input = new InMemoryRandomAccessStream();
            using (var writer = new DataWriter(input.GetOutputStreamAt(0)))
            {
                writer.WriteBytes(picture);
                writer.StoreAsync().AsTask().GetAwaiter().GetResult();
                writer.DetachStream();
            }
            input.Seek(0);
            var decoder = Windows.Graphics.Imaging.BitmapDecoder.CreateAsync(input).AsTask().GetAwaiter().GetResult();
            if (decoder.PixelWidth == 0 || decoder.PixelHeight == 0) return null;
            var width = Math.Min(264u, decoder.PixelWidth);
            var height = Math.Max(1u, (uint)((ulong)decoder.PixelHeight * width / decoder.PixelWidth));
            var transform = new Windows.Graphics.Imaging.BitmapTransform { ScaledWidth = width, ScaledHeight = height, InterpolationMode = Windows.Graphics.Imaging.BitmapInterpolationMode.Fant };
            using var pixels = decoder.GetSoftwareBitmapAsync(Windows.Graphics.Imaging.BitmapPixelFormat.Bgra8, Windows.Graphics.Imaging.BitmapAlphaMode.Premultiplied,
                transform, Windows.Graphics.Imaging.ExifOrientationMode.RespectExifOrientation, Windows.Graphics.Imaging.ColorManagementMode.DoNotColorManage).AsTask().GetAwaiter().GetResult();
            using var output = new InMemoryRandomAccessStream();
            var encoder = Windows.Graphics.Imaging.BitmapEncoder.CreateAsync(Windows.Graphics.Imaging.BitmapEncoder.PngEncoderId, output).AsTask().GetAwaiter().GetResult();
            encoder.SetSoftwareBitmap(pixels);
            encoder.FlushAsync().AsTask().GetAwaiter().GetResult();
            var bytes = new byte[output.Size];
            using (var reader = new DataReader(output.GetInputStreamAt(0)))
            {
                reader.LoadAsync((uint)output.Size).AsTask().GetAwaiter().GetResult();
                reader.ReadBytes(bytes);
            }
            return bytes;
        }
        catch
        {
            return null;
        }
    }

    /// <summary>The books on the shelf: most recently read first, then by title (design/STYLE.md).</summary>
    private List<BookEntry> Entries() =>
        files
            .Select(f =>
            {
                var name = Path.GetFileName(f);
                var key = KeyOf(f);
                var title = Path.GetFileNameWithoutExtension(f);
                var authors = "";
                Meta? known = null;
                ImageSource? cover = null;
                if (metas.TryGetValue(key, out var m))
                {
                    // The book's own title; the file name only if it has none.
                    if (m.Title.Length > 0) title = m.Title;
                    authors = m.Authors;
                    known = m;
                    if (m.Identifier.Length > 0) identifiers[name] = m.Identifier;
                    if (!covers.TryGetValue(key, out cover)) covers[key] = cover = m.Cover is null ? null : CoverImage(m.Cover, m.CoverMime);
                }
                return new BookEntry(f, name, title, authors, cover, state.Positions.GetValueOrDefault(name),
                    known?.Series ?? "", known?.SeriesIndex, known?.AuthorSort ?? "");
            })
            .OrderByDescending(b => b.Position?.ReadAt ?? 0)
            .ThenBy(b => b.Title, StringComparer.CurrentCultureIgnoreCase)
            .ToList();

    /// <summary>A cover picture from its bytes (made on the UI thread), or null.</summary>
    private static ImageSource? CoverImage(byte[] bytes, string mime)
    {
        var found = (Bytes: bytes, Mime: mime);
        try
        {
            var stream = new InMemoryRandomAccessStream();
            using (var writer = new DataWriter(stream.GetOutputStreamAt(0)))
            {
                writer.WriteBytes(found.Bytes);
                writer.StoreAsync().AsTask().GetAwaiter().GetResult();
                writer.DetachStream();
            }
            stream.Seek(0);
            if (found.Mime.StartsWith("image/svg", StringComparison.OrdinalIgnoreCase))
            {
                var svg = new SvgImageSource { RasterizePixelWidth = 264 };
                _ = svg.SetSourceAsync(stream);
                return svg;
            }
            // A picture that can't be read leaves the plain cover showing underneath.
            var bitmap = new BitmapImage { DecodePixelWidth = 264, DecodePixelType = DecodePixelType.Logical };
            _ = bitmap.SetSourceAsync(stream);
            return bitmap;
        }
        catch
        {
            return null;
        }
    }

    /// <summary>Removes the app's own copy of a book, to the Recycle Bin. Highlights, notes and the
    /// reading position are kept (they belong to the book, not the file).</summary>
    private async Task RemoveAsync(BookEntry b)
    {
        var ask = new ContentDialog
        {
            Title = $"Remove \u201C{b.Title}\u201D from the library?",
            Content = "The book file goes to the Recycle Bin. Highlights, notes and where you are in the book are kept.",
            PrimaryButtonText = "Remove",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
            XamlRoot = Content.XamlRoot,
            RequestedTheme = look.ElementTheme,
        };
        if (await ask.ShowAsync() != ContentDialogResult.Primary) return;
        try
        {
            var file = await Windows.Storage.StorageFile.GetFileFromPathAsync(b.Path);
            await file.DeleteAsync(Windows.Storage.StorageDeleteOption.Default);
        }
        catch (Exception e)
        {
            await new ContentDialog { Title = "The book couldn't be removed", Content = e.Message, CloseButtonText = "OK", XamlRoot = Content.XamlRoot, RequestedTheme = look.ElementTheme }.ShowAsync();
        }
        Reload();
    }

    private async Task ImportAsync()
    {
        var picker = new FileOpenPicker();
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(this));
        foreach (var k in BookKinds.Concat(PdfKinds).Concat(OtherKinds)) picker.FileTypeFilter.Add(k);
        var picked = await picker.PickMultipleFilesAsync();
        if (picked.Count > 0) await AddAsync(picked.Select(f => f.Path).ToList());
    }

    /// <summary>Adds a folder to the library: its books stay where they are.</summary>
    private async Task AddFolderAsync()
    {
        var picker = new FolderPicker();
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(this));
        picker.FileTypeFilter.Add("*");
        var picked = await picker.PickSingleFolderAsync();
        if (picked is not null) await AddAsync([picked.Path]);
    }

    /// <summary>
    /// Files are copied into the app's folder (in the background, skipping books already here);
    /// folders become library folders, as many as wanted. A summary says what happened.
    /// </summary>
    private async Task AddAsync(List<string> paths)
    {
        var newFolders = paths.Where(Directory.Exists).Where(d => !state.LibraryFolders.Contains(d, StringComparer.OrdinalIgnoreCase)).ToList();
        var filesIn = paths.Where(File.Exists).ToList();
        var books = filesIn.Where(f => BookKinds.Contains(Path.GetExtension(f).ToLowerInvariant())).ToList();
        var pdfs = filesIn.Count(f => PdfKinds.Contains(Path.GetExtension(f).ToLowerInvariant()));
        var others = filesIn.Count - books.Count - pdfs;
        var parts = new List<string>();
        if (newFolders.Count > 0)
        {
            state.LibraryFolders.AddRange(newFolders);
            state.Save();
            var count = await Task.Run(() => newFolders.Sum(d =>
            {
                try { return Directory.EnumerateFiles(d, "*.epub", new EnumerationOptions { RecurseSubdirectories = true, IgnoreInaccessible = true }).Count(); }
                catch { return 0; }
            }));
            parts.Add(newFolders.Count == 1
                ? $"Added the folder \u201c{Path.GetFileName(newFolders[0].TrimEnd('\\'))}\u201d with {count} book{(count == 1 ? "" : "s")}. The books stay where they are, and new books there show up by themselves."
                : $"Added {newFolders.Count} folders with {count} books. The books stay where they are, and new books there show up by themselves.");
        }
        if (books.Count > 0)
        {
            var (added, had, failed) = await Task.Run(() =>
            {
                int a = 0, h = 0;
                var f = new List<string>();
                foreach (var src in books)
                {
                    var dest = Path.Combine(BooksFolder, Path.GetFileName(src));
                    try
                    {
                        if (File.Exists(dest) && new FileInfo(dest).Length == new FileInfo(src).Length) { h++; continue; }
                        // A different book with the same name gets " 2" instead of replacing it.
                        var n = 2;
                        while (File.Exists(dest)) dest = Path.Combine(BooksFolder, $"{Path.GetFileNameWithoutExtension(src)} {n++}.epub");
                        var temp = Path.Combine(BooksFolder, ".incoming-" + Guid.NewGuid().ToString("N"));
                        try { File.Copy(src, temp); File.Move(temp, dest); a++; }
                        catch { File.Delete(temp); throw; }
                    }
                    catch (Exception e) { f.Add($"{Path.GetFileName(src)} ({e.Message})"); }
                }
                return (a, h, f);
            });
            if (added > 0) parts.Add($"Added {added} book{(added == 1 ? "" : "s")}.");
            if (had > 0) parts.Add($"{had} {(had == 1 ? "was" : "were")} already in your library.");
            if (failed.Count > 0) parts.Add("Couldn't add: " + string.Join("; ", failed.Take(5)) + ".");
        }
        if (pdfs > 0) parts.Add($"{pdfs} PDF{(pdfs == 1 ? "" : "s")} can't be read on Windows yet. The Mac and iPhone apps can convert PDFs to EPUB.");
        if (others > 0) parts.Add($"{others} file{(others == 1 ? " is" : "s are")} in a format this app can't open yet (MOBI, AZW3, CBZ, FB2).");
        Reload();
        // A few books that just worked need no message: they are on the shelf.
        if (parts.Count > 0 && !(newFolders.Count == 0 && books.Count <= 3 && pdfs == 0 && others == 0 && parts.Count == 1 && parts[0].StartsWith("Added")))
            await new ContentDialog { Title = "Books added", Content = new TextBlock { Text = string.Join("\n\n", parts), TextWrapping = TextWrapping.Wrap }, CloseButtonText = "OK", XamlRoot = Content.XamlRoot, RequestedTheme = look.ElementTheme }.ShowAsync();
    }

    /// <summary>The library folders, each with Remove (its books leave the shelf; the files stay).</summary>
    private async Task ManageFoldersAsync()
    {
        var list = new StackPanel { Spacing = 8, MinWidth = 420 };
        var dialog = new ContentDialog { Title = "Library folders", Content = list, PrimaryButtonText = "Add a folder\u2026", CloseButtonText = "Done", XamlRoot = Content.XamlRoot, RequestedTheme = look.ElementTheme };
        void Fill()
        {
            list.Children.Clear();
            if (state.LibraryFolders.Count == 0)
                list.Children.Add(new TextBlock { Text = "No library folders yet. Books in a library folder stay where they are, and new books there show up by themselves.", TextWrapping = TextWrapping.Wrap });
            foreach (var dir in state.LibraryFolders.ToList())
            {
                var row = new Grid { ColumnSpacing = 8 };
                row.ColumnDefinitions.Add(new ColumnDefinition());
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                row.Children.Add(new TextBlock { Text = dir, TextTrimming = TextTrimming.CharacterEllipsis, VerticalAlignment = VerticalAlignment.Center });
                var remove = new Button { Content = "Remove" };
                AutomationProperties.SetName(remove, "Remove " + dir);
                remove.Click += (_, _) => { state.LibraryFolders.Remove(dir); state.Save(); Reload(); Fill(); };
                Grid.SetColumn(remove, 1);
                row.Children.Add(remove);
                list.Children.Add(row);
            }
        }
        Fill();
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) await AddFolderAsync();
    }

    private void AddSample()
    {
        _ = AddAsync([Path.Combine(AppContext.BaseDirectory, "long-sample.epub")]);
    }

    // ---- Reader ----

    private void BuildReader()
    {
        reader.RowDefinitions.Add(new RowDefinition());
        reader.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        reader.Children.Add(web);
        statusRow.ColumnDefinitions.Add(new ColumnDefinition());
        statusRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Grid.SetColumn(statusText, 1);
        statusRow.Children.Add(chapterText);
        statusRow.Children.Add(statusText);
        Grid.SetRow(statusRow, 1);
        reader.Children.Add(statusRow);

        // Bottom bar: previous page, the four themes, text settings, next page, search,
        // bookmark, notes and highlights.
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        row.Children.Add(BarButton(new FontIcon { Glyph = "\uE76B", FontSize = 14 }, "Previous page", () => _ = web.CoreWebView2?.ExecuteScriptAsync("reader.prev()")));
        // A four-way choice, so the current theme is always visible (design/STYLE.md).
        var themes = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 2 };
        foreach (var t in Enum.GetValues<Theme>())
        {
            var label = ThemeStyle.Of(t).Label;
            var b = Palette.PillButton(label, label, "PageTheme", PaintTheme);
            // Minimum sizes only, so the labels grow with Windows' text size.
            b.MinWidth = 68;
            b.MinHeight = 30;
            b.Padding = new Thickness(10, 4, 10, 4);
            b.FontSize = 13;
            b.CornerRadius = new CornerRadius(9);
            b.Checked += (_, _) => { if (!showingTheme) ChooseTheme(t); };
            // Panels aren't seen by screen readers, so each choice says what it chooses.
            AutomationProperties.SetHelpText(b, "Theme");
            AutomationProperties.SetPositionInSet(b, themeButtons.Count + 1);
            AutomationProperties.SetSizeOfSet(b, Enum.GetValues<Theme>().Length);
            themeButtons.Add((t, b));
            themes.Children.Add(b);
        }
        themeGroup.Child = themes;
        row.Children.Add(themeGroup);
        // "Aa": the page's text settings (size, font, spacing, margins, alignment, publisher styles).
        row.Children.Add(BarButton("Aa", "Text settings", () =>
        {
            ShowControls(false);
            _ = web.CoreWebView2?.ExecuteScriptAsync("reader.typography()");
            web.Focus(FocusState.Programmatic);
        }));
        row.Children.Add(BarButton(new FontIcon { Glyph = "\uE76C", FontSize = 14 }, "Next page", () => _ = web.CoreWebView2?.ExecuteScriptAsync("reader.next()")));
        var searchButton = BarButton(new FontIcon { Glyph = "\uE721", FontSize = 16 }, "Search in book (Ctrl+F)", ShowSearch);
        searchButton.KeyboardAccelerators.Add(new Microsoft.UI.Xaml.Input.KeyboardAccelerator { Key = Windows.System.VirtualKey.F, Modifiers = Windows.System.VirtualKeyModifiers.Control });
        row.Children.Add(searchButton);
        row.Children.Add(BarButton(new FontIcon { Glyph = "\uE767", FontSize = 16 }, "Read aloud", () =>
        {
            ShowControls(false);
            _ = web.CoreWebView2?.ExecuteScriptAsync("reader.readAloud()");
            web.Focus(FocusState.Programmatic);
        }));
        row.Children.Add(BarButton(new FontIcon { Glyph = "\uE8A4", FontSize = 16 }, "Bookmark page", () => _ = web.CoreWebView2?.ExecuteScriptAsync("reader.bookmark()")));
        row.Children.Add(BarButton(new FontIcon { Glyph = "\uE70B", FontSize = 16 }, "Notes and highlights", () =>
        {
            ShowControls(false);
            _ = web.CoreWebView2?.ExecuteScriptAsync("reader.notebook()");
        }));
        bottomBar.Child = row;
        reader.Children.Add(bottomBar);
        reader.KeyDown += OnKey;
    }

    private Button BarButton(object content, string name, Action action)
    {
        var b = new Button
        {
            Content = content,
            FontSize = 16,
            MinWidth = 40,
            MinHeight = 36,
            Padding = new Thickness(8, 2, 8, 2),
            Background = new SolidColorBrush(Colors.Transparent),
            BorderThickness = new Thickness(0),
            CornerRadius = new CornerRadius(Palette.ControlRadius),
        };
        AutomationProperties.SetName(b, name);
        ToolTipService.SetToolTip(b, name);
        b.Click += (_, _) => action();
        barButtons.Add(b);
        return b;
    }

    /// <summary>The page theme: the one picked in the reader, else the look's (Paper and Glass: Sepia).</summary>
    private Theme PageTheme => state.ThemeIsChosen ? state.Settings.Theme : look.Look.Page;

    private ReadingSettings Effective => state.Settings with { Theme = PageTheme };

    private void ShowControls(bool show) => bottomBar.Visibility = show ? Visibility.Visible : Visibility.Collapsed;

    private async Task OpenAsync(string path)
    {
        try
        {
            // A book in a cloud folder may download first: never on the UI thread.
            CoreBook.Pace = state.Pace;
            book = await Task.Run(() => CoreBook.Open(path));
        }
        catch (Exception e)
        {
            await new ContentDialog { Title = "Can't open the book", Content = e.Message, CloseButtonText = "OK", XamlRoot = Content.XamlRoot, RequestedTheme = look.ElementTheme }.ShowAsync();
            return;
        }
        opened.Restart();
        bookId = Path.GetFileName(path);
        identifiers[bookId] = book.Identifier;
        syncKey = CoreSync.BookKey(book.Identifier, bookId);
        titleText.Text = book.Title;
        chapterText.Text = statusText.Text = "";
        book.Apply(Effective);
        ShowScreen(Screen.Reader);
        ApplyColors();
        await EnsureWebAsync();
        var (savedSpine, savedProgression) = state.Positions.TryGetValue(bookId, out var p) ? (p.Spine, p.Progression) : (0, 0.0);
        // The synced position is the newest from any device.
        if (CoreSync.ParsePosition(await sync.GetAsync(syncKey)) is (int syncedSpine, double syncedProgression))
            (savedSpine, savedProgression) = (syncedSpine, syncedProgression);
        if (book is null) return;
        Load(Math.Clamp(savedSpine, 0, book.Spine.Count - 1), $"rp={savedProgression.ToString(System.Globalization.CultureInfo.InvariantCulture)}");
        movedThere = false;
        web.Focus(FocusState.Programmatic);
    }

    // ---- Read aloud: the page picks the sentences; a system voice speaks them ----

    private Speaker? speaker;

    private Speaker Voice
    {
        get
        {
            if (speaker is not null) return speaker;
            speaker = new Speaker();
            speaker.Finished += id => DispatcherQueue.TryEnqueue(() =>
            {
                if (webReady) _ = web.CoreWebView2.ExecuteScriptAsync("reader.spoken(" + System.Text.Json.JsonSerializer.Serialize(id) + ")");
            });
            speaker.Failed += note => DispatcherQueue.TryEnqueue(() =>
            {
                if (webReady) _ = web.CoreWebView2.ExecuteScriptAsync("reader.stopReading(" + System.Text.Json.JsonSerializer.Serialize(note) + ")");
            });
            return speaker;
        }
    }

    private void CloseBook()
    {
        speaker?.Stop();
        ShowControls(false);
        ShowScreen(Screen.Library);
        if (webReady) web.CoreWebView2.Navigate("about:blank");
        FreeBook();
        syncKey = "";
        notesOpen = false;
        Reload();
        library?.FocusSection();
        sync.Run();
    }

    /// <summary>Frees the open book once no annotations call is using it any more.</summary>
    private void FreeBook()
    {
        var closing = book;
        book = null;
        if (closing is null) return;
        _ = Task.WhenAll(sync.AnnotationsDone, searching).ContinueWith(_ => closing.Dispose(), CancellationToken.None, TaskContinuationOptions.None, TaskScheduler.Default);
    }

    private async Task EnsureWebAsync()
    {
        if (webReady) return;
        var data = Path.Combine(Folder, "WebView2");
        var env = await CoreWebView2Environment.CreateWithOptionsAsync(null, data, new CoreWebView2EnvironmentOptions());
        await web.EnsureCoreWebView2Async(env);
        var core = web.CoreWebView2;
        var s = core.Settings;
        s.AreDefaultContextMenusEnabled = false;
        s.IsStatusBarEnabled = false;
        s.IsZoomControlEnabled = false;
        s.IsGeneralAutofillEnabled = false;
        s.IsPasswordAutosaveEnabled = false;
        s.AreBrowserAcceleratorKeysEnabled = false;
#if !DEBUG
        s.AreDevToolsEnabled = false;
#endif
        core.AddWebResourceRequestedFilter(CoreBook.Origin + "/*", CoreWebView2WebResourceContext.All);
        core.WebResourceRequested += OnResource;
        core.NavigationStarting += (_, e) =>
        {
            if (!e.Uri.StartsWith(CoreBook.Origin + "/", StringComparison.Ordinal) && e.Uri != "about:blank") e.Cancel = true;
        };
        core.NewWindowRequested += (_, e) => e.Handled = true;
        core.WebMessageReceived += (_, e) => Handle(e.TryGetWebMessageAsString());
        webReady = true;
    }

    private void OnResource(CoreWebView2 sender, CoreWebView2WebResourceRequestedEventArgs e)
    {
        var path = Uri.UnescapeDataString(new Uri(e.Request.Uri).AbsolutePath);
        var found = book?.Resource(path);
        if (found is null)
        {
            e.Response = sender.Environment.CreateWebResourceResponse(null, 404, "Not Found", "");
            return;
        }
        var stream = new InMemoryRandomAccessStream();
        using (var writer = new DataWriter(stream.GetOutputStreamAt(0)))
        {
            writer.WriteBytes(found.Value.Bytes);
            writer.StoreAsync().AsTask().GetAwaiter().GetResult();
            writer.DetachStream();
        }
        stream.Seek(0);
        e.Response = sender.Environment.CreateWebResourceResponse(stream, 200, "OK",
            $"Content-Type: {found.Value.Mime}\r\nCache-Control: no-store");
    }

    private void Load(int index, string fragment)
    {
        if (book is null || index < 0 || index >= book.Spine.Count) return;
        spine = index;
        movedThere = true;
        var href = string.Join('/', book.Spine[index].Split('/').Select(Uri.EscapeDataString));
        web.CoreWebView2.Navigate($"{CoreBook.Origin}/{href}#{fragment}");
    }

    private void Go(string href)
    {
        if (book?.SpineIndex(href) is not int i) return;
        var hash = href.Contains('#') ? href[(href.IndexOf('#') + 1)..] : "rp=0";
        Load(i, hash);
    }

    /// <summary>Someone picked a page theme in the reader (or one came from sync).</summary>
    private void ChooseTheme(Theme t, bool fromSync = false)
    {
        var changed = t != PageTheme || !state.ThemeIsChosen;
        state.Settings = state.Settings with { Theme = t };
        state.ThemeChosen = true;
        if (!fromSync && changed)
        {
            sync.Set(CoreSync.ThemeKey, ThemeName(t));
            state.SyncedTheme = ThemeName(t);
        }
        state.Save();
        Restyle();
    }

    /// <summary>Keeps the text settings the page sent and lays the page out again with them.</summary>
    private void SetTypography(string value)
    {
        if (!ReadingSettings.IsTypography(value) || value == state.Settings.Typography) return;
        state.Settings = state.Settings with { Typography = value };
        state.Save();
        Restyle();
    }

    private void Restyle()
    {
        ApplyColors();
        UpdateTitleBar();
        if (book is null) return;
        book.Apply(Effective);
        _ = web.CoreWebView2?.ExecuteScriptAsync("reader.restyle()");
    }

    /// <summary>The reading view in the page theme's colours, from the core (design/STYLE.md, "Page themes").</summary>
    private void ApplyColors()
    {
        var style = ThemeStyle.Of(PageTheme);
        var hc = look.HighContrast;
        var bg = hc ? look.Background : Palette.Hex(style.Background);
        var text = hc ? look.Text : Palette.Hex(style.Text);
        var secondary = hc ? look.Text : Palette.Hex(style.Secondary);
        var accent = hc ? look.Text : Palette.Hex(style.Accent);
        reader.Background = Palette.Brush(Palette.Hex(style.Background));
        web.DefaultBackgroundColor = Palette.Hex(style.Background);
        statusRow.Background = Palette.Brush(bg);
        chapterText.Foreground = statusText.Foreground = Palette.Brush(secondary);
        bottomBar.Background = look.BarBrush(style);
        bottomBar.BorderBrush = Palette.Brush(hc ? text : Windows.UI.Color.FromArgb(31, text.R, text.G, text.B));
        bottomBar.CornerRadius = new CornerRadius(look.Glass ? 22 : 14);
        themeGroup.Background = Palette.Brush(hc ? bg : Windows.UI.Color.FromArgb(18, text.R, text.G, text.B));
        foreach (var b in barButtons)
        {
            b.Foreground = Palette.Brush(accent);
            if (!hc)
            {
                b.FocusVisualPrimaryBrush = Palette.Brush(text);
                b.FocusVisualSecondaryBrush = Palette.Brush(Palette.Hex(style.Bar));
            }
        }
        reader.RequestedTheme = hc ? ElementTheme.Default : PageTheme == Theme.Night ? ElementTheme.Dark : ElementTheme.Light;

        // The chosen theme is checked, which also says "selected" to screen readers.
        showingTheme = true;
        foreach (var (t, b) in themeButtons)
        {
            b.IsChecked = t == PageTheme;
            PaintTheme(b, b.IsChecked == true);
        }
        showingTheme = false;
    }

    private void PaintTheme(RadioButton b, bool on)
    {
        if (look is null) return;
        var style = ThemeStyle.Of(PageTheme);
        if (look.HighContrast)
        {
            b.Background = on ? Palette.Brush(look.Accent) : new SolidColorBrush(Colors.Transparent);
            b.Foreground = Palette.Brush(on ? look.OnAccent : look.Text);
            return;
        }
        b.Background = on ? Palette.Brush(Palette.Hex(style.Accent)) : new SolidColorBrush(Colors.Transparent);
        b.Foreground = Palette.Brush(Palette.Hex(on ? style.Bar : style.Text));
        b.FontWeight = on ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal;
        b.FocusVisualPrimaryBrush = Palette.Brush(Palette.Hex(style.Text));
        b.FocusVisualSecondaryBrush = Palette.Brush(Palette.Hex(style.Bar));
    }

    private async void ShowContents()
    {
        if (book is null) return;
        var list = new ListView { IsItemClickEnabled = true, MaxHeight = 480, SelectionMode = ListViewSelectionMode.None };
        AutomationProperties.SetName(list, "Contents");
        list.ItemsSource = book.Toc.Select(t => new string(' ', t.Depth * 4) + t.Title).ToList();
        var dialog = new ContentDialog
        {
            Title = "Contents",
            Content = list,
            CloseButtonText = "Close",
            XamlRoot = Content.XamlRoot,
            RequestedTheme = look.HighContrast ? ElementTheme.Default : PageTheme == Theme.Night ? ElementTheme.Dark : ElementTheme.Light,
        };
        list.ItemClick += (_, e) =>
        {
            var i = ((List<string>)list.ItemsSource).IndexOf((string)e.ClickedItem);
            dialog.Hide();
            ShowControls(false);
            if (i >= 0) Go(book.Toc[i].Href);
        };
        try { await dialog.ShowAsync(); }
        catch (Exception) { /* another dialog is open */ }
    }

    private void OnKey(object sender, KeyRoutedEventArgs e)
    {
        // While the page's note editor or notes list is open, Escape closes that, not the book.
        if (e.Key == Windows.System.VirtualKey.Escape && !notesOpen) CloseBook();
    }

    /// <summary>
    /// Hands one annotations message (or {"op":"list"}) to the core off the UI thread and the
    /// answer to the page, unless another chapter or book has been opened meanwhile.
    /// </summary>
    private async void Annotate(string message)
    {
        if (book is not { } shownBook || syncKey.Length == 0) return;
        var shownSpine = spine;
        var answer = await sync.AnnotationsAsync(shownBook, syncKey, shownSpine, message);
        if (answer is null || book != shownBook || spine != shownSpine || !webReady) return;
        try { await web.CoreWebView2.ExecuteScriptAsync("reader.annotations(" + answer + ")"); }
        catch (Exception) { }
    }

    private async Task SaveExportAsync(string name, string text)
    {
        var picker = new FileSavePicker { SuggestedFileName = Path.GetFileNameWithoutExtension(name), SuggestedStartLocation = PickerLocationId.DocumentsLibrary };
        var ext = Path.GetExtension(name).ToLowerInvariant();
        var kind = ext switch { ".csv" => "CSV (spreadsheet)", ".json" => "JSON", _ => "Markdown" };
        picker.FileTypeChoices.Add(kind, new List<string> { ext.Length > 0 ? ext : ".md" });
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(this));
        var file = await picker.PickSaveFileAsync();
        if (file is null) return;
        try
        {
            await File.WriteAllTextAsync(file.Path, text, new System.Text.UTF8Encoding(false));
        }
        catch (Exception e)
        {
            await new ContentDialog { Title = "The file couldn't be saved", Content = e.Message, CloseButtonText = "OK", XamlRoot = Content.XamlRoot, RequestedTheme = look.ElementTheme }.ShowAsync();
        }
    }

    private sealed record Message(string type, int? page, int? pages, double? progression, string? dir, string? href,
        int? spine, string? text, bool? open, bool? swapped, string? query = null, string? value = null, string? name = null, string? mime = null,
        string? lang = null, double? rate = null);

    // ---- Search in the book: the page draws the panel; the core searches ----

    private Task searching = Task.CompletedTask;

    private void ShowSearch()
    {
        ShowControls(false);
        _ = web.CoreWebView2?.ExecuteScriptAsync("reader.search()");
        web.Focus(FocusState.Programmatic);
    }

    /// <summary>Searches off the UI thread and hands the results to the page, unless another book opened meanwhile.</summary>
    private async void Search(string query)
    {
        if (book is not { } shownBook) return;
        var task = Task.Run(() => shownBook.SearchJson(query));
        searching = task;
        string? json;
        try { json = await task; } catch (Exception) { return; }
        if (json is null || book != shownBook || !webReady) return;
        try { await web.CoreWebView2.ExecuteScriptAsync("reader.searchResults(" + json + ")"); }
        catch (Exception) { }
    }

    /// <summary>Looks words up in the added dictionaries off the UI thread and shows the answer in the page
    /// (with what adding dictionaries did, after Add Dictionary).</summary>
    private async void LookUp(string word, string? report)
    {
        string? json;
        try { json = await Task.Run(() => CoreBook.DictionaryLookup(DictionaryFolder, word)); } catch (Exception) { return; }
        if (json is null || !webReady) return;
        try { await web.CoreWebView2.ExecuteScriptAsync("reader.lookupResults(" + json + (report is null ? "" : "," + report) + ")"); }
        catch (Exception) { }
    }

    private async Task AddDictionaryAsync(string word)
    {
        var picker = new FileOpenPicker();
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(this));
        foreach (var k in new[] { ".zip", ".gz", ".tgz", ".tar", ".ifo", ".idx", ".dict", ".dz", ".syn" }) picker.FileTypeFilter.Add(k);
        var picked = await picker.PickMultipleFilesAsync();
        if (picked.Count == 0) return;
        var paths = picked.Select(f => f.Path).Where(p => !string.IsNullOrEmpty(p)).ToList();
        string? report;
        try { report = await Task.Run(() => CoreBook.DictionaryInstall(DictionaryFolder, paths)); } catch (Exception) { report = null; }
        LookUp(word, report);
    }

    /// <summary>Messages from the page script; see reader-js/reader.js.</summary>
    private async void Handle(string json)
    {
        // Annotations messages go to the core exactly as they came, so only their type is read here.
        string? type;
        try
        {
            using var doc = JsonDocument.Parse(json);
            type = doc.RootElement.ValueKind == JsonValueKind.Object && doc.RootElement.TryGetProperty("type", out var t) && t.ValueKind == JsonValueKind.String ? t.GetString() : null;
        }
        catch (JsonException) { return; }
        if (book is null) return;
        if (type == "annotations")
        {
            Annotate(json);
            return;
        }
        Message? m;
        try { m = JsonSerializer.Deserialize<Message>(json); } catch { return; }
        if (m is null) return;
        switch (m.type)
        {
            case "ready":
            case "page":
                page = m.page ?? 0;
                pages = Math.Max(1, m.pages ?? 1);
                progression = m.progression ?? 0;
                (chapterText.Text, statusText.Text) = book.Status(spine, page, pages, progression);
                state.Pace = CoreBook.Pace;
                var finished = spine >= book.Spine.Count - 1 && page >= pages - 1;
                state.Positions[bookId] = new Position(spine, progression, book.TotalProgression(spine, progression),
                    DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(), finished, chapterText.Text);
                state.Save();
                // Opening the book repeats where it opened; stamping that as new could override a
                // newer place from another device. Turning pages or moving to a chapter counts.
                if (m.type == "page" || movedThere) sync.Set(syncKey, CoreSync.PositionValue(spine, progression));
                if (m.type == "ready" && opened.IsRunning)
                {
                    Debug.WriteLine($"first page after {opened.Elapsed.TotalMilliseconds:F1} ms");
                    opened.Stop();
                }
                if (m.type == "ready")
                {
                    // A new page: no panel is open, and it needs the chapter's highlights and bookmarks.
                    notesOpen = false;
                    Annotate("{\"op\":\"list\"}");
                }
                break;
            case "boundary":
                if (m.swapped == true)
                {
                    // The page turned into the neighbouring chapter itself; "ready" follows.
                    var s = spine + (m.dir == "next" ? 1 : -1);
                    if (book is not null && s >= 0 && s < book.Spine.Count) { spine = s; movedThere = true; }
                }
                else if (m.dir == "next") { if (spine + 1 < book.Spine.Count) Load(spine + 1, "rp=0"); }
                else if (spine > 0) Load(spine - 1, "rp=end");
                break;
            case "menu":
                ShowControls(bottomBar.Visibility != Visibility.Visible);
                break;
            case "link":
                if (m.href is not null) Go(m.href);
                break;
            case "search":
                if (m.query is { Length: > 0 and <= 200 } q) Search(q);
                break;
            case "speak":
                if (m.text is { Length: > 0 and <= 5000 } sentence && m.value is { Length: > 0 } speakId)
                    _ = Voice.SpeakAsync(sentence, speakId, m.lang ?? "", m.rate ?? 1);
                break;
            case "speakStop":
                speaker?.Stop();
                break;
            case "lookup":
                if (m.text is { Length: > 0 and <= 200 } word) LookUp(word, null);
                break;
            case "addDictionary":
                _ = AddDictionaryAsync(m.text ?? "");
                break;
            case "removeDictionary":
                if (m.value is { Length: > 0 } dictId)
                {
                    var again = m.text ?? "";
                    _ = Task.Run(() => CoreBook.DictionaryRemove(DictionaryFolder, dictId)).ContinueWith(_ => DispatcherQueue.TryEnqueue(() => LookUp(again, null)));
                }
                break;
            case "settings":
                if (m.value is { } v) SetTypography(v);
                break;
            case "goto":
                if (m.spine is int target && target >= 0 && target < book.Spine.Count)
                {
                    notesOpen = false;
                    var at = Math.Clamp(m.progression ?? 0, 0, 1);
                    Load(target, $"rp={at.ToString(System.Globalization.CultureInfo.InvariantCulture)}");
                    web.Focus(FocusState.Programmatic);
                }
                break;
            case "save":
                // Notes and highlights as Markdown, CSV or JSON: the person picks where.
                if (m.text is { } saved && m.name is { Length: > 0 } fileName) _ = SaveExportAsync(fileName, saved);
                break;
            case "copy":
                if (m.text is { Length: > 0 } text)
                {
                    try
                    {
                        var data = new Windows.ApplicationModel.DataTransfer.DataPackage();
                        data.SetText(text);
                        Windows.ApplicationModel.DataTransfer.Clipboard.SetContent(data);
                        Windows.ApplicationModel.DataTransfer.Clipboard.Flush();
                    }
                    catch (Exception)
                    {
                        // The clipboard is busy (another app holds it); the page still shows its text.
                    }
                }
                break;
            case "panel":
                notesOpen = m.open == true;
                break;
            case "external":
                if (m.href is not null && Uri.TryCreate(m.href, UriKind.Absolute, out var uri) && uri.Scheme is "http" or "https" or "mailto")
                {
                    var answer = await new ContentDialog { Title = "Open this link in your browser?", Content = uri.ToString(), PrimaryButtonText = "Open", CloseButtonText = "Cancel", XamlRoot = Content.XamlRoot, RequestedTheme = look.ElementTheme }.ShowAsync();
                    if (answer == ContentDialogResult.Primary) await Windows.System.Launcher.LaunchUriAsync(uri);
                }
                break;
        }
    }
}

/// <summary>
/// Where a book was left: chapter and how far into it, plus what the shelf shows (how far
/// through the whole book, when it was last read, whether it's finished, the chapter's title).
/// </summary>
public sealed record Position(int Spine, double Progression, double Total = 0, long ReadAt = 0, bool Finished = false, string Chapter = "");

/// <summary>Settings, reading positions and sync settings, in a small file on this computer.</summary>
public sealed class State
{
    public ReadingSettings Settings { get; set; } = new();
    public Dictionary<string, Position> Positions { get; set; } = new();
    /// <summary>Folders whose books show in the library where they are (any number).</summary>
    public List<string> LibraryFolders { get; set; } = new();
    /// <summary>Where sync goes; the WebDAV password is kept in Windows Credential Locker instead.</summary>
    public SyncSettings Sync { get; set; } = new();
    /// <summary>Automatic updates (Updater.cs); asked once.</summary>
    public UpdateSettings Update { get; set; } = new();
    /// <summary>The Appearance setting: "auto" (Paper or Night, as Windows is light or dark), "paper", "night", "nordic" or "glass".</summary>
    public string Appearance { get; set; } = "auto";
    /// <summary>How the library is ordered: "recent", "title", "author" or "series".</summary>
    public string LibrarySort { get; set; } = "recent";
    /// <summary>Answers to "these may be one series" (CoreBook.AnswerSeries); only shown names change, never the books.</summary>
    public string SeriesChoices { get; set; } = "{}";
    /// <summary>Whether someone picked the page theme in the reader; until then the look's applies. Unset in older files.</summary>
    public bool? ThemeChosen { get; set; }
    /// <summary>The last page theme seen in sync, so only a newly picked one is applied.</summary>
    public string? SyncedTheme { get; set; }
    /// <summary>The reading speed for "time left" (CoreBook.Pace): "words per minute|turns".</summary>
    public string Pace { get; set; } = "";

    /// <summary>Older files have no ThemeChosen: a theme other than the old default counts as picked.</summary>
    [JsonIgnore]
    public bool ThemeIsChosen => ThemeChosen ?? Settings.Theme != Theme.Paper;

    private static string FilePath => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "UntitledReader", "state.json");

    public static State Load()
    {
        try { return JsonSerializer.Deserialize<State>(File.ReadAllText(FilePath)) ?? new State(); }
        catch { return new State(); }
    }

    public void Save()
    {
        Directory.CreateDirectory(Path.GetDirectoryName(FilePath)!);
        var temp = FilePath + ".tmp";
        File.WriteAllText(temp, JsonSerializer.Serialize(this));
        File.Move(temp, FilePath, overwrite: true);
    }
}
