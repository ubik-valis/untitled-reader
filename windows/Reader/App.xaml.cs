using System;
using System.IO;
using System.Threading.Tasks;
using Microsoft.UI.Xaml;

namespace UntitledReader;

public partial class App : Application
{
    private Window? window;

    public App()
    {
        InitializeComponent();
        // A crash is written to a file on this computer only (crash.log next to the app's state),
        // so it can be found and fixed. Nothing is sent anywhere.
        UnhandledException += (_, e) => CrashLog.Write(e.Exception);
        AppDomain.CurrentDomain.UnhandledException += (_, e) => CrashLog.Write(e.ExceptionObject as Exception);
        TaskScheduler.UnobservedTaskException += (_, e) => CrashLog.Write(e.Exception);
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        window = new MainWindow();
        window.Activate();
    }
}

/// <summary>Keeps the last few crashes in %LOCALAPPDATA%\UntitledReader\crash.log (at most 64 KB).</summary>
internal static class CrashLog
{
    public static string FilePath => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "UntitledReader", "crash.log");

    public static void Write(Exception? e)
    {
        if (e is null) return;
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(FilePath)!);
            if (File.Exists(FilePath) && new FileInfo(FilePath).Length > 64 * 1024) File.Delete(FilePath);
            File.AppendAllText(FilePath, $"{DateTime.UtcNow:O} {typeof(App).Assembly.GetName().Version}\n{e}\n\n");
        }
        catch
        {
            // Nothing more can be done while crashing.
        }
    }
}
