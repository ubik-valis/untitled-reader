using System.Runtime.InteropServices;
using System.Text.Json;

namespace UntitledReader;

/// <summary>The shared Rust core (reader_core.dll); the functions match core/include/reader_core.h.</summary>
internal static partial class Native
{
    private const string Lib = "reader_core";

    [StructLayout(LayoutKind.Sequential)]
    internal struct RcBytes
    {
        public IntPtr Data;
        public nuint Len;
        public IntPtr Mime;
    }

    [LibraryImport(Lib, EntryPoint = "rc_last_error")] internal static partial IntPtr LastError();
    [LibraryImport(Lib, EntryPoint = "rc_version")] internal static partial IntPtr Version();
    [LibraryImport(Lib, EntryPoint = "rc_book_open", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr Open(string path, string origin);
    [LibraryImport(Lib, EntryPoint = "rc_book_free")] internal static partial void Free(IntPtr book);
    [LibraryImport(Lib, EntryPoint = "rc_book_metadata_json")] internal static partial IntPtr MetadataJson(IntPtr book);
    [LibraryImport(Lib, EntryPoint = "rc_book_resource", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial RcBytes Resource(IntPtr book, string path);
    [LibraryImport(Lib, EntryPoint = "rc_book_set_settings", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial void SetSettings(IntPtr book, string settings);
    [LibraryImport(Lib, EntryPoint = "rc_book_total_progression")]
    internal static partial double TotalProgression(IntPtr book, uint spineIndex, double progression);
    [LibraryImport(Lib, EntryPoint = "rc_book_status_json")]
    internal static partial IntPtr StatusJson(IntPtr book, uint spineIndex, long page, long pages, double progression);
    [LibraryImport(Lib, EntryPoint = "rc_shelf_info", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr ShelfInfo(string cacheDir, string path);
    [LibraryImport(Lib, EntryPoint = "rc_dict_install", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr DictInstall(string dir, string paths);
    [LibraryImport(Lib, EntryPoint = "rc_dict_lookup", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr DictLookup(string dir, string word);
    [LibraryImport(Lib, EntryPoint = "rc_series_plan", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr SeriesPlan(string books, string choices);
    [LibraryImport(Lib, EntryPoint = "rc_dict_remove", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial int DictRemove(string dir, string id);
    [LibraryImport(Lib, EntryPoint = "rc_pace_get")]
    internal static partial IntPtr PaceGet();
    [LibraryImport(Lib, EntryPoint = "rc_pace_set", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial void PaceSet(string pace);
    [LibraryImport(Lib, EntryPoint = "rc_book_search", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr Search(IntPtr book, string query);
    [LibraryImport(Lib, EntryPoint = "rc_themes_json")] internal static partial IntPtr ThemesJson();
    [LibraryImport(Lib, EntryPoint = "rc_looks_json")] internal static partial IntPtr LooksJson();
    [LibraryImport(Lib, EntryPoint = "rc_bytes_free")] internal static partial void BytesFree(RcBytes bytes);
    [LibraryImport(Lib, EntryPoint = "rc_string_free")] internal static partial void StringFree(IntPtr s);
}

public sealed record TocEntry(string Title, string Href, int Depth);

/// <summary>A book's library details (CoreBook.Shelf). Thumb: where to keep its cover picture.
/// Series: the series the book says it belongs to ("" when none); AuthorSort: the first author, family name first.</summary>
public sealed record ShelfInfo(string Title, IReadOnlyList<string> Authors, string Identifier, bool Cover, bool Ok, string Thumb,
    string Series = "", double? SeriesIndex = null, string AuthorSort = "");

/// <summary>The library in series order from the core (crate::series): book ids in order, a
/// "Discworld · 3" line per book in a series, and at most one "these may be one series" suggestion.</summary>
public sealed record SeriesPlan(IReadOnlyList<string> Order, IReadOnlyDictionary<string, string> Labels, SeriesSuggestion? Suggestion)
{
    public static readonly SeriesPlan Empty = new([], new Dictionary<string, string>(), null);
}

/// <summary>Spellings that look like one series; Into is the name to show them all as.</summary>
public sealed record SeriesSuggestion(string Key, IReadOnlyList<string> Names, string Into);

/// <summary>One open book. Dispose it to free the core's memory.</summary>
public sealed class CoreBook : IDisposable
{
    /// <summary>WebView2 needs an http(s) origin; nothing is ever fetched from it.</summary>
    public const string Origin = "https://book.local";

    private IntPtr handle;
    /// <summary>The core's book (RcBook*), for core functions that take one; zero once disposed.</summary>
    internal IntPtr Handle => handle;
    public string Title { get; }
    /// <summary>The book's own identifier (ISBN, UUID, …); empty when it has none. Names its position for sync.</summary>
    public string Identifier { get; }
    /// <summary>The book's authors, in order; may be empty.</summary>
    public IReadOnlyList<string> Authors { get; }
    /// <summary>The cover picture's path inside the book (for <see cref="Resource"/>), or null when it has none.</summary>
    public string? Cover { get; }
    public IReadOnlyList<string> Spine { get; }
    public IReadOnlyList<TocEntry> Toc { get; }

    private CoreBook(IntPtr handle)
    {
        this.handle = handle;
        var ptr = Native.MetadataJson(handle);
        var json = Marshal.PtrToStringUTF8(ptr) ?? "{}";
        Native.StringFree(ptr);
        using var doc = JsonDocument.Parse(json);
        var root = doc.RootElement;
        Title = root.TryGetProperty("title", out var t) ? t.GetString() ?? "" : "";
        Identifier = root.TryGetProperty("identifier", out var id) ? id.GetString() ?? "" : "";
        Authors = root.TryGetProperty("authors", out var authors) && authors.ValueKind == JsonValueKind.Array
            ? authors.EnumerateArray().Select(x => x.GetString() ?? "").Where(x => x.Length > 0).ToList()
            : [];
        Cover = root.TryGetProperty("cover", out var coverJson) && coverJson.ValueKind == JsonValueKind.String && coverJson.GetString() is { Length: > 0 } cover ? cover : null;
        Spine = root.GetProperty("spine").EnumerateArray().Select(s => s.GetProperty("href").GetString() ?? "").ToList();
        var toc = new List<TocEntry>();
        void Walk(JsonElement list, int depth)
        {
            foreach (var e in list.EnumerateArray())
            {
                toc.Add(new TocEntry(e.GetProperty("title").GetString() ?? "", e.GetProperty("href").GetString() ?? "", depth));
                if (e.TryGetProperty("children", out var c)) Walk(c, depth + 1);
            }
        }
        Walk(root.GetProperty("toc"), 0);
        Toc = toc;
    }

    public static string CoreVersion => Marshal.PtrToStringUTF8(Native.Version()) ?? "";

    public static CoreBook Open(string path)
    {
        var h = Native.Open(path, Origin);
        if (h == IntPtr.Zero) throw new InvalidDataException(Marshal.PtrToStringUTF8(Native.LastError()) ?? "Unknown error");
        return new CoreBook(h);
    }

    /// <summary>The bytes and media type for a URL path, or null when the book has no such file.</summary>
    public (byte[] Bytes, string Mime)? Resource(string path)
    {
        var r = Native.Resource(handle, path);
        if (r.Data == IntPtr.Zero) return null;
        try
        {
            var bytes = new byte[(int)r.Len];
            Marshal.Copy(r.Data, bytes, 0, bytes.Length);
            return (bytes, Marshal.PtrToStringUTF8(r.Mime) ?? "application/octet-stream");
        }
        finally
        {
            Native.BytesFree(r);
        }
    }

    public void Apply(ReadingSettings s) => Native.SetSettings(handle, s.CoreString);

    public double TotalProgression(int spine, double progression) =>
        Native.TotalProgression(handle, (uint)Math.Max(0, spine), progression);

    /// <summary>The chapter's title and the status line ("Page 4 of 54 · 27%"), from the core.</summary>
    /// <summary>The library's details for a book file, kept in <paramref name="cacheDir"/> so later
    /// launches don't open the book (core shelf.rs). Never throws: an unreadable book has its file
    /// name as title and Ok false.</summary>
    private static string? Take(IntPtr p)
    {
        if (p == IntPtr.Zero) return null;
        try { return Marshal.PtrToStringUTF8(p); }
        finally { Native.StringFree(p); }
    }

    /// <summary>Dictionaries the person adds (StarDict, kept in dir): JSON for the page's reader.lookupResults.</summary>
    public static string? DictionaryLookup(string dir, string word) => Take(Native.DictLookup(dir, word));

    /// <summary>Adds StarDict files or archives to dir: {"added":[names],"failed":[{"file","reason"}]}.</summary>
    public static string? DictionaryInstall(string dir, IEnumerable<string> paths) => Take(Native.DictInstall(dir, string.Join("\n", paths)));

    public static bool DictionaryRemove(string dir, string id) => Native.DictRemove(dir, id) == 1;

    /// <summary>books: (id, title, series, number); choices: the person's earlier answers as
    /// {"combine":{spelling:shown},"apart":[key]}. Never fails: an empty plan instead.</summary>
    public static SeriesPlan Series(IEnumerable<(string Id, string Title, string Series, double? Index)> books, string choices)
    {
        var list = books.Select(b => new Dictionary<string, object?> { ["id"] = b.Id, ["title"] = b.Title, ["series"] = b.Series, ["index"] = b.Index });
        var json = Take(Native.SeriesPlan(JsonSerializer.Serialize(list), choices.Length > 0 ? choices : "{}"));
        if (json is null) return SeriesPlan.Empty;
        try
        {
            using var doc = JsonDocument.Parse(json);
            var r = doc.RootElement;
            var order = r.GetProperty("order").EnumerateArray().Select(x => x.GetString() ?? "").ToList();
            var labels = r.GetProperty("labels").EnumerateObject().ToDictionary(p => p.Name, p => p.Value.GetString() ?? "");
            SeriesSuggestion? suggestion = null;
            if (r.TryGetProperty("suggestion", out var s) && s.ValueKind == JsonValueKind.Object)
                suggestion = new(s.GetProperty("key").GetString() ?? "", s.GetProperty("names").EnumerateArray().Select(x => x.GetString() ?? "").ToList(), s.GetProperty("into").GetString() ?? "");
            return new SeriesPlan(order, labels, suggestion);
        }
        catch (Exception e) when (e is JsonException or KeyNotFoundException or InvalidOperationException)
        {
            return SeriesPlan.Empty;
        }
    }

    /// <summary>The person's answer to a suggestion, added to their earlier choices (JSON in, JSON out).</summary>
    public static string AnswerSeries(string choices, SeriesSuggestion s, bool combine)
    {
        var combineMap = new Dictionary<string, string>();
        var apart = new List<string>();
        try
        {
            using var doc = JsonDocument.Parse(choices.Length > 0 ? choices : "{}");
            if (doc.RootElement.TryGetProperty("combine", out var c) && c.ValueKind == JsonValueKind.Object)
                foreach (var p in c.EnumerateObject()) if (p.Value.GetString() is { } v) combineMap[p.Name] = v;
            if (doc.RootElement.TryGetProperty("apart", out var a) && a.ValueKind == JsonValueKind.Array)
                foreach (var x in a.EnumerateArray()) if (x.GetString() is { } v) apart.Add(v);
        }
        catch (JsonException) { }
        if (combine)
        {
            foreach (var n in s.Names) if (n != s.Into) combineMap[n] = s.Into;
        }
        else if (!apart.Contains(s.Key)) apart.Add(s.Key);
        return JsonSerializer.Serialize(new Dictionary<string, object> { ["combine"] = combineMap, ["apart"] = apart });
    }

    public static ShelfInfo Shelf(string cacheDir, string path)
    {
        var p = Native.ShelfInfo(cacheDir, path);
        string json;
        try { json = p == IntPtr.Zero ? "{}" : Marshal.PtrToStringUTF8(p) ?? "{}"; }
        finally { if (p != IntPtr.Zero) Native.StringFree(p); }
        try
        {
            using var doc = JsonDocument.Parse(json);
            var r = doc.RootElement;
            string Str(string name) => r.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.String ? v.GetString() ?? "" : "";
            bool Flag(string name) => r.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.True;
            var authors = r.TryGetProperty("authors", out var a) && a.ValueKind == JsonValueKind.Array
                ? a.EnumerateArray().Select(x => x.GetString() ?? "").Where(x => x.Length > 0).ToList()
                : [];
            var title = Str("title");
            double? index = r.TryGetProperty("seriesIndex", out var i) && i.ValueKind == JsonValueKind.Number ? i.GetDouble() : null;
            return new ShelfInfo(title.Length > 0 ? title : Path.GetFileNameWithoutExtension(path), authors, Str("identifier"), Flag("cover"), Flag("ok"), Str("thumb"),
                Str("series"), index, Str("authorSort"));
        }
        catch (JsonException)
        {
            return new ShelfInfo(Path.GetFileNameWithoutExtension(path), [], "", false, false, "");
        }
    }

    /// <summary>This device's reading speed for "time left", learnt by the core from page turns;
    /// kept in the state file between launches, never sent anywhere.</summary>
    public static string Pace
    {
        get
        {
            var p = Native.PaceGet();
            if (p == IntPtr.Zero) return "";
            try { return Marshal.PtrToStringUTF8(p) ?? ""; }
            finally { Native.StringFree(p); }
        }
        set => Native.PaceSet(value);
    }

    /// <summary>Searches the whole book: JSON for the page's reader.searchResults, or null. Slow for long books: call it off the UI thread.</summary>
    public string? SearchJson(string query)
    {
        if (handle == IntPtr.Zero) return null;
        var p = Native.Search(handle, query);
        if (p == IntPtr.Zero) return null;
        try { return Marshal.PtrToStringUTF8(p); }
        finally { Native.StringFree(p); }
    }

    public (string Chapter, string Status) Status(int spine, int page, int pages, double progression)
    {
        var p = Native.StatusJson(handle, (uint)Math.Max(0, spine), page, pages, progression);
        if (p == IntPtr.Zero) return ("", "");
        try
        {
            using var doc = JsonDocument.Parse(Marshal.PtrToStringUTF8(p) ?? "{}");
            var r = doc.RootElement;
            return (r.GetProperty("chapter").GetString() ?? "", r.GetProperty("status").GetString() ?? "");
        }
        finally { Native.StringFree(p); }
    }

    public int? SpineIndex(string href)
    {
        var path = href.Split('#')[0];
        var i = Spine.ToList().IndexOf(path);
        return i >= 0 ? i : null;
    }

    public void Dispose()
    {
        if (handle != IntPtr.Zero) Native.Free(handle);
        handle = IntPtr.Zero;
    }
}

// Stored as numbers in the state file: only ever add at the end.
public enum Theme { Paper, Sepia, Night, Nordic }

/// <summary>How pages look; the same keys and limits as core/src/settings.rs.</summary>
/// <remarks>Typography is what the page's "Aa" panel sent ("font_size=…;font=…;…"); empty until
/// someone changes it there, and then FontSize is only the old setting.</remarks>
public sealed record ReadingSettings(int FontSize = 19, Theme Theme = Theme.Paper, string Typography = "")
{
    public string CoreString =>
        (Typography.Length == 0 ? $"font_size={FontSize};justify=1;hyphenate=1" : Typography) + $";theme={Theme.ToString().ToLowerInvariant()}";

    /// <summary>The page's text settings, if they are the plain key=value form (the theme stays ours).</summary>
    public static bool IsTypography(string v) =>
        v.Length is > 0 and <= 300 && !v.Contains("theme=") && v.All(c => c < 128 && (char.IsLetterOrDigit(c) || "_=;.".Contains(c)));
}

/// <summary>A theme's name and colours, from the core, so every platform looks the same (design/STYLE.md).</summary>
public sealed record ThemeStyle(string Key, string Label, string Background, string Text, string Secondary, string Link, string Accent, string Bar)
{
    public static readonly IReadOnlyList<ThemeStyle> All = Load();

    private static List<ThemeStyle> Load()
    {
        var p = Native.ThemesJson();
        if (p == IntPtr.Zero) return [];
        try
        {
            using var doc = JsonDocument.Parse(Marshal.PtrToStringUTF8(p) ?? "[]");
            return doc.RootElement.EnumerateArray().Select(e => new ThemeStyle(
                e.GetProperty("key").GetString()!, e.GetProperty("label").GetString()!, e.GetProperty("background").GetString()!,
                e.GetProperty("text").GetString()!, e.GetProperty("secondary").GetString()!, e.GetProperty("link").GetString()!,
                e.GetProperty("accent").GetString()!, e.GetProperty("bar").GetString()!)).ToList();
        }
        finally { Native.StringFree(p); }
    }

    public static ThemeStyle Of(Theme t) => All.First(s => s.Key == t.ToString().ToLowerInvariant());

    /// <summary>"#rrggbb" as red, green, blue.</summary>
    public static (byte R, byte G, byte B) Rgb(string hex)
    {
        var (r, g, b, _) = Rgba(hex);
        return (r, g, b);
    }

    /// <summary>"#rrggbb" or "#rrggbbaa" (alpha last) as red, green, blue, alpha.</summary>
    public static (byte R, byte G, byte B, byte A) Rgba(string hex)
    {
        var h = hex.TrimStart('#');
        var v = Convert.ToUInt32(h.Length >= 6 ? h[..6] : h, 16);
        var a = h.Length == 8 ? Convert.ToByte(h[6..8], 16) : (byte)255;
        return ((byte)(v >> 16), (byte)(v >> 8), (byte)v, a);
    }

    public static Theme? FromKey(string? key) =>
        Enum.GetValues<Theme>().Where(t => t.ToString().ToLowerInvariant() == key).Select(t => (Theme?)t).FirstOrDefault();
}

/// <summary>
/// One of the app's looks around the page ("Paper &amp; Shelf": Paper, Night, Nordic, Glass), from
/// the core's rc_looks_json, so every platform uses the same colours (design/STYLE.md).
/// Colours are "#rrggbb", or "#rrggbbaa" for Glass's see-through surfaces.
/// </summary>
public sealed record LookStyle(
    string Key, string Label, bool Dark, bool Glass, Theme Page,
    string Background, string Surface, string SurfaceRaised, string Selected, string Text, string Secondary,
    string Accent, string OnAccent, string Separator, string Track, string Positive)
{
    public static readonly IReadOnlyList<LookStyle> All = Load();

    private static List<LookStyle> Load()
    {
        var p = Native.LooksJson();
        if (p == IntPtr.Zero) return [];
        try
        {
            using var doc = JsonDocument.Parse(Marshal.PtrToStringUTF8(p) ?? "[]");
            string S(JsonElement e, string name) => e.GetProperty(name).GetString()!;
            return doc.RootElement.EnumerateArray().Select(e => new LookStyle(
                S(e, "key"), S(e, "label"), e.GetProperty("dark").GetBoolean(), e.GetProperty("glass").GetBoolean(),
                ThemeStyle.FromKey(S(e, "page")) ?? Theme.Sepia,
                S(e, "background"), S(e, "surface"), S(e, "surfaceRaised"), S(e, "selected"), S(e, "text"), S(e, "secondary"),
                S(e, "accent"), S(e, "onAccent"), S(e, "separator"), S(e, "track"), S(e, "positive"))).ToList();
        }
        finally { Native.StringFree(p); }
    }

    /// <summary>The look with this key ("paper", "night", "nordic", "glass"); Paper if unknown.</summary>
    public static LookStyle Of(string key) => All.FirstOrDefault(l => l.Key == key) ?? All.First(l => l.Key == "paper");
}
