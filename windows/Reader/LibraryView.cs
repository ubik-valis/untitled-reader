using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace UntitledReader;

/// <summary>A book on the shelf: its file, what the book says about itself, and how far it has been read.</summary>
public sealed record BookEntry(string Path, string FileName, string Title, string Authors, ImageSource? Cover, Position? Position,
    string Series = "", double? SeriesIndex = null, string AuthorSort = "")
{
    public bool Finished => Position is { Finished: true };
    public bool Started => Position is not null && !Finished;
    public int Percent => (int)Math.Round(Math.Clamp(Position?.Total ?? 0, 0, 1) * 100);

    /// <summary>One line under the cover: "New", "62%" or "Finished".</summary>
    public string Meta => Position is null ? "New" : Finished ? "Finished" : $"{Percent}%";
}

/// <summary>What the sidebar's sync line says.</summary>
internal sealed record SyncLine(SyncLineKind Kind, string Title, string Detail);

internal enum SyncLineKind { Off, Running, Synced, Problem }

/// <summary>
/// The library (design/STYLE.md, "Library"): a sidebar with Library, Reading now and Finished and
/// the sync status at the bottom; on the right the title, search, Add books, the Continue reading
/// card and the shelf of covers. Built for one look; the window builds a new one when the look changes.
/// </summary>
internal sealed class LibraryView : Grid
{
    public enum Section { Library, Reading, Finished }

    private readonly Palette look;
    private readonly Action<BookEntry> open;
    private readonly Action addBooks, addSample;
    private readonly GridView shelf = new()
    {
        SelectionMode = ListViewSelectionMode.None,
        IsItemClickEnabled = true,
    };
    private readonly StackPanel header = new() { Margin = new Thickness(0, 24, 18, 8) };
    private readonly TextBlock title = new();
    private readonly AutoSuggestBox search = new() { PlaceholderText = "Search", Width = 240, QueryIcon = new SymbolIcon(Symbol.Find) };
    private readonly StackPanel extras = new();
    private readonly List<(Section Section, RadioButton Button)> sections = new();
    private readonly Button syncButton = new();
    private IReadOnlyList<BookEntry> books = [];

    public Section Current { get; private set; }
    /// <summary>Add a folder whose books show where they are.</summary>
    public Action? AddFolder { get; init; }
    /// <summary>See and remove the library folders.</summary>
    public Action? ManageFolders { get; init; }
    /// <summary>Files and folders dropped on the library.</summary>
    public Action<List<string>>? DropBooks { get; init; }
    public string Query => search.Text;
    /// <summary>How the shelf is ordered: "recent", "title", "author" or "series".</summary>
    public string Order { get; set; } = "recent";
    /// <summary>The person's answers to "these may be one series" (CoreBook.AnswerSeries), kept by the window.</summary>
    public string SeriesChoices { get; set; } = "{}";
    public Action<string>? SeriesChoicesChanged { get; init; }
    private SeriesPlan series = SeriesPlan.Empty;
    public Action<string>? OrderChanged { get; init; }
    /// <summary>Books that can be removed (the app's own copies; books in library folders stay where they are).</summary>
    public Func<BookEntry, bool>? CanRemove { get; init; }
    public Action<BookEntry>? Remove { get; init; }

    public LibraryView(Palette look, Section section, string query, Action<BookEntry> open, Action addBooks, Action addSample, Action showSync, Action showSettings)
    {
        this.look = look;
        this.open = open;
        this.addBooks = addBooks;
        this.addSample = addSample;
        // Books and folders can be dropped anywhere on the library, several at once.
        AllowDrop = true;
        DragOver += (_, e) =>
        {
            if (!e.DataView.Contains(Windows.ApplicationModel.DataTransfer.StandardDataFormats.StorageItems)) return;
            e.AcceptedOperation = Windows.ApplicationModel.DataTransfer.DataPackageOperation.Copy;
            e.DragUIOverride.Caption = "Add to library";
        };
        base.Drop += async (_, e) =>
        {
            if (!e.DataView.Contains(Windows.ApplicationModel.DataTransfer.StandardDataFormats.StorageItems)) return;
            var items = await e.DataView.GetStorageItemsAsync();
            var paths = items.Select(i => i.Path).Where(p => !string.IsNullOrEmpty(p)).ToList();
            if (paths.Count > 0) DropBooks?.Invoke(paths);
        };
        Current = section;
        look.Apply(this);

        ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(240) });
        ColumnDefinitions.Add(new ColumnDefinition());

        // Sidebar
        var sidebar = new Grid { Background = look.SidebarBrush, Padding = new Thickness(10, 4, 10, 12) };
        sidebar.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        sidebar.RowDefinitions.Add(new RowDefinition());
        sidebar.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        var nav = new StackPanel { Spacing = 2 };
        AutomationProperties.SetName(nav, "Sections");
        foreach (var (s, label, glyph) in new[] { (Section.Library, "Library", "\uE8F1"), (Section.Reading, "Reading now", "\uE736"), (Section.Finished, "Finished", "\uE930") })
        {
            var b = SidebarItem(label, glyph);
            b.IsChecked = s == section;
            b.Checked += (_, _) => { Current = s; Render(); };
            sections.Add((s, b));
            nav.Children.Add(b);
        }
        sidebar.Children.Add(nav);

        var footer = new StackPanel { Spacing = 2 };
        AutomationProperties.SetName(syncButton, "Sync");
        Subtle(syncButton);
        syncButton.Click += (_, _) => showSync();
        footer.Children.Add(syncButton);
        var settings = new Button { Content = Row("\uE713", "Settings", null, null, false) };
        AutomationProperties.SetName(settings, "Settings");
        Subtle(settings);
        settings.Click += (_, _) => showSettings();
        footer.Children.Add(settings);
        SetRow(footer, 2);
        sidebar.Children.Add(footer);
        Children.Add(sidebar);

        // The shelf, on the surface, with its top-left corner rounded like a Windows 11 page.
        var content = new Border
        {
            Background = Palette.Brush(look.Surface),
            BorderBrush = Palette.Brush(look.Separator),
            BorderThickness = new Thickness(1, 1, 0, 0),
            CornerRadius = new CornerRadius(look.WindowRadius, 0, 0, 0),
        };
        // The heading, search, Continue reading and the covers scroll together. (Not the grid's
        // own header: screen readers and UI Automation see these better as plain children.)
        ScrollViewer.SetVerticalScrollMode(shelf, ScrollMode.Disabled);
        ScrollViewer.SetVerticalScrollBarVisibility(shelf, ScrollBarVisibility.Disabled);
        var page = new StackPanel { Padding = new Thickness(32, 0, 14, 32) };
        page.Children.Add(header);
        page.Children.Add(shelf);
        content.Child = new ScrollViewer { Content = page };
        SetColumn(content, 1);
        Children.Add(content);

        title.FontFamily = Palette.Serif;
        title.FontSize = 30;
        title.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        title.Foreground = Palette.Brush(look.Text);
        title.VerticalAlignment = VerticalAlignment.Center;
        title.TextTrimming = TextTrimming.CharacterEllipsis;
        AutomationProperties.SetHeadingLevel(title, AutomationHeadingLevel.Level1);

        search.Text = query;
        search.CornerRadius = new CornerRadius(Palette.ControlRadius);
        AutomationProperties.SetName(search, "Search");
        search.TextChanged += (_, e) => { if (e.Reason == AutoSuggestionBoxTextChangeReason.UserInput) Render(); };
        search.QuerySubmitted += (_, _) => Render();
        look.Focus(search);

        var add = AccentButton("Add books", "\uE710");
        add.Click += (_, _) => addBooks();
        add.KeyboardAccelerators.Add(new Microsoft.UI.Xaml.Input.KeyboardAccelerator { Key = Windows.System.VirtualKey.O, Modifiers = Windows.System.VirtualKeyModifiers.Control });
        var more = new Button
        {
            Content = new FontIcon { Glyph = "\uE712", FontSize = 16 },
            Padding = new Thickness(10, 7, 10, 7),
            CornerRadius = new CornerRadius(Palette.ControlRadius),
            VerticalAlignment = VerticalAlignment.Stretch,
        };
        AutomationProperties.SetName(more, "More");
        ToolTipService.SetToolTip(more, "More");
        var menu = new MenuFlyout();
        var folderItem = new MenuFlyoutItem { Text = "Add a Folder of Books\u2026", Icon = new FontIcon { Glyph = "\uE8F4" } };
        folderItem.Click += (_, _) => AddFolder?.Invoke();
        folderItem.KeyboardAccelerators.Add(new Microsoft.UI.Xaml.Input.KeyboardAccelerator { Key = Windows.System.VirtualKey.O, Modifiers = Windows.System.VirtualKeyModifiers.Control | Windows.System.VirtualKeyModifiers.Shift });
        menu.Items.Add(folderItem);
        var foldersItem = new MenuFlyoutItem { Text = "Library Folders\u2026", Icon = new FontIcon { Glyph = "\uE838" } };
        foldersItem.Click += (_, _) => ManageFolders?.Invoke();
        menu.Items.Add(foldersItem);
        menu.Items.Add(new MenuFlyoutSeparator());
        var sampleItem = new MenuFlyoutItem { Text = "Add Sample Book" };
        sampleItem.Click += (_, _) => addSample();
        menu.Items.Add(sampleItem);
        menu.Items.Add(new MenuFlyoutSeparator());
        var sort = new MenuFlyoutSubItem { Text = "Sort By", Icon = new FontIcon { Glyph = "\uE8CB" } };
        var orders = new List<(string Key, RadioMenuFlyoutItem Item)>();
        foreach (var (key, text) in new[] { ("recent", "Recently Read"), ("title", "Title"), ("author", "Author"), ("series", "Series") })
        {
            var item = new RadioMenuFlyoutItem { Text = text, GroupName = "sort" };
            item.Click += (_, _) =>
            {
                Order = key;
                OrderChanged?.Invoke(key);
                Render();
            };
            orders.Add((key, item));
            sort.Items.Add(item);
        }
        menu.Items.Add(sort);
        menu.Opening += (_, _) => { foreach (var (key, item) in orders) item.IsChecked = key == Order; };
        more.Flyout = menu;
        look.Focus(more);

        var top = new Grid { ColumnSpacing = 12, RowSpacing = 12 };
        top.ColumnDefinitions.Add(new ColumnDefinition());
        top.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
        actions.Children.Add(search);
        actions.Children.Add(add);
        actions.Children.Add(more);
        top.Children.Add(title);
        SetColumn(actions, 1);
        top.Children.Add(actions);
        header.Children.Add(top);
        header.Children.Add(extras);
        shelf.ItemClick += (_, e) =>
        {
            if ((e.ClickedItem as FrameworkElement)?.Tag is BookEntry b) open(b);
        };
    }

    /// <summary>Shows these books (already sorted: most recently read, then by title).</summary>
    public void SetBooks(IReadOnlyList<BookEntry> all)
    {
        books = all;
        Render();
    }

    public void SetSync(SyncLine line)
    {
        var (glyph, color) = line.Kind switch
        {
            SyncLineKind.Synced => ("\uE73E", look.Positive),
            SyncLineKind.Running => ("\uE895", look.Secondary),
            SyncLineKind.Problem => ("\uE7BA", look.Text),
            _ => ("\uE753", look.Secondary),
        };
        // "Synced" in the positive colour, always with the word and the tick.
        syncButton.Content = Row(glyph, line.Title, line.Detail, color, line.Kind == SyncLineKind.Synced);
        // The name stays "Sync" (it opens the Sync screen); the status is read as its help text.
        AutomationProperties.SetHelpText(syncButton, line.Detail.Length > 0 ? $"{line.Title}, {line.Detail}" : line.Title);
        ToolTipService.SetToolTip(syncButton, line.Detail.Length > 0 ? $"{line.Title} \u00B7 {line.Detail}" : line.Title);
    }

    public void FocusSection() => sections.First(s => s.Section == Current).Button.Focus(FocusState.Programmatic);

    private void Render()
    {
        var label = Current switch { Section.Reading => "Reading now", Section.Finished => "Finished", _ => "Library" };
        title.Text = label;
        var q = search.Text.Trim();
        var shown = books
            .Where(b => Current switch { Section.Reading => b.Started, Section.Finished => b.Finished, _ => true })
            .Where(b => q.Length == 0 || b.Title.Contains(q, StringComparison.CurrentCultureIgnoreCase) || b.Authors.Contains(q, StringComparison.CurrentCultureIgnoreCase))
            .ToList();
        var byText = StringComparer.CurrentCultureIgnoreCase;
        series = CoreBook.Series(books.Select(b => (b.FileName, b.Title, b.Series, b.SeriesIndex)), SeriesChoices);
        var rank = new Dictionary<string, int>();
        for (var i = 0; i < series.Order.Count; i++) rank.TryAdd(series.Order[i], i);
        shown = Order switch
        {
            "title" => shown.OrderBy(b => b.Title, byText).ToList(),
            // Books without an author last; then by family name ("Pratchett, Terry" = "Terry Pratchett"), then title.
            "author" => shown.OrderBy(b => b.Authors.Length == 0).ThenBy(b => b.AuthorSort.Length > 0 ? b.AuthorSort : b.Authors, byText).ThenBy(b => b.Title, byText).ToList(),
            // Each series together in number order, then the books without one by title.
            "series" => shown.OrderBy(b => rank.GetValueOrDefault(b.FileName, int.MaxValue)).ToList(),
            _ => shown,
        };

        extras.Children.Clear();
        if (books.Count == 0)
        {
            extras.Children.Add(Empty());
        }
        else
        {
            // Continue reading: the book read most recently, if it isn't finished.
            if (Current != Section.Finished && q.Length == 0 && books.FirstOrDefault(b => b.Position is { ReadAt: > 0 }) is { Started: true } last)
                extras.Children.Add(ContinueCard(last));
            if (Order == "series" && q.Length == 0 && series.Suggestion is { } suggestion)
                extras.Children.Add(SeriesCard(suggestion));
            var count = shown.Count == 0
                ? (q.Length > 0 ? $"No books match \u201C{q}\u201D." : Current == Section.Finished ? "No finished books yet." : "No books being read right now.")
                : shown.Count == 1 ? "1 book" : $"{shown.Count} books";
            var countText = new TextBlock
            {
                Text = count,
                FontSize = 13,
                Foreground = Palette.Brush(look.Secondary),
                Margin = new Thickness(0, 22, 0, 12),
            };
            AutomationProperties.SetLiveSetting(countText, AutomationLiveSetting.Polite);
            extras.Children.Add(countText);
        }

        shelf.Items.Clear();
        foreach (var b in shown) shelf.Items.Add(Card(b));
    }

    /// <summary>"These may be one series": never combined without asking; the answer is kept.</summary>
    private UIElement SeriesCard(SeriesSuggestion s)
    {
        var card = new StackPanel
        {
            Spacing = 8,
            Padding = new Thickness(16),
            Margin = new Thickness(0, 16, 0, 0),
            CornerRadius = new CornerRadius(Palette.CardRadius),
            Background = Palette.Brush(look.SurfaceRaised),
            BorderBrush = Palette.Brush(look.Separator),
            BorderThickness = new Thickness(look.HighContrast || look.Glass ? 1 : 0),
        };
        AutomationProperties.SetName(card, "These may be one series");
        card.Children.Add(new TextBlock { Text = "These may be one series", FontSize = 15, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Foreground = Palette.Brush(look.Text) });
        card.Children.Add(new TextBlock
        {
            Text = string.Join(", ", s.Names.Select(n => $"\u201C{n}\u201D")),
            FontSize = 13,
            Foreground = Palette.Brush(look.Secondary),
            TextWrapping = TextWrapping.Wrap,
        });
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        var combine = new Button { Content = $"Combine as \u201C{s.Into}\u201D", Style = (Style)Application.Current.Resources["AccentButtonStyle"] };
        combine.Click += (_, _) => Answer(s, true);
        var apart = new Button { Content = "Keep Apart" };
        apart.Click += (_, _) => Answer(s, false);
        look.Focus(combine);
        look.Focus(apart);
        buttons.Children.Add(combine);
        buttons.Children.Add(apart);
        card.Children.Add(buttons);
        return card;
    }

    private void Answer(SeriesSuggestion s, bool combine)
    {
        SeriesChoices = CoreBook.AnswerSeries(SeriesChoices, s, combine);
        SeriesChoicesChanged?.Invoke(SeriesChoices);
        Render();
    }

    private UIElement Empty()
    {
        var panel = new StackPanel { Spacing = 14, Margin = new Thickness(0, 64, 0, 0), HorizontalAlignment = HorizontalAlignment.Center, MaxWidth = 420 };
        panel.Children.Add(new TextBlock
        {
            Text = "No books yet",
            FontFamily = Palette.Serif,
            FontSize = 22,
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Foreground = Palette.Brush(look.Text),
            HorizontalAlignment = HorizontalAlignment.Center,
        });
        panel.Children.Add(new TextBlock
        {
            Text = "Add EPUB books or whole folders of them (drop them here), or try the sample book.",
            Foreground = Palette.Brush(look.Secondary),
            TextWrapping = TextWrapping.Wrap,
            HorizontalAlignment = HorizontalAlignment.Center,
            TextAlignment = TextAlignment.Center,
        });
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, HorizontalAlignment = HorizontalAlignment.Center };
        var add = AccentButton("Add books", "\uE710");
        add.Click += (_, _) => addBooks();
        var sample = new Button { Content = "Add Sample Book", CornerRadius = new CornerRadius(Palette.ControlRadius), Padding = new Thickness(14, 7, 14, 7) };
        AutomationProperties.SetName(sample, "Add Sample Book");
        sample.Click += (_, _) => addSample();
        look.Focus(sample);
        buttons.Children.Add(add);
        buttons.Children.Add(sample);
        panel.Children.Add(buttons);
        return panel;
    }

    private UIElement ContinueCard(BookEntry b)
    {
        var card = new Grid
        {
            Background = Palette.Brush(look.SurfaceRaised),
            CornerRadius = new CornerRadius(Palette.CardRadius),
            Padding = new Thickness(18),
            ColumnSpacing = 18,
            MaxWidth = 720,
            HorizontalAlignment = HorizontalAlignment.Left,
            BorderBrush = Palette.Brush(look.Separator),
            BorderThickness = new Thickness(look.Glass ? 1 : 0),
        };
        if (look.HighContrast) card.BorderThickness = new Thickness(1);
        AutomationProperties.SetName(card, "Continue reading");
        card.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        card.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star), MinWidth = 200 });
        card.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        card.Children.Add(look.Shadowed(look.Cover(b.Title, b.Cover, 64, 9)));

        var text = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
        text.Children.Add(new TextBlock { Text = "Continue reading", FontSize = 12, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Foreground = Palette.Brush(look.Secondary) });
        text.Children.Add(new TextBlock
        {
            Text = b.Title,
            FontFamily = Palette.Serif,
            FontSize = 19,
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Foreground = Palette.Brush(look.Text),
            TextTrimming = TextTrimming.CharacterEllipsis,
        });
        var meta = string.Join(" \u00B7 ", new[] { b.Authors, b.Position?.Chapter ?? "", $"{b.Percent}%" }.Where(s => s.Length > 0));
        text.Children.Add(new TextBlock { Text = meta, FontSize = 13, Foreground = Palette.Brush(look.Secondary), TextTrimming = TextTrimming.CharacterEllipsis });
        var bar = look.Progress(b.Percent / 100.0);
        bar.Margin = new Thickness(0, 8, 0, 0);
        bar.MaxWidth = 360;
        bar.HorizontalAlignment = HorizontalAlignment.Stretch;
        text.Children.Add(bar);
        SetColumn(text, 1);
        card.Children.Add(text);

        var openButton = AccentButton("Open", null);
        openButton.VerticalAlignment = VerticalAlignment.Center;
        AutomationProperties.SetName(openButton, "Open");
        AutomationProperties.SetHelpText(openButton, $"Continue reading {b.Title}, {b.Percent}%");
        openButton.Click += (_, _) => open(b);
        SetColumn(openButton, 2);
        card.Children.Add(openButton);
        return card;
    }

    private GridViewItem Card(BookEntry b)
    {
        const double width = 132;
        var stack = new StackPanel { Width = width, Spacing = 2, Tag = b };
        if (CanRemove?.Invoke(b) == true)
        {
            var remove = new MenuFlyoutItem { Text = "Remove from Library\u2026", Icon = new FontIcon { Glyph = "\uE74D" } };
            remove.Click += (_, _) => Remove?.Invoke(b);
            var flyout = new MenuFlyout();
            flyout.Items.Add(remove);
            stack.ContextFlyout = flyout;
        }
        stack.Children.Add(look.Shadowed(look.Cover(b.Title, b.Cover, width, 15)));
        stack.Children.Add(new TextBlock
        {
            Text = b.Title,
            FontFamily = Palette.Serif,
            FontSize = 14,
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Foreground = Palette.Brush(look.Text),
            TextWrapping = TextWrapping.Wrap,
            TextTrimming = TextTrimming.WordEllipsis,
            MaxLines = 2,
            Margin = new Thickness(0, 10, 0, 0),
        });
        var seriesLine = series.Labels.GetValueOrDefault(b.FileName);
        if (seriesLine is not null)
            stack.Children.Add(new TextBlock { Text = seriesLine, FontSize = 12, Foreground = Palette.Brush(look.Secondary), TextTrimming = TextTrimming.CharacterEllipsis, MaxLines = 1 });
        stack.Children.Add(new TextBlock
        {
            Text = b.Meta,
            FontSize = 12,
            Foreground = Palette.Brush(b.Finished && !look.HighContrast ? look.Positive : look.Secondary),
        });
        var item = new GridViewItem
        {
            Content = stack,
            Tag = b,
            Padding = new Thickness(6),
            Margin = new Thickness(0, 0, 12, 12),
            CornerRadius = new CornerRadius(Palette.CardRadius),
            HorizontalContentAlignment = HorizontalAlignment.Left,
            VerticalContentAlignment = VerticalAlignment.Top,
        };
        // The item's name is the book's own title (the smoke test finds it by that); the rest is help text.
        AutomationProperties.SetName(item, b.Title);
        AutomationProperties.SetHelpText(item, string.Join(", ", new[] { seriesLine ?? "", b.Authors, b.Meta }.Where(s => s.Length > 0)));
        look.Focus(item);
        return item;
    }

    private RadioButton SidebarItem(string label, string glyph)
    {
        var indicator = new Border { Width = 3, Height = 16, CornerRadius = new CornerRadius(1.5), Background = Palette.Brush(look.Accent), VerticalAlignment = VerticalAlignment.Center, Opacity = 0 };
        var text = new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center, FontSize = 14, TextTrimming = TextTrimming.CharacterEllipsis };
        var row = new Grid { ColumnSpacing = 12 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition());
        row.Children.Add(indicator);
        var icon = new FontIcon { Glyph = glyph, FontSize = 16 };
        AutomationProperties.SetAccessibilityView(icon, AccessibilityView.Raw);
        SetColumn(icon, 1);
        row.Children.Add(icon);
        SetColumn(text, 2);
        row.Children.Add(text);
        var b = Palette.PillButton(row, label, "LibrarySection", (rb, on) =>
        {
            rb.Background = on ? Palette.Brush(look.Selected) : new SolidColorBrush(Colors.Transparent);
            rb.Foreground = Palette.Brush(on && look.HighContrast ? look.OnAccent : look.Text);
            indicator.Opacity = on ? 1 : 0;
            text.FontWeight = on ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal;
        });
        b.HorizontalAlignment = HorizontalAlignment.Stretch;
        b.HorizontalContentAlignment = HorizontalAlignment.Stretch;
        b.MinHeight = 40;
        b.Padding = new Thickness(4, 6, 10, 6);
        b.CornerRadius = new CornerRadius(look.SelectedRadius);
        look.Focus(b);
        return b;
    }

    private Button AccentButton(string label, string? glyph)
    {
        var b = new Button
        {
            Style = (Style)Application.Current.Resources["AccentButtonStyle"],
            CornerRadius = new CornerRadius(Palette.ControlRadius),
            Padding = new Thickness(14, 7, 14, 7),
        };
        if (glyph is null) b.Content = label;
        else
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            var icon = new FontIcon { Glyph = glyph, FontSize = 14 };
            AutomationProperties.SetAccessibilityView(icon, AccessibilityView.Raw);
            row.Children.Add(icon);
            row.Children.Add(new TextBlock { Text = label });
            b.Content = row;
        }
        AutomationProperties.SetName(b, label);
        look.Focus(b);
        return b;
    }

    private void Subtle(Button b)
    {
        b.Background = new SolidColorBrush(Colors.Transparent);
        b.BorderThickness = new Thickness(0);
        b.HorizontalAlignment = HorizontalAlignment.Stretch;
        b.HorizontalContentAlignment = HorizontalAlignment.Left;
        b.Padding = new Thickness(10, 8, 10, 8);
        b.CornerRadius = new CornerRadius(look.SelectedRadius);
        b.Foreground = Palette.Brush(look.Text);
        look.Focus(b);
    }

    /// <summary>An icon with one or two lines of text, for the sidebar's buttons.</summary>
    private UIElement Row(string glyph, string line, string? detail, Windows.UI.Color? iconColor, bool colorLine)
    {
        var grid = new Grid { ColumnSpacing = 12 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition());
        var icon = new FontIcon { Glyph = glyph, FontSize = 16, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(3, 0, 0, 0) };
        if (iconColor is { } c) icon.Foreground = Palette.Brush(c);
        AutomationProperties.SetAccessibilityView(icon, AccessibilityView.Raw);
        grid.Children.Add(icon);
        var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        text.Children.Add(new TextBlock { Text = line, FontSize = 14, Foreground = Palette.Brush(colorLine && iconColor is { } lc ? lc : look.Text), TextTrimming = TextTrimming.CharacterEllipsis });
        if (!string.IsNullOrEmpty(detail))
            text.Children.Add(new TextBlock { Text = detail, FontSize = 12, Foreground = Palette.Brush(look.Secondary), TextTrimming = TextTrimming.CharacterEllipsis });
        SetColumn(text, 1);
        grid.Children.Add(text);
        return grid;
    }
}
