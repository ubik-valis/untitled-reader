using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Media.SpeechSynthesis;

namespace UntitledReader;

/// <summary>Read aloud with a Windows system voice (on the device; nothing is sent anywhere): one
/// sentence at a time, saying when each was spoken to the end so the page can send the next.</summary>
internal sealed class Speaker : IDisposable
{
    private readonly SpeechSynthesizer synth = new();
    private readonly MediaPlayer player = new() { AudioCategory = MediaPlayerAudioCategory.Speech };
    private string? current;
    private int generation;

    /// <summary>A sentence was spoken to the end (raised off the UI thread).</summary>
    public event Action<string>? Finished;
    /// <summary>Nothing could be spoken, with what to tell the person (raised off the UI thread).</summary>
    public event Action<string>? Failed;

    public Speaker()
    {
        player.MediaEnded += (_, _) =>
        {
            var id = Interlocked.Exchange(ref current, null);
            if (id is not null) Finished?.Invoke(id);
        };
        player.MediaFailed += (_, _) =>
        {
            if (Interlocked.Exchange(ref current, null) is not null) Failed?.Invoke("The voice stopped.");
        };
    }

    /// <summary>The installed voice for the book's language (BCP 47), or null for the system's own.</summary>
    internal static VoiceInformation? VoiceFor(IReadOnlyList<VoiceInformation> voices, string lang)
    {
        if (string.IsNullOrWhiteSpace(lang)) return null;
        var primary = lang.Split('-')[0];
        return voices.FirstOrDefault(v => string.Equals(v.Language, lang, StringComparison.OrdinalIgnoreCase))
            ?? voices.FirstOrDefault(v => v.Language.Split('-')[0].Equals(primary, StringComparison.OrdinalIgnoreCase));
    }

    public async Task SpeakAsync(string text, string id, string lang, double rate)
    {
        Stop();
        var gen = ++generation;
        if (SpeechSynthesizer.AllVoices.Count == 0)
        {
            Failed?.Invoke("No voice is installed. Add one in Settings, Time & language, Speech.");
            return;
        }
        if (VoiceFor(SpeechSynthesizer.AllVoices, lang) is { } voice && synth.Voice.Id != voice.Id) synth.Voice = voice;
        synth.Options.SpeakingRate = Math.Clamp(rate, 0.5, 3);
        SpeechSynthesisStream stream;
        try { stream = await synth.SynthesizeTextToStreamAsync(text); }
        catch (Exception)
        {
            if (gen == generation) Failed?.Invoke("The voice couldn't read this sentence.");
            return;
        }
        if (gen != generation) { stream.Dispose(); return; }
        current = id;
        player.Source = MediaSource.CreateFromStream(stream, stream.ContentType);
        player.Play();
    }

    public void Stop()
    {
        generation++;
        current = null;
        player.Pause();
        player.Source = null;
    }

    public void Dispose()
    {
        Stop();
        player.Dispose();
        synth.Dispose();
    }
}
