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
    public void StatusLineAndThemesComeFromTheCore()
    {
        using var book = CoreBook.Open(Sample);
        var (chapter, status) = book.Status(1, 3, 12, 0.5);
        Assert.Equal("Chapter 2", chapter);
        Assert.StartsWith("Page 4 of 12 · ", status);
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
}
