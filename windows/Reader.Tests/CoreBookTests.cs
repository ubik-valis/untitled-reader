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
        Assert.Equal(new[] { "Paper", "Sepia", "Night" }, ThemeStyle.All.Select(t => t.Label));
        Assert.Equal((0xE1, 0x81, 0x54), ((int, int, int))ThemeStyle.Rgb(ThemeStyle.Of(Theme.Night).Accent));
    }
}
