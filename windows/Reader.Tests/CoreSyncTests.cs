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
    public void EachDeviceSeesTheOthersByKind()
    {
        var dir = TempFolder();
        var cloud = Path.Combine(dir, "cloud");
        Directory.CreateDirectory(cloud);
        try
        {
            using var laptop = Device(dir, "laptop");
            using var phone = Device(dir, "phone");
            laptop.NameDevice("Windows PC");
            phone.NameDevice("Android phone");
            phone.Set("pos/id:a", "1 0.50000", CoreSync.NowMs);
            foreach (var d in new[] { laptop, phone, laptop }) Assert.True(d.RunFolder(cloud, CoreSync.NowMs).Ok);
            var list = laptop.Devices();
            Assert.Equal(2, list.Count);
            Assert.Equal(new SyncDevice("Windows PC", "Just now", true), list[0]);
            Assert.Equal("Android phone \u00B7 active just now", SyncDevice.OthersText(list));
            Assert.Empty(SyncDevice.ParseList("nonsense"));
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
            Assert.True(first.Ok, first.Message + " / " + CoreSync.LastSendError);
            var second = desktop.RunWebDav(library, user, password, CoreSync.NowMs);
            Assert.True(second.Ok, second.Message + " / " + CoreSync.LastSendError);
            Assert.Equal(2, second.Devices);
            Assert.Equal("7 0.50000", desktop.Get("pos/id:urn:isbn:9"));

            var wrong = desktop.RunWebDav(library, user, password + "x", CoreSync.NowMs);
            Assert.False(wrong.Ok);
            Assert.Contains("user name or password", wrong.Message);
        }
        finally { Directory.Delete(dir, true); }
    }

    // ---- Easy setup (core/src/sync/setup.rs)

    [Fact]
    public void PresetsComeFromTheCore()
    {
        var presets = CoreSync.Presets();
        var nextcloud = Assert.Single(presets, p => p.Id == "nextcloud");
        Assert.True(nextcloud.NeedsServer);
        Assert.False(nextcloud.IsOther);
        Assert.NotEmpty(nextcloud.Help);
        var hetzner = Assert.Single(presets, p => p.Id == "hetzner");
        Assert.False(hetzner.NeedsServer);
        Assert.True(Assert.Single(presets, p => p.IsOther).NeedsServer);

        var address = CoreSync.PresetAddress("nextcloud", "https://cloud.example.com/", "anna m");
        Assert.True(address.Ok, address.Message);
        Assert.Equal("https://cloud.example.com/remote.php/dav/files/anna%20m/Reader/", address.Address);
        Assert.Equal("http://127.0.0.1:8081/Reader/", CoreSync.PresetAddress(SyncPreset.OtherId, "http://127.0.0.1:8081/Reader", "").Address);
        var missing = CoreSync.PresetAddress("nextcloud", "", "anna");
        Assert.False(missing.Ok);
        Assert.NotEmpty(missing.Message);
        Assert.False(CoreSync.PresetAddress("no-such-provider", "x", "y").Ok);
    }

    [Fact]
    public void SetupJsonIsReadCarefully()
    {
        var presets = SyncPreset.ParseList("""[{"id":"a","name":"A","needsServer":true,"userLabel":"","help":"h","documented":false},{"id":""},3]""");
        var a = Assert.Single(presets);
        Assert.Equal("User name", a.UserLabel);
        Assert.True(a.NeedsServer);
        Assert.Empty(SyncPreset.ParseList("not json"));
        Assert.Empty(SyncPreset.ParseList(null));

        var found = FoundFolder.ParseList("""[{"provider":"onedrive","name":"OneDrive","root":"C:\\Users\\a\\OneDrive","path":"C:\\Users\\a\\OneDrive\\Reader"},{"name":"no path"}]""");
        var f = Assert.Single(found);
        Assert.Equal("onedrive", f.Provider);
        Assert.Equal(@"C:\Users\a\OneDrive\Reader", f.Path);
        Assert.Empty(FoundFolder.ParseList("{}"));

        Assert.True(SetupAnswer.Parse("""{"ok":true,"createOnly":true}""").CreateOnly);
        var problem = SetupAnswer.Parse("""{"ok":false,"error":"address","message":"Use https"}""");
        Assert.False(problem.Ok);
        Assert.Equal("Use https", problem.Message);
        Assert.False(SetupAnswer.Parse(null).Ok);
        Assert.NotEmpty(SetupAnswer.Parse("[]").Message);
    }

    [Fact]
    public void FindingFoldersNeverFails()
    {
        foreach (var f in CoreSync.FindFolders())
        {
            Assert.NotEmpty(f.Name);
            Assert.EndsWith("Reader", f.Path);
        }
    }

    [Fact]
    public void AFolderIsTestedBeforeItIsUsed()
    {
        var dir = TempFolder();
        try
        {
            using var device = Device(dir, "laptop");
            var cloud = Path.Combine(dir, "cloud");
            Directory.CreateDirectory(cloud);
            var works = device.CheckFolder(cloud);
            Assert.True(works.Ok, works.Message);
            // The test file is gone again; only this device's own folder may remain.
            Assert.Empty(Directory.GetFiles(cloud, "*.tmp", SearchOption.AllDirectories));
            Assert.True(device.RunFolder(cloud, CoreSync.NowMs).Ok);
        }
        finally { Directory.Delete(dir, true); }
    }
}
