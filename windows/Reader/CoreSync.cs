using System.Globalization;
using System.Net.Http.Headers;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text.Json;
using Microsoft.Win32.SafeHandles;

namespace UntitledReader;

/// <summary>The sync functions of the core (core/include/reader_core.h, docs/SYNC.md).</summary>
internal static partial class Native
{
    [LibraryImport(Lib, EntryPoint = "rc_sync_open", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial SyncHandle SyncOpen(string statePath, string device);
    [LibraryImport(Lib, EntryPoint = "rc_sync_free")] internal static partial void SyncFree(IntPtr sync);
    [LibraryImport(Lib, EntryPoint = "rc_sync_set", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial void SyncSet(SyncHandle sync, string key, string? value, ulong timeMs);
    [LibraryImport(Lib, EntryPoint = "rc_sync_import", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial void SyncImport(SyncHandle sync, string key, string value, ulong timeMs);
    [LibraryImport(Lib, EntryPoint = "rc_sync_get", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr SyncGet(SyncHandle sync, string key);
    [LibraryImport(Lib, EntryPoint = "rc_sync_join_library")] internal static partial void SyncJoinLibrary(SyncHandle sync);
    [LibraryImport(Lib, EntryPoint = "rc_sync_book_key", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr SyncBookKey(string identifier, string fileName);
    [LibraryImport(Lib, EntryPoint = "rc_sync_run_folder", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr SyncRunFolder(SyncHandle sync, string folder, ulong nowMs);
    [LibraryImport(Lib, EntryPoint = "rc_sync_run_webdav", StringMarshalling = StringMarshalling.Utf8)]
    internal static unsafe partial IntPtr SyncRunWebDav(SyncHandle sync, string url, string user, string password, ulong nowMs,
        delegate* unmanaged[Cdecl]<IntPtr, byte*, byte*, byte*, byte*, nuint, IntPtr, int> send, IntPtr ctx);
    [LibraryImport(Lib, EntryPoint = "rc_http_respond")]
    internal static unsafe partial void HttpRespond(IntPtr response, ushort status, byte* body, nuint bodyLen);
}

/// <summary>An open sync state; freed once nothing uses it, even if a sync is still running.</summary>
internal sealed class SyncHandle : SafeHandleZeroOrMinusOneIsInvalid
{
    public SyncHandle() : base(ownsHandle: true) { }

    protected override bool ReleaseHandle()
    {
        Native.SyncFree(handle);
        return true;
    }
}

/// <summary>
/// The outcome of a sync, from the core's JSON:
/// {"ok":true,"read":1,"written":2,"waiting":0,"newerApp":false,"devices":2} or
/// {"ok":false,"error":"libraryChanged"|"storage"|"address","message":"..."}.
/// </summary>
public sealed record SyncResult(bool Ok, string Error, string Message, int Read, int Written, int Waiting, bool NewerApp, int Devices)
{
    public bool LibraryChanged => Error == "libraryChanged";

    public static SyncResult Failed(string message) => new(false, "storage", message, 0, 0, 0, false, 0);

    public static SyncResult Parse(string? json)
    {
        if (string.IsNullOrEmpty(json)) return Failed("Sync stopped unexpectedly.");
        try
        {
            using var doc = JsonDocument.Parse(json);
            var r = doc.RootElement;
            int Int(string name) => r.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.Number ? v.GetInt32() : 0;
            string Str(string name) => r.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.String ? v.GetString() ?? "" : "";
            var ok = r.TryGetProperty("ok", out var o) && o.ValueKind == JsonValueKind.True;
            var newer = r.TryGetProperty("newerApp", out var n) && n.ValueKind == JsonValueKind.True;
            return new SyncResult(ok, Str("error"), Str("message"), Int("read"), Int("written"), Int("waiting"), newer, Int("devices"));
        }
        catch (JsonException)
        {
            return Failed("Sync stopped unexpectedly.");
        }
    }
}

/// <summary>
/// The sync state of this device (docs/SYNC.md), kept by the core in one file. May be used from
/// several threads; the Run methods block, so call them off the UI thread. No WinUI types here:
/// Reader.Tests compiles this file directly.
/// </summary>
public sealed class CoreSync : IDisposable
{
    public const string ThemeKey = "setting/theme";

    private readonly SyncHandle handle;

    private CoreSync(SyncHandle handle) => this.handle = handle;

    /// <summary>Opens the state at statePath, or starts one for device (a random lowercase UUID made once).</summary>
    public static CoreSync Open(string statePath, string device)
    {
        var h = Native.SyncOpen(statePath, device);
        if (h.IsInvalid)
        {
            h.Dispose();
            throw new InvalidDataException("The sync state can't be opened.");
        }
        return new CoreSync(h);
    }

    public static ulong NowMs => (ulong)DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

    /// <summary>The key for a book's position: its own identifier when it has one, otherwise its file name.</summary>
    public static string BookKey(string identifier, string fileName) => Take(Native.SyncBookKey(identifier, fileName)) ?? "";

    /// <summary>"&lt;spine&gt; &lt;progression&gt;" with 5 decimals, whatever the user's language.</summary>
    public static string PositionValue(int spine, double progression) =>
        $"{Math.Max(0, spine)} {Math.Clamp(double.IsFinite(progression) ? progression : 0, 0, 1).ToString("F5", CultureInfo.InvariantCulture)}";

    public static (int Spine, double Progression)? ParsePosition(string? value)
    {
        var parts = value?.Split(' ');
        if (parts is not { Length: 2 }) return null;
        if (!int.TryParse(parts[0], NumberStyles.None, CultureInfo.InvariantCulture, out var spine)) return null;
        if (!double.TryParse(parts[1], NumberStyles.Float, CultureInfo.InvariantCulture, out var p) || !double.IsFinite(p)) return null;
        return (spine, Math.Clamp(p, 0, 1));
    }

    /// <summary>Sets a value (null deletes it); timeMs is when the user made the change.</summary>
    public void Set(string key, string? value, ulong timeMs) => Native.SyncSet(handle, key, value, timeMs);

    /// <summary>A value the app had before sync was on; never replaces a newer one. timeMs 0 if unknown.</summary>
    public void Import(string key, string value, ulong timeMs = 0) => Native.SyncImport(handle, key, value, timeMs);

    /// <summary>The value, or null. Waits while a sync is running.</summary>
    public string? Get(string key) => Take(Native.SyncGet(handle, key));

    /// <summary>After "libraryChanged", when the user chooses to sync with the folder as it is now.</summary>
    public void JoinLibrary() => Native.SyncJoinLibrary(handle);

    /// <summary>Syncs through a folder on this computer. Blocks.</summary>
    public SyncResult RunFolder(string folder, ulong nowMs) => SyncResult.Parse(Take(Native.SyncRunFolder(handle, folder, nowMs)));

    /// <summary>Syncs with a WebDAV server; the requests go out through HttpClient. Blocks.</summary>
    public unsafe SyncResult RunWebDav(string url, string user, string password, ulong nowMs)
    {
        var context = GCHandle.Alloc(new WebDav(SharedClient));
        try
        {
            delegate* unmanaged[Cdecl]<IntPtr, byte*, byte*, byte*, byte*, nuint, IntPtr, int> send = &Send;
            return SyncResult.Parse(Take(Native.SyncRunWebDav(handle, url, user, password, nowMs, send, GCHandle.ToIntPtr(context))));
        }
        finally
        {
            context.Free();
        }
    }

    public void Dispose() => handle.Dispose();

    private static string? Take(IntPtr p)
    {
        if (p == IntPtr.Zero) return null;
        try { return Marshal.PtrToStringUTF8(p); }
        finally { Native.StringFree(p); }
    }

    // ---- HTTP for WebDAV (docs/SYNC.md): the system's client, 30 seconds, no cookies, no redirects.

    /// <summary>What the core's callback reaches through ctx.</summary>
    private sealed class WebDav(HttpClient client)
    {
        public HttpClient Client { get; } = client;
    }

    private static readonly HttpClient SharedClient = CreateClient();

    private static HttpClient CreateClient()
    {
        var handler = new HttpClientHandler { UseCookies = false, AllowAutoRedirect = false };
        var client = new HttpClient(handler) { Timeout = TimeSpan.FromSeconds(30) };
        client.DefaultRequestHeaders.UserAgent.Add(new ProductInfoHeaderValue("UntitledReader", AppVersion));
        return client;
    }

    /// <summary>The app's version, "0.1.0", for the User-Agent; nothing personal.</summary>
    private static string AppVersion => typeof(CoreSync).Assembly.GetName().Version is { } v ? v.ToString(3) : "0";

    /// <summary>
    /// Called by the core on the syncing thread for each request: sends it synchronously, hands the
    /// answer to rc_http_respond and returns 0, or returns 1 when the server couldn't be reached.
    /// Never lets an exception out, and never logs (the Authorization header holds the password).
    /// </summary>
    [UnmanagedCallersOnly(CallConvs = new[] { typeof(CallConvCdecl) })]
    private static unsafe int Send(IntPtr ctx, byte* method, byte* url, byte* headers, byte* body, nuint bodyLen, IntPtr response)
    {
        try
        {
            if (GCHandle.FromIntPtr(ctx).Target is not WebDav webDav) return 1;
            var m = Marshal.PtrToStringUTF8((IntPtr)method) ?? "";
            var u = Marshal.PtrToStringUTF8((IntPtr)url) ?? "";
            var h = Marshal.PtrToStringUTF8((IntPtr)headers) ?? "";
            using var request = new HttpRequestMessage(new HttpMethod(m), u);
            var contentHeaders = new List<(string Name, string Value)>();
            foreach (var line in h.Split('\n', StringSplitOptions.RemoveEmptyEntries))
            {
                var colon = line.IndexOf(':');
                if (colon <= 0) continue;
                var name = line[..colon].Trim();
                var value = line[(colon + 1)..].Trim();
                // Content-Type and the like belong on the content, not the request.
                if (!request.Headers.TryAddWithoutValidation(name, value)) contentHeaders.Add((name, value));
            }
            if (bodyLen > 0 || contentHeaders.Count > 0)
            {
                var bytes = bodyLen > 0 ? new ReadOnlySpan<byte>(body, checked((int)bodyLen)).ToArray() : Array.Empty<byte>();
                var content = new ByteArrayContent(bytes);
                foreach (var (name, value) in contentHeaders) content.Headers.TryAddWithoutValidation(name, value);
                request.Content = content;
            }
            using var reply = webDav.Client.Send(request);
            using var stream = reply.Content.ReadAsStream();
            using var buffer = new MemoryStream();
            stream.CopyTo(buffer);
            var answer = buffer.ToArray();
            fixed (byte* p = answer)
            {
                Native.HttpRespond(response, (ushort)reply.StatusCode, p, (nuint)answer.Length);
            }
            return 0;
        }
        catch
        {
            return 1;
        }
    }
}
