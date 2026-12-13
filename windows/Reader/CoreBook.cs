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
    [LibraryImport(Lib, EntryPoint = "rc_themes_json")] internal static partial IntPtr ThemesJson();
    [LibraryImport(Lib, EntryPoint = "rc_bytes_free")] internal static partial void BytesFree(RcBytes bytes);
    [LibraryImport(Lib, EntryPoint = "rc_string_free")] internal static partial void StringFree(IntPtr s);
}

public sealed record TocEntry(string Title, string Href, int Depth);

/// <summary>One open book. Dispose it to free the core's memory.</summary>
public sealed class CoreBook : IDisposable
{
    /// <summary>WebView2 needs an http(s) origin; nothing is ever fetched from it.</summary>
    public const string Origin = "https://book.local";

    private IntPtr handle;
    public string Title { get; }
    /// <summary>The book's own identifier (ISBN, UUID, …); empty when it has none. Names its position for sync.</summary>
    public string Identifier { get; }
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

public enum Theme { Paper, Sepia, Night }

/// <summary>How pages look; the same keys and limits as core/src/settings.rs.</summary>
public sealed record ReadingSettings(int FontSize = 19, Theme Theme = Theme.Paper)
{
    public string CoreString => $"font_size={FontSize};theme={Theme.ToString().ToLowerInvariant()}";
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
        var v = Convert.ToUInt32(hex.TrimStart('#'), 16);
        return ((byte)(v >> 16), (byte)(v >> 8), (byte)v);
    }
}
