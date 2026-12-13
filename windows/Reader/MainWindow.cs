using System.Diagnostics;
using System.Text.Json;
using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.Web.WebView2.Core;
using Windows.Storage.Pickers;
using Windows.Storage.Streams;

namespace UntitledReader;

/// <summary>
/// The whole app in one window: the library, and the reading view for an open book.
/// Every request the web view makes for https://book.local/… is answered by the core from
/// inside the book; nothing else is loaded. The shared page script reports back with messages.
/// </summary>
public sealed class MainWindow : Window
{
    private readonly Grid library = new();
    private readonly ListView books = new() { SelectionMode = ListViewSelectionMode.None, IsItemClickEnabled = true };
    private readonly TextBlock empty = new() { Text = "No books yet. Import an EPUB, or add the sample book.", Margin = new Thickness(24) };

    private readonly Grid reader = new() { Visibility = Visibility.Collapsed };
    private readonly WebView2 web = new();
    // Status line: chapter on the left, "Page 4 of 54 · 27%" on the right (design/STYLE.md).
    private readonly Grid statusRow = new() { Padding = new Thickness(24, 4, 24, 8) };
    private readonly TextBlock chapterText = new() { FontSize = 12, TextTrimming = TextTrimming.CharacterEllipsis };
    private readonly TextBlock statusText = new() { FontSize = 12 };
    // Bars shown on a tap in the middle of the page.
    private readonly Grid topBar = new() { Padding = new Thickness(8, 4, 8, 4), Visibility = Visibility.Collapsed, VerticalAlignment = VerticalAlignment.Top };
    private readonly TextBlock titleText = new() { FontSize = 15, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis };
    private readonly StackPanel bottomBar = new() { Orientation = Orientation.Horizontal, Spacing = 6, Padding = new Thickness(8, 6, 8, 10), Visibility = Visibility.Collapsed, HorizontalAlignment = HorizontalAlignment.Stretch, VerticalAlignment = VerticalAlignment.Bottom };
    private readonly List<Button> barButtons = new();
    private readonly List<(Theme Theme, Button Button)> themeButtons = new();

    private CoreBook? book;
    private string bookId = "";
    private int spine, page, pages = 1;
    private double progression;
    private bool webReady;
    private readonly Stopwatch opened = new();
    private readonly State state = State.Load();
    // Sync (docs/SYNC.md): the position key of the open book, and each book file's own identifier.
    private readonly SyncManager sync;
    private readonly SyncPage syncPage;
    private string syncKey = "";
    private readonly Dictionary<string, string> identifiers = new();
    private bool syncDialogOpen;

    public MainWindow()
    {
        Title = "Untitled Reader";
        try { AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "AppIcon.ico")); } catch { }

        // Library
        var bar = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(16) };
        var heading = new TextBlock { Text = "Library", FontSize = 28, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Margin = new Thickness(0, 0, 24, 0) };
        var import = new Button { Content = "Import EPUB…" };
        import.Click += async (_, _) => await ImportAsync();
        var sample = new Button { Content = "Add Sample Book", Style = (Style)Application.Current.Resources["AccentButtonStyle"] };
        sample.Click += (_, _) => AddSample();
        bar.Children.Add(heading);
        bar.Children.Add(import);
        bar.Children.Add(sample);
        var syncButton = new Button { Content = "Sync" };
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(syncButton, "Sync");
        syncButton.Click += (_, _) => ShowSync(true);
        bar.Children.Add(syncButton);
        library.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        library.RowDefinitions.Add(new RowDefinition());
        library.Children.Add(bar);
        Grid.SetRow(books, 1);
        Grid.SetRow(empty, 1);
        library.Children.Add(books);
        library.Children.Add(empty);
        books.ItemClick += async (_, e) => await OpenAsync(((BookFile)e.ClickedItem).Path);

        // Reader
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

        // Top bar: Library, the book's title, Contents.
        topBar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        topBar.ColumnDefinitions.Add(new ColumnDefinition());
        topBar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var back = BarButton("\u2039", "Library", CloseBook);
        var toc = BarButton("\u2630", "Contents", ShowContents);
        Grid.SetColumn(titleText, 1);
        Grid.SetColumn(toc, 2);
        topBar.Children.Add(back);
        topBar.Children.Add(titleText);
        topBar.Children.Add(toc);
        reader.Children.Add(topBar);

        // Bottom bar: previous page, smaller text, the three themes, larger text, next page.
        bottomBar.Children.Add(BarButton("\u2039", "Previous page", () => _ = web.CoreWebView2?.ExecuteScriptAsync("reader.prev()")));
        bottomBar.Children.Add(BarButton("A\u2212", "Smaller text", () => Change(state.Settings with { FontSize = Math.Max(12, state.Settings.FontSize - 1) })));
        var themes = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 2 };
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(themes, "Theme");
        foreach (var t in Enum.GetValues<Theme>())
        {
            var b = new Button { Content = ThemeStyle.Of(t).Label, MinWidth = 72, CornerRadius = new CornerRadius(14), BorderThickness = new Thickness(0) };
            b.Click += (_, _) => Change(state.Settings with { Theme = t });
            themeButtons.Add((t, b));
            themes.Children.Add(b);
        }
        bottomBar.Children.Add(themes);
        bottomBar.Children.Add(BarButton("A+", "Larger text", () => Change(state.Settings with { FontSize = Math.Min(40, state.Settings.FontSize + 1) })));
        bottomBar.Children.Add(BarButton("\u203A", "Next page", () => _ = web.CoreWebView2?.ExecuteScriptAsync("reader.next()")));
        var bottomHost = new Grid { VerticalAlignment = VerticalAlignment.Bottom, Visibility = Visibility.Collapsed };
        bottomBar.HorizontalAlignment = HorizontalAlignment.Center;
        bottomHost.Children.Add(bottomBar);
        Grid.SetRow(bottomHost, 0);
        reader.Children.Add(bottomHost);
        bottomHostRef = bottomHost;
        reader.KeyDown += OnKey;

        sync = new SyncManager(state, DispatcherQueue, KnownPositions);
        sync.Finished += OnSynced;
        syncPage = new SyncPage(this, state, sync, () => ShowSync(false)) { Visibility = Visibility.Collapsed };

        var root = new Grid();
        root.Children.Add(library);
        root.Children.Add(reader);
        root.Children.Add(syncPage);
        Content = root;
        Closed += (_, _) =>
        {
            book?.Dispose();
            sync.Dispose();
        };
        // Sync when the app starts and whenever it comes to the front.
        Activated += (_, e) =>
        {
            if (e.WindowActivationState != WindowActivationState.Deactivated) sync.Run();
        };
        Reload();
        sync.Run();
    }

    private void ShowSync(bool show)
    {
        if (show) syncPage.Refresh();
        syncPage.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        library.Visibility = show ? Visibility.Collapsed : Visibility.Visible;
    }

    /// <summary>Every saved position as a sync key and value, for books still in the library.</summary>
    private List<(string Key, string Value)> KnownPositions() =>
        state.Positions
            .Where(p => identifiers.ContainsKey(p.Key))
            .Select(p => (CoreSync.BookKey(identifiers[p.Key], p.Key), CoreSync.PositionValue(p.Value.Spine, p.Value.Progression)))
            .ToList();

    private static string ThemeName(Theme t) => t.ToString().ToLowerInvariant();

    /// <summary>After a sync: apply the synced theme, or ask what to do when the library changed.</summary>
    private async void OnSynced(SyncResult result, string? theme)
    {
        if (result.Ok)
        {
            var synced = Enum.GetValues<Theme>().Where(t => ThemeName(t) == theme).Select(t => (Theme?)t).FirstOrDefault();
            if (synced is Theme chosen && chosen != state.Settings.Theme) Change(state.Settings with { Theme = chosen });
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
            };
            var answer = await dialog.ShowAsync();
            if (answer == ContentDialogResult.Primary) sync.JoinLibrary();
            else if (answer == ContentDialogResult.Secondary)
            {
                sync.TurnOff();
                if (syncPage.Visibility == Visibility.Visible) syncPage.Refresh();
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

    private Grid? bottomHostRef;

    private static Windows.UI.Color Hex(string hex)
    {
        var (r, g, b) = ThemeStyle.Rgb(hex);
        return Windows.UI.Color.FromArgb(255, r, g, b);
    }

    private Button BarButton(string label, string name, Action action)
    {
        var b = new Button { Content = label, FontSize = 18, MinWidth = 44, Background = new SolidColorBrush(Colors.Transparent), BorderThickness = new Thickness(0) };
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(b, name);
        b.Click += (_, _) => action();
        barButtons.Add(b);
        return b;
    }

    private void ShowControls(bool show)
    {
        var v = show ? Visibility.Visible : Visibility.Collapsed;
        topBar.Visibility = v;
        if (bottomHostRef is not null) bottomHostRef.Visibility = v;
        bottomBar.Visibility = v;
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

    private void Reload()
    {
        var files = Directory.GetFiles(BooksFolder, "*.epub").OrderBy(f => f, StringComparer.CurrentCultureIgnoreCase).ToList();
        books.ItemsSource = files.Select(f => new BookFile(f, TitleOf(f))).OrderBy(b => b.Title, StringComparer.CurrentCultureIgnoreCase).ToList();
        empty.Visibility = files.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    // Titles already read, by file name, size and date, so each book is opened only once.
    private readonly Dictionary<string, string> titles = new();

    private string TitleOf(string path)
    {
        var info = new FileInfo(path);
        var key = $"{info.Name}|{info.Length}|{info.LastWriteTimeUtc.Ticks}";
        if (titles.TryGetValue(key, out var known)) return known;
        var title = "";
        try { using var b = CoreBook.Open(path); title = b.Title.Trim(); identifiers[info.Name] = b.Identifier; } catch { }
        if (title.Length == 0) title = Path.GetFileNameWithoutExtension(path);
        titles[key] = title;
        return title;
    }

    private async Task ImportAsync()
    {
        var picker = new FileOpenPicker();
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(this));
        picker.FileTypeFilter.Add(".epub");
        var files = await picker.PickMultipleFilesAsync();
        foreach (var f in files) CopyIn(f.Path);
        Reload();
    }

    private void AddSample()
    {
        CopyIn(Path.Combine(AppContext.BaseDirectory, "long-sample.epub"));
        Reload();
    }

    /// <summary>Copies next to the destination first, so a cut-off copy never looks like a book.</summary>
    private void CopyIn(string source)
    {
        var dest = Path.Combine(BooksFolder, Path.GetFileName(source));
        var temp = Path.Combine(BooksFolder, ".incoming-" + Guid.NewGuid().ToString("N"));
        try
        {
            File.Copy(source, temp);
            File.Move(temp, dest, overwrite: true);
        }
        catch (Exception e)
        {
            File.Delete(temp);
            _ = new ContentDialog { Title = "Can't add the book", Content = e.Message, CloseButtonText = "OK", XamlRoot = Content.XamlRoot }.ShowAsync();
        }
    }

    private async Task OpenAsync(string path)
    {
        try
        {
            book = CoreBook.Open(path);
        }
        catch (Exception e)
        {
            await new ContentDialog { Title = "Can't open the book", Content = e.Message, CloseButtonText = "OK", XamlRoot = Content.XamlRoot }.ShowAsync();
            return;
        }
        opened.Restart();
        bookId = Path.GetFileName(path);
        identifiers[bookId] = book.Identifier;
        syncKey = CoreSync.BookKey(book.Identifier, bookId);
        titleText.Text = book.Title;
        book.Apply(state.Settings);
        library.Visibility = Visibility.Collapsed;
        reader.Visibility = Visibility.Visible;
        ApplyColors();
        await EnsureWebAsync();
        var (savedSpine, savedProgression) = state.Positions.TryGetValue(bookId, out var p) ? (p.Spine, p.Progression) : (0, 0.0);
        // The synced position is the newest from any device.
        if (CoreSync.ParsePosition(await sync.GetAsync(syncKey)) is (int syncedSpine, double syncedProgression))
            (savedSpine, savedProgression) = (syncedSpine, syncedProgression);
        if (book is null) return;
        Load(Math.Clamp(savedSpine, 0, book.Spine.Count - 1), $"rp={savedProgression.ToString(System.Globalization.CultureInfo.InvariantCulture)}");
    }

    private void CloseBook()
    {
        ShowControls(false);
        reader.Visibility = Visibility.Collapsed;
        library.Visibility = Visibility.Visible;
        if (webReady) web.CoreWebView2.Navigate("about:blank");
        book?.Dispose();
        book = null;
        syncKey = "";
        sync.Run();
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
        var href = string.Join('/', book.Spine[index].Split('/').Select(Uri.EscapeDataString));
        web.CoreWebView2.Navigate($"{CoreBook.Origin}/{href}#{fragment}");
    }

    private void Go(string href)
    {
        if (book?.SpineIndex(href) is not int i) return;
        var hash = href.Contains('#') ? href[(href.IndexOf('#') + 1)..] : "rp=0";
        Load(i, hash);
    }

    private void Change(ReadingSettings s)
    {
        var themeChanged = s.Theme != state.Settings.Theme;
        state.Settings = s;
        state.Save();
        if (themeChanged) sync.Set(CoreSync.ThemeKey, ThemeName(s.Theme));
        book?.Apply(s);
        ApplyColors();
        _ = web.CoreWebView2?.ExecuteScriptAsync("reader.restyle()");
    }

    private void ApplyColors()
    {
        // The theme's colours come from the core (design/STYLE.md).
        var style = ThemeStyle.Of(state.Settings.Theme);
        var bg = Hex(style.Background);
        var accent = new SolidColorBrush(Hex(style.Accent));
        var bar = new SolidColorBrush(Hex(style.Bar));
        reader.Background = new SolidColorBrush(bg);
        web.DefaultBackgroundColor = bg;
        statusRow.Background = new SolidColorBrush(bg);
        chapterText.Foreground = statusText.Foreground = new SolidColorBrush(Hex(style.Secondary));
        topBar.Background = bar;
        if (bottomHostRef is not null) bottomHostRef.Background = bar;
        titleText.Foreground = new SolidColorBrush(Hex(style.Text));
        foreach (var b in barButtons) b.Foreground = accent;
        foreach (var (t, b) in themeButtons)
        {
            var selected = t == state.Settings.Theme;
            b.Background = selected ? accent : new SolidColorBrush(Colors.Transparent);
            b.Foreground = selected ? bar : accent;
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetItemStatus(b, selected ? "Selected" : "");
        }
        reader.RequestedTheme = state.Settings.Theme == Theme.Night ? ElementTheme.Dark : ElementTheme.Light;
    }

    private async void ShowContents()
    {
        if (book is null) return;
        var list = new ListView { IsItemClickEnabled = true, MaxHeight = 480 };
        list.ItemsSource = book.Toc.Select(t => new string(' ', t.Depth * 4) + t.Title).ToList();
        var dialog = new ContentDialog { Title = "Contents", Content = list, CloseButtonText = "Close", XamlRoot = Content.XamlRoot };
        list.ItemClick += (_, e) =>
        {
            var i = ((List<string>)list.ItemsSource).IndexOf((string)e.ClickedItem);
            dialog.Hide();
            ShowControls(false);
            if (i >= 0) Go(book.Toc[i].Href);
        };
        await dialog.ShowAsync();
    }

    private void OnKey(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == Windows.System.VirtualKey.Escape) CloseBook();
    }

    private sealed record Message(string type, int? page, int? pages, double? progression, string? dir, string? href);

    /// <summary>Messages from the page script; see reader-js/reader.js.</summary>
    private async void Handle(string json)
    {
        Message? m;
        try { m = JsonSerializer.Deserialize<Message>(json); } catch { return; }
        if (m is null || book is null) return;
        switch (m.type)
        {
            case "ready":
            case "page":
                page = m.page ?? 0;
                pages = Math.Max(1, m.pages ?? 1);
                progression = m.progression ?? 0;
                state.Positions[bookId] = new Position(spine, progression);
                state.Save();
                sync.Set(syncKey, CoreSync.PositionValue(spine, progression));
                (chapterText.Text, statusText.Text) = book.Status(spine, page, pages, progression);
                if (m.type == "ready" && opened.IsRunning)
                {
                    Debug.WriteLine($"first page after {opened.Elapsed.TotalMilliseconds:F1} ms");
                    opened.Stop();
                }
                break;
            case "boundary":
                if (m.dir == "next") { if (spine + 1 < book.Spine.Count) Load(spine + 1, "rp=0"); }
                else if (spine > 0) Load(spine - 1, "rp=end");
                break;
            case "menu":
                ShowControls(topBar.Visibility != Visibility.Visible);
                break;
            case "link":
                if (m.href is not null) Go(m.href);
                break;
            case "external":
                if (m.href is not null && Uri.TryCreate(m.href, UriKind.Absolute, out var uri) && uri.Scheme is "http" or "https" or "mailto")
                {
                    var answer = await new ContentDialog { Title = "Open this link in your browser?", Content = uri.ToString(), PrimaryButtonText = "Open", CloseButtonText = "Cancel", XamlRoot = Content.XamlRoot }.ShowAsync();
                    if (answer == ContentDialogResult.Primary) await Windows.System.Launcher.LaunchUriAsync(uri);
                }
                break;
        }
    }
}

/// <summary>A book in the list, shown by its file name.</summary>
public sealed record BookFile(string Path, string Title)
{
    public override string ToString() => Title;
}

public sealed record Position(int Spine, double Progression);

/// <summary>Settings, reading positions and sync settings, in a small file on this computer.</summary>
public sealed class State
{
    public ReadingSettings Settings { get; set; } = new();
    public Dictionary<string, Position> Positions { get; set; } = new();
    /// <summary>Where sync goes; the WebDAV password is kept in Windows Credential Locker instead.</summary>
    public SyncSettings Sync { get; set; } = new();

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
