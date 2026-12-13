using System.Globalization;
using UntitledReader;
using Xunit;

public class CoreSyncTests
{
    private static string TempFolder()
    {
        var dir = Path.Combine(Path.GetTempPath(), "ur-sync-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        return dir;
    }

    private static CoreSync Device(string dir, string name) =>
        CoreSync.Open(Path.Combine(dir, name, "sync-state.txt"), Guid.NewGuid().ToString());

    [Fact]
    public void TwoDevicesSyncThroughAFolder()
    {
        var dir = TempFolder();
        var cloud = Path.Combine(dir, "cloud");
        Directory.CreateDirectory(cloud);
        try
        {
            using var laptop = Device(dir, "laptop");
            using var desktop = Device(dir, "desktop");
            var key = CoreSync.BookKey("urn:isbn:123", "a.epub");
            Assert.Equal("pos/id:urn:isbn:123", key);
            Assert.Equal("pos/file:a b.epub", CoreSync.BookKey("", "a b.epub"));

            laptop.Set(key, CoreSync.PositionValue(3, 0.25), CoreSync.NowMs);
            laptop.Set(CoreSync.ThemeKey, "night", CoreSync.NowMs);
            Assert.True(laptop.RunFolder(cloud, CoreSync.NowMs).Ok);
            var result = desktop.RunFolder(cloud, CoreSync.NowMs);
            Assert.True(result.Ok, result.Message);
            Assert.Equal("3 0.25000", desktop.Get(key));
            Assert.Equal("night", desktop.Get(CoreSync.ThemeKey));

            // A position known before sync was on never replaces a newer one.
            desktop.Import(key, "1 0.10000", 0);
            Assert.Equal("3 0.25000", desktop.Get(key));
            Assert.Null(desktop.Get("pos/id:unknown"));
        }
        finally
        {
            Directory.Delete(dir, recursive: true);
        }
    }

    [Fact]
    public void PositionsUseAFullStopInEveryLanguage()
    {
        var before = CultureInfo.CurrentCulture;
        CultureInfo.CurrentCulture = new CultureInfo("de-DE");
        try
        {
            Assert.Equal("3 0.25000", CoreSync.PositionValue(3, 0.25));
            Assert.Equal<(int, double)?>((3, 0.25), CoreSync.ParsePosition("3 0.25000"));
            Assert.Null(CoreSync.ParsePosition("3 0,25"));
            Assert.Null(CoreSync.ParsePosition(null));
        }
        finally
        {
            CultureInfo.CurrentCulture = before;
        }
    }

    [Fact]
    public void RefusesUnencryptedAddresses()
    {
        var dir = TempFolder();
        try
        {
            using var sync = Device(dir, "a");
            var result = sync.RunWebDav("http://cloud.example.org/remote.php/dav/files/NAME/Reader/", "name", "secret", CoreSync.NowMs);
            Assert.False(result.Ok);
            Assert.Equal("address", result.Error);
        }
        finally
        {
            Directory.Delete(dir, recursive: true);
        }
    }

    [Fact]
    public void AnUnreachableServerIsAFailureNotAnException()
    {
        var dir = TempFolder();
        try
        {
            using var sync = Device(dir, "a");
            var result = sync.RunWebDav("https://127.0.0.1:1/", "name", "secret", CoreSync.NowMs);
            Assert.False(result.Ok);
            Assert.Equal("storage", result.Error);
            Assert.False(string.IsNullOrEmpty(result.Message));
        }
        finally
        {
            Directory.Delete(dir, recursive: true);
        }
    }

    [Fact]
    public void BooksNameTheirPositionByTheirOwnIdentifier()
    {
        using var book = CoreBook.Open(Path.Combine(AppContext.BaseDirectory, "long-sample.epub"));
        var key = CoreSync.BookKey(book.Identifier, "long-sample.epub");
        Assert.Equal(book.Identifier.Trim().Length > 0 ? "pos/id:" + book.Identifier.Trim() : "pos/file:long-sample.epub", key);
    }
    /// Two devices sync through a real WebDAV server: CI starts scripts/webdav-test-server.py
    /// and sets WEBDAV_URL, WEBDAV_USER and WEBDAV_PASSWORD. Without them the test does nothing.
    [Fact]
    public void TwoDevicesSyncThroughARealWebDavServer()
    {
        var url = Environment.GetEnvironmentVariable("WEBDAV_URL");
        if (string.IsNullOrEmpty(url)) return;
        var user = Environment.GetEnvironmentVariable("WEBDAV_USER") ?? "";
        var password = Environment.GetEnvironmentVariable("WEBDAV_PASSWORD") ?? "";
        var library = url.TrimEnd('/') + "/windows-" + Guid.NewGuid().ToString("N") + "/";
        var dir = TempFolder();
        try
        {
            using var laptop = Device(dir, "laptop");
            using var desktop = Device(dir, "desktop");
            laptop.Set("pos/id:urn:isbn:9", CoreSync.PositionValue(7, 0.5), CoreSync.NowMs);
            var first = laptop.RunWebDav(library, user, password, CoreSync.NowMs);
            Assert.True(first.Ok, first.Message);
            var second = desktop.RunWebDav(library, user, password, CoreSync.NowMs);
            Assert.True(second.Ok, second.Message);
            Assert.Equal(2, second.Devices);
            Assert.Equal("7 0.50000", desktop.Get("pos/id:urn:isbn:9"));

            var wrong = desktop.RunWebDav(library, user, password + "x", CoreSync.NowMs);
            Assert.False(wrong.Ok);
            Assert.Contains("user name or password", wrong.Message);
        }
        finally { Directory.Delete(dir, true); }
    }
}
