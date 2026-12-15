# Highlights, notes and bookmarks

How the reader keeps highlights, notes and bookmarks, and how each app connects them.

## What people can do

- **Highlight:** select text; a bar appears under it with six colours (yellow, green, blue,
  pink, purple, orange) and **Note**. Tapping a colour highlights the text.
- **Note:** **Note** highlights the text and opens a note editor. A highlight with a note has a
  dotted underline as well, so notes don't depend on colour alone.
- **Change or delete:** tap a highlight to get the bar again, with the current colour ticked,
  **Edit note** and **Delete**.
- **Bookmark:** the bookmark button in the reader's bar marks the page shown (or removes the
  mark). A bookmarked page shows a small ribbon in its top corner.
- **Notes list:** the notes button shows every highlight, note and bookmark of the book by
  chapter, with **Go to**, **Edit note** and **Delete**, and **Copy as Markdown** for all of
  them. Deleted ones stay under **Recently deleted** for 30 days and can be restored.
- **Save…** in the notes list saves them all as a file: **Markdown** (for notes apps),
  **CSV** (for spreadsheets; cells that start with `=`, `+`, `-` or `@` get a `'` so they are
  never run as formulas) or **JSON** (for other apps). The core writes the file's text and name
  (`<title> - Notes.md`); each app asks where to save it. Nothing leaves the device unless the
  person picks a cloud folder.

Everything stays on the device, in the same sync state as reading positions. With sync on it
reaches the person's other devices through their own folder or WebDAV server, and nowhere else.

## Where it lives

All of the user interface (the colour bar, the note editor, the notes list, the bookmark ribbon)
is in the shared page script, `reader-js/reader.js`, and its stylesheet, so it looks and works
the same on every system. It sits outside the book's `<body>`, so book styles never reach it.

The data and its rules are in the core, `core/src/annotations.rs`.

### Keys

One key per field, so two devices changing different fields of the same highlight (one the
colour, the other the note) both keep their change:

| Key | Value |
| --- | --- |
| `ann/<book>/<id>/at` | `<spine> <start> <end> <progression>` |
| `ann/<book>/<id>/quote` | the marked text (at most 2000 characters) |
| `ann/<book>/<id>/context` | up to 32 characters before and after, separated by a line break |
| `ann/<book>/<id>/color` | `yellow`, `green`, `blue`, `pink`, `purple` or `orange` |
| `ann/<book>/<id>/note` | the note (at most 10 000 characters) |
| `ann/<book>/<id>/kind` | `bookmark` for bookmarks; absent for highlights |
| `ann/<book>/<id>/made` | when it was made (ms since 1970) |
| `ann/<book>/<id>/edited` | when the colour or note last changed |
| `ann/<book>/<id>/deleted` | when it was deleted |

- `<book>` is the same key as in `pos/<book>`; `<id>` is the time in hex, part of the device id
  and a counter, so two devices never make the same id.
- `start` and `end` count UTF-16 units over all text under the chapter's `<body>`. Fonts, themes
  and screen sizes don't change them. `progression` is how far through the chapter the page with
  the highlight starts, for sorting and for jumping to it from another chapter.

### Rules

- **Finding it again:** if the text at `start`–`end` is no longer the quote (a new edition of
  the book file), the page script looks for the quote, preferring a place with the same text
  before and after it and close to the old place, and saves the new place. If the quote isn't
  in the chapter any more, the highlight is not drawn; the notes list says so and keeps the note.
- **Delete and edit on two devices:** an edit made after a delete on another device wins, and the
  highlight comes back.
- **Recently deleted:** deleted ones are removed for good 30 days after deletion (when the book
  is next opened).

## Connecting an app

The app passes messages between the page script and the core. Nothing else.

1. After the page's `ready` message, call the core with `{"op":"list"}` and give the answer to
   the page: `reader.annotations(<answer>)`. The answer is JSON, which is valid JavaScript.
2. Pass every `{"type":"annotations",…}` message to the core unchanged and give the answer to the
   page the same way.
3. `{"type":"goto","spine":n,"progression":p}`: open chapter `n` at `#rp=p`.
4. `{"type":"copy","text":…}`: put the text on the clipboard.
5. `{"type":"panel","open":true|false}`: the note editor or notes list opened or closed. While it
   is open, keys belong to the page: an app with its own keyboard shortcuts for page turns turns
   them off.
6. Two buttons in the reader's bar: **Bookmark** runs `reader.bookmark()`, **Notes** runs
   `reader.notebook()`.

The core call is `rc_annotations(sync, book, book_key, spine, message, now_ms)` in C,
`Core.annotations(…)` on Android and `reader_core::annotations::apply(…)` in Rust.

## Not yet

- Export in the Readium annotation format.
- When two devices write different note texts at the same time, the later one wins; the other
  text is not kept yet.
- Imports from other readers (Kindle "My Clippings", KOReader).
- Search in notes, and labels beyond the six colours.
