# Read aloud

**Read Aloud** in the reader's toolbar (**Listen** on Android), or **Read from Here** in the
bar under a selection, reads the book with a **system voice** on the device. Nothing is sent
anywhere; no voice of our own and no online speech service is used.

| Platform | Voice |
|---|---|
| Mac, iPhone, iPad | `AVSpeechSynthesizer` |
| Windows | `Windows.Media.SpeechSynthesis` (a voice can be added in Settings, Time & language, Speech) |
| Linux | Speech Dispatcher's `spd-say` program, if installed. It runs as a separate program; nothing of Speech Dispatcher is linked into the app |
| Android | `TextToSpeech` |

The voice for the book's language is used when one is installed, else the system's own.

## How it works

The page script (`reader-js/reader.js`) splits the chapter into sentences (`Intl.Segmenter`,
or punctuation where there is none) and leaves out what a listener doesn't want: note markers
(`noteref` links, superscript note numbers), the notes themselves, ruby readings and the
reader's own controls. It sends one sentence at a time (`{type:"speak", text, value: id, lang,
rate}`), marks it on the page and turns to the page it is on. The app speaks it and answers
`reader.spoken(id)` when it was spoken to the end; then the page sends the next. At the end of
a chapter it goes on in the next one; at the end of the book it stops and says so.

The controls at the bottom: previous sentence, Pause / Play, next sentence, speed (1×, 1.25×,
1.5×, 2×, 0.75×; kept on this device), and stop. "System voice" says where the voice comes from.

## Limits (owner decisions of 2026-12-15)

- Reading aloud is for **while the book is on screen**: it stops when the app goes to the
  background (iPhone, Android). On Android, reading with the screen off needs a media-playback
  foreground service; that comes with lock-screen controls later (plan §15.7 #78).
- Linux needs Speech Dispatcher; without it the app says so.
- Not yet: word-by-word highlighting, Media Overlays (books with recorded narration), a sleep
  timer, picking a voice.
