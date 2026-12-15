using System.Text.Json;
using System.Text;
using UntitledReader;
using Xunit;

public class CoreBookTests
{
    private static string Sample => Path.Combine(AppContext.BaseDirectory, "long-sample.epub");

    [Fact]
    public void OpensTheSampleBook()
    {
        using var book = CoreBook.Open(Sample);
        Assert.False(string.IsNullOrEmpty(book.Title));
        Assert.Equal(40, book.Spine.Count);
        Assert.Equal(40, book.Toc.Count);
        Assert.False(string.IsNullOrEmpty(CoreBook.CoreVersion));
    }

    [Fact]
    public void ServesChaptersWithTheReaderScript()
    {
        using var book = CoreBook.Open(Sample);
        var chapter = book.Resource("/" + book.Spine[0]);
        Assert.NotNull(chapter);
        var html = Encoding.UTF8.GetString(chapter.Value.Bytes);
        Assert.Contains("/__reader/reader.js", html);
        Assert.Contains("Content-Security-Policy", html);
        Assert.NotNull(book.Resource("/__reader/reader.js"));
        Assert.Null(book.Resource("/not/in/the/book.xhtml"));
    }

    [Fact]
    public void SettingsChangeTheStyleSheet()
    {
        using var book = CoreBook.Open(Sample);
        book.Apply(new ReadingSettings(25, Theme.Night));
        var css = Encoding.UTF8.GetString(book.Resource("/__reader/settings.css")!.Value.Bytes);
        Assert.Contains("25px", css);
        Assert.Contains("#000000", css);
    }

    [Fact]
    public void TextSettingsFromThePageAreCheckedAndKept()
    {
        // The page's string as its "Aa" panel sends it.
        const string fromPage = "font_size=22;font=sans;line_height=1.3;margin=12;justify=0;hyphenate=0;publisher=0";
        Assert.True(ReadingSettings.IsTypography(fromPage));
        foreach (var bad in new[] { "", "theme=night", "font_size=20;theme=paper", "font=sans}body{x", "font=<script>", "font=s\u00e4ns", new string('a', 301) })
            Assert.False(ReadingSettings.IsTypography(bad), bad);
        // Before the panel is used, the old size; after, the page's string; the theme always ours.
        Assert.Equal("font_size=21;justify=1;hyphenate=1;theme=sepia", new ReadingSettings(21, Theme.Sepia).CoreString);
        Assert.Equal(fromPage + ";theme=night", new ReadingSettings(21, Theme.Night, fromPage).CoreString);

        using var book = CoreBook.Open(Sample);
        book.Apply(new ReadingSettings(21, Theme.Paper, fromPage));
        var css = Encoding.UTF8.GetString(book.Resource("/__reader/settings.css")!.Value.Bytes);
        Assert.Contains("--r-font-size:22px", css);
        Assert.Contains("--r-set-font:sans", css);
        Assert.Contains("--r-set-publisher:0", css);
    }

    [Fact]
    public void SettingsSavedByAnOlderVersionStillLoad()
    {
        var old = System.Text.Json.JsonSerializer.Deserialize<ReadingSettings>("{\"FontSize\":23,\"Theme\":2}")!;
        Assert.Equal(23, old.FontSize);
        Assert.Equal(Theme.Night, old.Theme);
        Assert.Equal("", old.Typography);
    }

    [Fact]
    public void SearchesTheWholeBook()
    {
        using var book = CoreBook.Open(Sample);
        var json = book.SearchJson("Chapter");
        Assert.NotNull(json);
        using var doc = System.Text.Json.JsonDocument.Parse(json!);
        Assert.Equal("Chapter", doc.RootElement.GetProperty("query").GetString());
        var hits = doc.RootElement.GetProperty("hits");
        Assert.True(hits.GetArrayLength() >= 40);
        Assert.Equal(0, hits[0].GetProperty("spine").GetInt32());
        using var none = System.Text.Json.JsonDocument.Parse(book.SearchJson("zzqqxx words not there")!);
        Assert.Equal(0, none.RootElement.GetProperty("hits").GetArrayLength());
    }

    [Fact]
    public void ProgressionGrowsThroughTheBook()
    {
        using var book = CoreBook.Open(Sample);
        Assert.Equal(0, book.TotalProgression(0, 0), 3);
        Assert.True(book.TotalProgression(20, 0) > 0.4);
        Assert.True(book.TotalProgression(39, 1) > 0.99);
        Assert.Equal(3, book.SpineIndex(book.Spine[3] + "#x"));
    }

    [Fact]
    public void RefusesFilesThatAreNotBooks()
    {
        var path = Path.GetTempFileName();
        File.WriteAllText(path, "not a book");
        try { Assert.Throws<InvalidDataException>(() => CoreBook.Open(path)); }
        finally { File.Delete(path); }
    }

    [Fact]
    public void LibraryDetailsAreKeptBetweenLaunches()
    {
        var cache = Path.Combine(Path.GetTempPath(), "ur-shelf-" + Guid.NewGuid().ToString("N"));
        try
        {
            using var book = CoreBook.Open(Sample);
            var info = CoreBook.Shelf(cache, Sample);
            Assert.True(info.Ok);
            Assert.Equal(book.Title.Trim(), info.Title);
            Assert.EndsWith(".png", info.Thumb);
            Assert.Single(Directory.GetFiles(Path.Combine(cache, "info-2")));
            Assert.Equal(info.Title, CoreBook.Shelf(cache, Sample).Title);
            var broken = Path.Combine(cache, "Not A Book.epub");
            File.WriteAllText(broken, "not a zip");
            var bad = CoreBook.Shelf(cache, broken);
            Assert.False(bad.Ok);
            Assert.Equal("Not A Book", bad.Title);
        }
        finally
        {
            if (Directory.Exists(cache)) Directory.Delete(cache, recursive: true);
        }
    }

    [Fact]
    public void StatusLineAndThemesComeFromTheCore()
    {
        using var book = CoreBook.Open(Sample);
        var (chapter, status) = book.Status(1, 3, 12, 0.5);
        Assert.Equal("Chapter 2", chapter);
        // Until the reading speed is learnt, pages left in the chapter (then time left).
        Assert.Matches(@"^(8 pages|\d+ min|\d+ h( \d+ min)?|Less than a minute) left in chapter · \d+%$", status);
        // The speed is kept by the app as text and given back.
        var pace = CoreBook.Pace;
        Assert.Matches(@"^\d+\.\d\|\d+$", pace);
        CoreBook.Pace = "250.0|9";
        Assert.Equal("250.0|9", CoreBook.Pace);
        CoreBook.Pace = pace;
        Assert.Equal(new[] { "Paper", "Sepia", "Night", "Nordic" }, ThemeStyle.All.Select(t => t.Label));
        Assert.All(Enum.GetValues<Theme>(), t => Assert.NotNull(ThemeStyle.Of(t)));
        Assert.Equal(Theme.Nordic, ThemeStyle.FromKey("nordic"));
        Assert.Equal((0xE8, 0x95, 0x6B), ((int, int, int))ThemeStyle.Rgb(ThemeStyle.Of(Theme.Night).Accent));
    }

    [Fact]
    public void LooksComeFromTheCore()
    {
        Assert.Equal(new[] { "Paper", "Night", "Nordic", "Glass" }, LookStyle.All.Select(l => l.Label));
        var night = LookStyle.Of("night");
        Assert.True(night.Dark);
        Assert.Equal(Theme.Night, night.Page);
        Assert.Equal(Theme.Nordic, LookStyle.Of("nordic").Page);
        Assert.Equal(Theme.Sepia, LookStyle.Of("paper").Page);
        var glass = LookStyle.Of("glass");
        Assert.True(glass.Glass);
        // See-through surfaces carry their alpha last.
        Assert.True(ThemeStyle.Rgba(glass.Surface).A < 255);
        Assert.Equal((byte)255, ThemeStyle.Rgba(LookStyle.Of("paper").Surface).A);
        Assert.Equal("paper", LookStyle.Of("unknown").Key);
    }

    [Fact]
    public void ReadsColoursWithAndWithoutAlpha()
    {
        Assert.Equal(((byte)0x9a, (byte)0x47, (byte)0x22, (byte)255), ThemeStyle.Rgba("#9a4722"));
        Assert.Equal(((byte)0xff, (byte)0xfd, (byte)0xf8, (byte)0x9e), ThemeStyle.Rgba("#fffdf89e"));
        Assert.Equal(((byte)0xff, (byte)0xfd, (byte)0xf8), ThemeStyle.Rgb("#fffdf89e"));
    }
    [Fact]
    public void SeriesSpellingsAreSuggestedOnceAndAnswersAreKept()
    {
        var books = new (string, string, string, double?)[]
        {
            ("mort.epub", "Mort", "Discworld", 4), ("emma.epub", "Emma", "", null),
            ("colour.epub", "The Colour of Magic", "Discworld", 1), ("guards.epub", "Guards! Guards!", "The Discworld Series", 8),
        };
        var plan = CoreBook.Series(books, "{}");
        Assert.Equal(new[] { "colour.epub", "mort.epub", "guards.epub", "emma.epub" }, plan.Order);
        Assert.Equal("Discworld \u00B7 4", plan.Labels["mort.epub"]);
        Assert.NotNull(plan.Suggestion);
        Assert.Equal("Discworld", plan.Suggestion!.Into);
        // Combined: one name, no more question.
        var combined = CoreBook.AnswerSeries("{}", plan.Suggestion, true);
        var after = CoreBook.Series(books, combined);
        Assert.Equal("Discworld \u00B7 8", after.Labels["guards.epub"]);
        Assert.Null(after.Suggestion);
        // Kept apart: not asked again; the names stay as the books say.
        var apart = CoreBook.Series(books, CoreBook.AnswerSeries("not json", plan.Suggestion, false));
        Assert.Null(apart.Suggestion);
        Assert.Equal("The Discworld Series \u00B7 8", apart.Labels["guards.epub"]);
    }

    [Fact]
    public void WordsAreLookedUpInAnAddedDictionary()
    {
        var root = Path.Combine(Path.GetTempPath(), "ur-dict-" + Guid.NewGuid().ToString("N"));
        try
        {
            Directory.CreateDirectory(root);
            var dicts = Path.Combine(root, "Dictionaries");
            // No dictionary yet: the page is told so.
            Assert.Contains("\"dictionaries\":[]", CoreBook.DictionaryLookup(dicts, "lamp"));
            // A two-word StarDict dictionary: .ifo, .idx (word, NUL, offset, size big-endian) and .dict.
            var defs = new[] { ("harbour", "A sheltered port."), ("lamp", "A light.") };
            var idx = new List<byte>();
            var dict = new List<byte>();
            foreach (var (w, d) in defs)
            {
                idx.AddRange(System.Text.Encoding.UTF8.GetBytes(w));
                idx.Add(0);
                var at = BitConverter.GetBytes(dict.Count); Array.Reverse(at); idx.AddRange(at);
                var bytes = System.Text.Encoding.UTF8.GetBytes(d);
                var len = BitConverter.GetBytes(bytes.Length); Array.Reverse(len); idx.AddRange(len);
                dict.AddRange(bytes);
            }
            File.WriteAllText(Path.Combine(root, "tiny.ifo"), "StarDict's dict ifo file\nversion=2.4.2\nbookname=Tiny\nwordcount=2\nsametypesequence=m\n");
            File.WriteAllBytes(Path.Combine(root, "tiny.idx"), idx.ToArray());
            File.WriteAllBytes(Path.Combine(root, "tiny.dict"), dict.ToArray());
            var report = CoreBook.DictionaryInstall(dicts, new[] { "tiny.ifo", "tiny.idx", "tiny.dict" }.Select(n => Path.Combine(root, n)));
            Assert.Contains("\"added\":[\"Tiny\"]", report);
            using var doc = JsonDocument.Parse(CoreBook.DictionaryLookup(dicts, "Lamps,")!);
            var hit = doc.RootElement.GetProperty("results")[0];
            Assert.Equal("lamp", hit.GetProperty("word").GetString());
            Assert.Equal("A light.", hit.GetProperty("text").GetString());
            Assert.True(CoreBook.DictionaryRemove(dicts, "tiny"));
            Assert.False(CoreBook.DictionaryRemove(dicts, "..\\tiny"));
            Assert.Contains("\"dictionaries\":[]", CoreBook.DictionaryLookup(dicts, "lamp"));
        }
        finally { try { Directory.Delete(root, true); } catch (IOException) { } }
    }
}
