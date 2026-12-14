using Microsoft.UI.Dispatching;
using Windows.Security.Credentials;

namespace UntitledReader;

public enum SyncMode { Off, Folder, WebDav }

/// <summary>
/// Where sync goes (docs/SYNC.md), kept in the app's state file. Never the password. Preset and
/// Server are what was picked and typed for WebDAV (Address is made from them); empty in older files.
/// </summary>
public sealed record SyncSettings(SyncMode Mode = SyncMode.Off, string Folder = "", string Address = "", string User = "", string Device = "",
    string? Preset = "", string? Server = "")
{
    /// <summary>Whether both sync with the same place (the same folder, or the same server address and user).</summary>
    public bool SamePlace(SyncSettings other) => Mode == other.Mode && Mode switch
    {
        SyncMode.Folder => string.Equals(Folder.TrimEnd('\\', '/'), other.Folder.TrimEnd('\\', '/'), StringComparison.OrdinalIgnoreCase),
        SyncMode.WebDav => Address == other.Address && User == other.User,
        _ => true,
    };
}

/// <summary>
/// Runs sync for the window: one sync at a time on a background thread, results back on the UI
/// thread. Triggers: start, window activation, closing a book, every 5 minutes, and the buttons.
/// Everything here except the background work runs on the UI thread.
/// </summary>
internal sealed class SyncManager : IDisposable
{
    private static string StatePath =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "UntitledReader", "sync-state.txt");

    private readonly State state;
    private readonly DispatcherQueue ui;
    private readonly DispatcherQueueTimer timer;
    private readonly Func<List<(string Key, string Value)>> knownPositions;
    private CoreSync? session;
    private bool running, again;
    private SyncResult? last;
    private DateTime lastSuccess;

    /// <summary>A sync finished: its outcome and, after a successful one, the synced theme.</summary>
    public event Action<SyncResult, string?>? Finished;
    /// <summary>The status line may have changed.</summary>
    public event Action? Changed;

    /// <param name="knownPositions">Every position the app has saved, as sync keys and values.</param>
    public SyncManager(State state, DispatcherQueue ui, Func<List<(string Key, string Value)>> knownPositions)
    {
        this.state = state;
        this.ui = ui;
        this.knownPositions = knownPositions;
        timer = ui.CreateTimer();
        timer.Interval = TimeSpan.FromMinutes(5);
        timer.Tick += (_, _) => Run();
        timer.Start();
    }

    public bool IsOn => state.Sync.Mode != SyncMode.Off;
    public bool IsRunning => running;
    /// <summary>The last sync's outcome since the app started, or null.</summary>
    public SyncResult? Last => last;
    /// <summary>When the last successful sync finished, or null.</summary>
    public DateTime? LastSynced => last is { Ok: true } ? lastSuccess : null;

    /// <summary>The sync state, opened when first needed while sync is on.</summary>
    private CoreSync? Session => session is not null || !IsOn ? session : OpenSession();

    /// <summary>The sync state, opened even while sync is off (to test a place before it is saved).</summary>
    private CoreSync? OpenSession()
    {
        if (session is not null) return session;
        if (state.Sync.Device.Length == 0)
        {
            state.Sync = state.Sync with { Device = Guid.NewGuid().ToString() };
            state.Save();
        }
        try { session = CoreSync.Open(StatePath, state.Sync.Device); }
        catch (Exception e) { last = SyncResult.Failed(e.Message); }
        return session;
    }

    /// <summary>Cloud folders on this computer, looked for off the UI thread; none if that fails.</summary>
    public static async Task<List<FoundFolder>> FindFoldersAsync()
    {
        try { return await Task.Run(() => CoreSync.FindFolders()); }
        catch (Exception) { return new List<FoundFolder>(); }
    }

    /// <summary>
    /// Tests a folder before it is saved, off the UI thread. create: make the folder first (a
    /// suggested place's "Reader" folder); a folder someone picked must already exist.
    /// </summary>
    public async Task<SetupAnswer> CheckFolderAsync(string folder, bool create)
    {
        if (OpenSession() is not { } s) return SetupAnswer.Failed(last?.Message is { Length: > 0 } m ? m : "Sync can't start on this computer.");
        return await Task.Run(() =>
        {
            try
            {
                if (create) Directory.CreateDirectory(folder);
                if (!Directory.Exists(folder)) return SetupAnswer.Failed("This folder can't be found. Choose it again.");
                var target = SyncFolderFor(folder);
                Directory.CreateDirectory(target);
                return s.CheckFolder(target);
            }
            catch (Exception e)
            {
                return SetupAnswer.Failed($"Couldn't use this folder: {e.Message}");
            }
        });
    }

    /// <summary>Tests a WebDAV place before it is saved, off the UI thread. Never logs the password.</summary>
    public async Task<SetupAnswer> CheckWebDavAsync(string url, string user, string password)
    {
        if (OpenSession() is not { } s) return SetupAnswer.Failed(last?.Message is { Length: > 0 } m ? m : "Sync can't start on this computer.");
        return await Task.Run(() =>
        {
            try { return s.CheckWebDav(url, user, password); }
            catch (Exception) { return SetupAnswer.Failed("The server couldn't be reached. Check the address and your connection."); }
        });
    }

    /// <summary>Records a change the user made now, if sync is on.</summary>
    public void Set(string key, string? value)
    {
        if (key.Length > 0 && IsOn) Session?.Set(key, value, CoreSync.NowMs);
    }

    /// <summary>The synced value, or null. Off the UI thread, because it waits for a running sync; gives up after a moment.</summary>
    public async Task<string?> GetAsync(string key)
    {
        if (key.Length == 0 || !IsOn || Session is not { } s) return null;
        var get = Task.Run(() => s.Get(key));
        try { return await Task.WhenAny(get, Task.Delay(1500)) == get ? await get : null; }
        catch (ObjectDisposedException) { return null; }
    }

    /// <summary>
    /// Highlights, notes and bookmarks (rc_annotations): one message from the page script, passed
    /// as it came, and the answer for reader.annotations(…), or null. Kept in the sync state even
    /// while sync is off (it only leaves this computer when sync is on). Blocks while a sync runs.
    /// </summary>
    public string? Annotations(CoreBook book, string key, int spine, string message)
    {
        if (key.Length == 0 || OpenSession() is not { } s) return null;
        try { return s.Annotations(book, key, spine, message, CoreSync.NowMs); }
        catch (ObjectDisposedException) { return null; }
    }

    private Task annotating = Task.CompletedTask;

    /// <summary>
    /// <see cref="Annotations"/> off the UI thread, one message at a time in the order they came.
    /// Call on the UI thread; the book must stay open until <see cref="AnnotationsDone"/>.
    /// </summary>
    public Task<string?> AnnotationsAsync(CoreBook book, string key, int spine, string message)
    {
        if (key.Length == 0 || OpenSession() is not { } s) return Task.FromResult<string?>(null);
        var now = CoreSync.NowMs;
        var next = annotating.ContinueWith<string?>(_ =>
        {
            try { return s.Annotations(book, key, spine, message, now); }
            catch (Exception) { return null; }
        }, CancellationToken.None, TaskContinuationOptions.None, TaskScheduler.Default);
        annotating = next;
        return next;
    }

    /// <summary>Done once every annotations call started so far has finished (then a book may be freed).</summary>
    public Task AnnotationsDone => annotating;

    /// <summary>Starts a sync unless one is running. user: from a button, so run again afterwards if busy.</summary>
    public void Run(bool user = false)
    {
        var settings = state.Sync;
        if (settings.Mode == SyncMode.Off) return;
        if (running)
        {
            again |= user;
            return;
        }
        if (Session is not { } s)
        {
            Changed?.Invoke();
            return;
        }
        var known = knownPositions();
        running = true;
        Changed?.Invoke();
        Task.Run(() => Work(s, settings, known)).ContinueWith(t =>
        {
            var (result, theme) = t.IsCompletedSuccessfully ? t.Result : (SyncResult.Failed("Sync stopped unexpectedly."), null);
            ui.TryEnqueue(() => Done(result, theme));
        }, TaskScheduler.Default);
    }

    /// <summary>
    /// Sync keeps its own folder and never mixes its files with someone's books: a sync folder is
    /// used as it is; a folder holding one (iCloud Drive with "Untitled Reader Sync" in it) uses
    /// that; a folder holding books gets a "Reader" folder inside (the same place the iPhone and
    /// Mac apps use when given that folder).
    /// </summary>
    public static string SyncFolderFor(string picked)
    {
        try
        {
            if (IsSyncFolder(picked)) return picked;
            // "Reader" (the name every app uses at the top of a cloud drive) wins when there are
            // several, so all devices meet in the same one.
            var found = Directory.EnumerateDirectories(picked)
                .Where(c => IsSyncFolder(c) && !Path.GetFileName(c).StartsWith('.'))
                .OrderBy(c => Path.GetFileName(c) == "Reader" ? 0 : 1).ThenBy(c => c, StringComparer.Ordinal)
                .FirstOrDefault();
            if (found is not null) return found;
            if (HoldsBooks(picked)) return Path.Combine(picked, "Reader");
        }
        catch { }
        return picked;
    }

    private static bool IsSyncFolder(string dir) => Directory.Exists(Path.Combine(dir, "devices"));

    /// <summary>Book files directly in a folder: such a folder is someone's library.</summary>
    public static bool HoldsBooks(string dir)
    {
        string[] kinds = [".epub", ".pdf", ".mobi", ".azw3", ".azw", ".cbz", ".fb2"];
        try { return Directory.EnumerateFiles(dir).Any(f => kinds.Contains(Path.GetExtension(f).ToLowerInvariant())); }
        catch { return false; }
    }

    private static (SyncResult, string?) Work(CoreSync s, SyncSettings settings, List<(string Key, string Value)> known)
    {
        try
        {
            SyncResult result;
            if (settings.Mode == SyncMode.Folder)
            {
                if (settings.Folder.Length == 0) return (SyncResult.Failed("Choose a folder to sync with."), null);
                if (!Directory.Exists(settings.Folder)) return (SyncResult.Failed("The sync folder can't be found. Check that it's still there, or choose it again."), null);
                // Set up with a books folder before sync made its own folder: use its own folder there.
                var target = SyncFolderFor(settings.Folder);
                Directory.CreateDirectory(target);
                s.NameDevice("Windows PC");
                result = s.RunFolder(target, CoreSync.NowMs);
            }
            else
            {
                s.NameDevice("Windows PC");
                result = s.RunWebDav(settings.Address, settings.User, Passwords.Load(settings.User) ?? "", CoreSync.NowMs);
            }
            if (!result.Ok) return (result, null);
            // Positions the app knew before sync was on; they never replace a newer one.
            foreach (var (key, value) in known) s.Import(key, value, 0);
            return (result, s.Get(CoreSync.ThemeKey));
        }
        catch (Exception e)
        {
            return (SyncResult.Failed(e.Message), null);
        }
    }

    private void Done(SyncResult result, string? theme)
    {
        running = false;
        last = result;
        if (result.Ok) lastSuccess = DateTime.Now;
        Finished?.Invoke(result, theme);
        Changed?.Invoke();
        if (again)
        {
            again = false;
            Run(user: true);
        }
    }

    /// <summary>After "libraryChanged", or after switching to a different place: sync with the folder or server as it is now.</summary>
    public async void JoinLibrary()
    {
        if (Session is not { } s) return;
        await Task.Run(() => s.JoinLibrary());
        Run(user: true);
    }

    public void TurnOff()
    {
        state.Sync = state.Sync with { Mode = SyncMode.Off };
        state.Save();
        Passwords.Remove();
        last = null;
        Changed?.Invoke();
    }

    /// <summary>The other devices sharing the library, one a line ("Mac · active 2 h ago"), or "".</summary>
    public string OtherDevices => IsOn && session is not null ? SyncDevice.OthersText(session.Devices()) : "";

    /// <summary>"Last synced 14:02 · 2 devices", the error, or the newer-app notice (docs/SYNC.md).</summary>
    public string Status
    {
        get
        {
            if (!IsOn) return "Sync is off.";
            if (running) return "Syncing…";
            if (last is null) return "Not synced yet.";
            if (!last.Ok) return last.Message.Length > 0 ? last.Message : "Sync didn't work. Try again later.";
            if (last.NewerApp) return "Another device uses a newer version of the app; update to sync everything";
            return $"Last synced {lastSuccess:t} · {last.Devices} {(last.Devices == 1 ? "device" : "devices")}";
        }
    }

    public void Dispose()
    {
        timer.Stop();
        session?.Dispose();
    }
}

/// <summary>
/// The WebDAV password, in Windows Credential Locker and nowhere else. Never logged.
/// </summary>
internal static class Passwords
{
    private const string Resource = "Untitled Reader WebDAV";

    public static string? Load(string user)
    {
        if (user.Length == 0) return null;
        try
        {
            var credential = new PasswordVault().Retrieve(Resource, user);
            credential.RetrievePassword();
            return credential.Password;
        }
        catch
        {
            return null; // none saved
        }
    }

    /// <summary>Replaces the saved password; an empty one removes it. Throws if the locker refuses.</summary>
    public static void Save(string user, string password)
    {
        Remove();
        if (user.Length > 0 && password.Length > 0) new PasswordVault().Add(new PasswordCredential(Resource, user, password));
    }

    public static bool Has(string user) => Load(user) is not null;

    public static void Remove()
    {
        try
        {
            var vault = new PasswordVault();
            foreach (var c in vault.FindAllByResource(Resource)) vault.Remove(c);
        }
        catch
        {
            // FindAllByResource throws when there is none.
        }
    }
}
