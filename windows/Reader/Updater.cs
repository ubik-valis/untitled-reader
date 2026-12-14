using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text.Json;

namespace UntitledReader;

/// <summary>The core's update functions (core/src/update.rs).</summary>
internal static partial class Native
{
    [LibraryImport("reader_core", EntryPoint = "rc_update_check", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr UpdateCheck(byte[] text, nuint len, string sig, string current, string file);
    [LibraryImport("reader_core", EntryPoint = "rc_update_enabled")]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool UpdateEnabled();
    [LibraryImport("reader_core", EntryPoint = "rc_update_file_matches", StringMarshalling = StringMarshalling.Utf8)]
    [return: MarshalAs(UnmanagedType.U1)]
    internal static partial bool UpdateFileMatches(string path, string sha256);
}

/// <summary>
/// Updates for the app installed with the setup program (not the Microsoft Store version, which
/// the Store updates). Only after the person said yes: once a day the app fetches the newest
/// release's signed update list from GitHub (GitHub sees the address and the app version), the
/// core checks its signature, the new setup program downloads quietly and must match the signed
/// checksum, and it installs when the app closes, or at once with "Restart now".
/// Nothing else is sent; no account, no identifier.
/// </summary>
internal sealed class Updater
{
    private const string Latest = "https://github.com/ubik-valis/untitled-reader/releases/latest/download/";
    private readonly State state;
    private static readonly HttpClient http = new(new HttpClientHandler { UseCookies = false, AllowAutoRedirect = true }) { Timeout = TimeSpan.FromMinutes(10) };

    /// <summary>A new version has downloaded and checks out: its number.</summary>
    public event Action<string>? Ready;

    public Updater(State state) => this.state = state;

    /// <summary>This copy can update itself: installed by the setup program, and the build has a key.</summary>
    public static bool Possible
    {
        get
        {
            try
            {
                var programs = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs");
                var installed = AppContext.BaseDirectory.StartsWith(programs, StringComparison.OrdinalIgnoreCase)
                    || AppContext.BaseDirectory.StartsWith(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), StringComparison.OrdinalIgnoreCase);
                return installed && Native.UpdateEnabled();
            }
            catch { return false; }
        }
    }

    public static string CurrentVersion =>
        typeof(Updater).Assembly.GetName().Version is { } v ? $"{v.Major}.{v.Minor}.{v.Build}" : "0.0.0";

    private static string FileName =>
        $"UntitledReader-windows-{(RuntimeInformation.ProcessArchitecture == Architecture.Arm64 ? "arm64" : "x64")}-setup.exe";

    private static string Folder => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "UntitledReader", "updates");

    /// <summary>A downloaded update that still checks out, or null.</summary>
    public string? Pending =>
        state.Update.PendingFile is { Length: > 0 } f && File.Exists(f) && state.Update.PendingSha256.Length == 64
        && Native.UpdateFileMatches(f, state.Update.PendingSha256)
        && Version.TryParse(state.Update.PendingVersion, out var v) && Version.TryParse(CurrentVersion, out var now) && v > now
            ? f : null;

    /// <summary>Checks if it's on and a day has passed (or `now`); downloads in the background.</summary>
    public async Task CheckAsync(bool now = false)
    {
        if (!Possible || state.Update.Automatic != true) return;
        var stamp = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        if (!now && stamp - state.Update.CheckedAt < 24 * 3600) return;
        state.Update = state.Update with { CheckedAt = stamp };
        state.Save();
        try
        {
            var text = await http.GetByteArrayAsync(Latest + "update.txt");
            var sig = await http.GetStringAsync(Latest + "update.txt.sig");
            var answer = Take(Native.UpdateCheck(text, (nuint)text.Length, sig, CurrentVersion, FileName));
            if (answer is null) return;
            using var doc = JsonDocument.Parse(answer);
            var root = doc.RootElement;
            if (root.GetProperty("status").GetString() != "available") return;
            var version = root.GetProperty("version").GetString() ?? "";
            var url = root.GetProperty("url").GetString() ?? "";
            var sha = root.GetProperty("sha256").GetString() ?? "";
            if (state.Update.PendingVersion == version && Pending is not null) { Ready?.Invoke(version); return; }

            Directory.CreateDirectory(Folder);
            foreach (var old in Directory.EnumerateFiles(Folder)) { try { File.Delete(old); } catch { } }
            var dest = Path.Combine(Folder, $"UntitledReader-{version}-setup.exe");
            var temp = dest + ".part";
            await using (var src = await http.GetStreamAsync(url))
            await using (var file = File.Create(temp))
                await src.CopyToAsync(file);
            // Only a file with the signed checksum is ever kept, let alone run.
            if (!Native.UpdateFileMatches(temp, sha)) { File.Delete(temp); return; }
            File.Move(temp, dest, overwrite: true);
            state.Update = state.Update with { PendingFile = dest, PendingVersion = version, PendingSha256 = sha };
            state.Save();
            Ready?.Invoke(version);
        }
        catch
        {
            // No connection or GitHub unreachable: try again tomorrow, quietly.
        }
    }

    /// <summary>Runs the downloaded setup quietly for this user. relaunch: open the app again after.</summary>
    public bool Install(bool relaunch)
    {
        if (Pending is not { } file) return false;
        try
        {
            var args = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER" + (relaunch ? " /relaunch=1" : "");
            Process.Start(new ProcessStartInfo(file, args) { UseShellExecute = false });
            state.Update = state.Update with { PendingFile = "", JustUpdatedFrom = CurrentVersion };
            state.Save();
            return true;
        }
        catch { return false; }
    }

    private static string? Take(IntPtr p)
    {
        if (p == IntPtr.Zero) return null;
        try { return Marshal.PtrToStringUTF8(p); }
        finally { Native.StringFree(p); }
    }
}

/// <summary>Update settings. Automatic: null until the person has been asked.</summary>
public sealed record UpdateSettings(bool? Automatic = null, long CheckedAt = 0, string PendingFile = "", string PendingVersion = "",
    string PendingSha256 = "", string JustUpdatedFrom = "");
