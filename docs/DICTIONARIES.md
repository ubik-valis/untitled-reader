# Looking up words

Select a word (or up to four) and pick **Look Up** in the bar under the selection.

| Platform | What it shows |
|---|---|
| Mac, iPhone, iPad | The system dictionary. If none is installed, the system offers to download one. |
| Windows, Linux | The dictionaries the person added (below). Without one, the panel says how to add one. |
| Android | The dictionaries the person added. If none has the word, **Look Up in Another App…** hands it to an installed dictionary or translation app (`ACTION_PROCESS_TEXT`), if there is one. |

## Adding a dictionary (Windows, Linux, Android)

**Add Dictionary…** in the dictionary panel takes a **StarDict** dictionary: a `.zip`,
`.tar.gz` (or `.tgz`, `.tar`) holding one, or its files picked together (`.ifo`, `.idx` or
`.idx.gz`, `.dict` or `.dict.dz`, and `.syn` if it has one). Other archives (`.tar.bz2`, `.7z`,
`.rar`) have to be unpacked first; the app says so. Every file gets a result: what was added, and
why anything else wasn't.

The core (`core/src/dict.rs`) checks each dictionary (every entry must lie inside its `.dict`
file), unpacks it into the app's own folder and reads only the entries a lookup needs:

- Windows: `%LOCALAPPDATA%\…\Dictionaries`; Linux: `~/.local/share/untitled-reader/dictionaries`;
  Android: the app's private `files/dictionaries`.
- **Dictionaries (n)** at the bottom of the panel lists them, with **Remove** (asked twice).

## Finding the word

The selected text is trimmed of punctuation. Each dictionary is searched for the word as
written, then in lower case and with a capital, then (for English-looking words) a few simple
endings removed: *cats → cat, running → run, happiest → happy, stopped → stop*. Other spellings
listed in a `.syn` file are found too. At most five entries per dictionary are shown.

Entries in HTML, Pango or XDXF markup are turned into plain text; the page shows only text, so
nothing in a dictionary file can run.

## Not yet

- Dictionaries bundled with the app: they need a licence decision (Wiktionary data is CC BY-SA).
- Dictionary forms (lemmas) beyond the simple English endings, and a vocabulary list.
- Sound and pictures in entries.
