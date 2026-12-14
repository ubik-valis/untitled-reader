# Style guide

Untitled Reader looks and reads the same on iOS, iPadOS, macOS, Android, Windows and Linux.
Each app uses its own system's controls (so it feels at home), but the **colours, words, order
of controls and the page itself are the same everywhere**.

Two things make that automatic:

- **The page** is drawn by one shared script and stylesheet (`reader-js/`), with the same
  serif book face, margins, justification and hyphenation on every system.
- **Colours and the status line come from the core** (`core/src/style.rs`): `rc_themes_json`
  and `rc_book_status_json` (Android: `Core.themesJson`, `Core.statusJson`). Apps never
  hard-code a theme colour or the status wording.

## Icon

`design/AppIcon.icon` (Apple Icon Composer). Two pages: ink `#2B3A55` and terracotta
`#D06C42` on paper `#F4ECD8`; dark: `#E9E2D0` and `#E18154` on `#15171C`. Every platform's
icon is rendered from this file (`scripts/make-icons.sh`). Draft until the trademark check.

## Look: Paper & Shelf

Chosen 2026-12-14 (design canvas "Reader style directions"). Warm, calm and bookish: books are
shown by their covers on a shelf, titles are set in a serif, the rest of the interface in the
system's own sans serif, and one terracotta accent. Each system keeps its own controls (Fluent
on Windows, Material 3 on Android, Apple's on iPhone, iPad and Mac, libadwaita-style GTK on Linux);
what is shared is the colours, type roles, spacing, corner radii and the order of things.

### Four looks

The **Appearance** setting picks one: **Automatic** (Paper in light mode, Night in dark mode; the
default), **Paper**, **Night**, **Nordic** or **Glass**. Colours come from the core
(`rc_looks_json`, Android `Core.looksJson`); apps never hard-code them.

| Token | Paper | Night | Nordic | Glass | Used for |
|---|---|---|---|---|---|
| background | `#e9e3d7` | `#0e0f12` | `#d9e0d8` | `#e9e3d7` | behind everything; what glass blurs |
| surface | `#fbf8f2` | `#17191e` | `#f7f8f4` | `#fffdf8` 62 % | library area, cards, sheets |
| surfaceRaised | `#f3eee4` | `#121418` | `#ecf0e9` | `#fffdf8` 38 % | sidebar, Continue card, search field |
| selected | `#e8dfcf` | `#262a31` | `#d9e3d5` | `#ffffff` 75 % | selected sidebar item or segment |
| text | `#2b2620` | `#ece8e1` | `#1f2a26` | `#1e1b17` | titles, body |
| secondary | `#5a5045` | `#a39e95` | `#475450` | `#4a433b` | author, counts, hints |
| accent | `#9a4722` | `#e8956b` | `#3b6654` | `#9a4722` | buttons, progress, focus |
| onAccent | `#ffffff` | `#17191e` | `#ffffff` | `#ffffff` | text on accent buttons |
| separator | `#d8ccb8` | `#3a3e47` | `#c3cfc0` | ink 15 % | lines, outlined buttons |
| track | `#e2d8c6` | `#2a2d34` | `#d2dbcf` | ink 12 % | empty part of progress bars |
| positive | `#2f6b3f` | `#7bc48e` | `#2f6b45` | `#2f6b45` | "Synced" (always with the word) |

A core test checks every pair: text 7:1, everything else 4.5:1, Glass also over a dark cover.
Each look opens books in a matching page theme (Paper and Glass: Sepia, Night: Night, Nordic:
Nordic) until someone picks another in the reader.

**Glass** uses the system's real material where there is one: Liquid Glass (`glassEffect`,
`.regularMaterial`) on iOS, iPadOS and macOS 26; Mica for the window and Acrylic for the sidebar
and bars on Windows 11 (on Windows 10, the plain Paper colours). Android and Linux have no
system blur behind windows, so there Glass draws the see-through colours over the background
with soft blobs of the current book's cover colour. With *Reduce transparency* (Apple),
*Transparency effects off* (Windows) or high contrast on, Glass falls back to Paper.

### Type

| Role | Face | Size / weight |
|---|---|---|
| Screen title ("Library") | system serif: New York (Apple), Georgia or Cambria (Windows), Noto Serif (Android, Linux) | 30 desktop / 28 phone, semibold |
| Book title on a card | system serif | 13–15, semibold for Continue card (19) |
| Everything else | the system's sans serif (SF, Segoe UI Variable, Roboto, Cantarell/Inter) | 13–15 regular, 12 for meta |
| The page | the book's own fonts, else the reader's serif (`reader-js`) | the reader's setting |

Always follow the system text size (Dynamic Type, Windows text scaling, Android font scale).
No bundled fonts yet: a bundled face (e.g. Literata, OFL) is an owner decision (CLAUDE.md, fonts).

### Shapes and spacing

- Radii: window and sheets 14 (Glass 22), cards and Continue card 12, buttons and fields 9,
  selected sidebar item 8 (Glass: fully round), covers 4.
- Spacing on an 8 px grid with 4 for small gaps: 28–32 page margins, 18–22 between sections,
  18 between covers.
- Covers: 2:3, a soft shadow (`0 6 14` at 18 % ink; Night 45 % black). A book without a cover
  gets a plain cover with its title in serif (colour `#fbf8f2`) on one of six muted colours:
  `#8c3b2e`, `#3d5a6c`, `#5b6b3a`, `#b07a2a`, `#6b4a6e`, `#2b3a55`, picked by the sum of the
  title's UTF-8 bytes modulo 6, so a book has the same cover on every device.
- Touch targets at least 44 pt / 48 dp.

### Library

Desktop (Mac, Windows, Linux, iPad landscape): **sidebar** on the left (Library, Reading now,
Finished, Highlights later; sync status at the bottom: tick + "Synced" + "OneDrive · 2 min ago"),
and on the right the title **Library**, search, **Add books**, the **Continue reading** card
(cover, title, author · chapter · percent, progress bar, **Open**) and the **cover grid** (cover,
title, one line of meta: "New", "62%", "Finished").

Phone: the same order in one column; the sidebar becomes a segmented choice under the title
(Library · Reading · Finished); Sync sits in the toolbar.

### Reading screen

The page in its theme with no chrome; a middle tap shows the bars (look's surface, Glass:
material) and the status line stays.

### Page themes

| Theme | Page | Text | Status line | Links | Accent | Bars |
|---|---|---|---|---|---|---|
| Paper | `#fbf8f2` | `#1a1a1a` | `#5a5045` | `#1d4f91` | `#9a4722` | `#f3eee4` |
| Sepia | `#f4ecd8` | `#3b2f22` | `#66543f` | `#6b3d12` | `#9a4722` | `#ebe0c6` |
| Night | `#000000` | `#c8c8c8` | `#9e9e9e` | `#8fb3e8` | `#e8956b` | `#17191e` |
| Nordic | `#eef1ea` | `#23302b` | `#52605a` | `#2c5878` | `#3b6654` | `#e1e8dd` |

Body text has at least 7:1 contrast, everything else at least 4.5:1 (a core test checks
this). The **accent** is the icon's terracotta, darkened on light pages so it stays readable.
It marks buttons, the selected theme and focus. Colour never carries meaning alone.

## Reading screen

```
┌──────────────────────────────────────────┐
│ ‹ Library        Book title     Contents │  top bar      (shown on a tap in the middle)
│                                          │
│              the page                    │
│                                          │
│  ‹   A−   [Paper|Sepia|Night|Nordic]   A+  › │  bottom bar  (shown with the top bar)
│ Chapter 12   12 min left in chapter · 27% │  status line (always)
└──────────────────────────────────────────┘
```

- **Page turns:** tap or click the right third to go forward, the left third to go back
  (mirrored for right-to-left books), swipe, or use the arrow and Page keys.
- **Middle tap** shows or hides both bars together. Bars use the theme's *Bars* colour, the
  book title in *Text*, and buttons in *Accent*.
- **Status line:** chapter title on the left, `12 min left in chapter · 27%` on the right (from
  the core), small type in the *Status line* colour, 24 px from the sides, never covering text.
  The time comes from this device's reading speed, learnt from page turns (core `pace.rs`, kept
  on the device only); until five turns were seen it says `3 pages left in chapter · 27%`.
- **Theme** is a four-way choice (Paper, Sepia, Night, Nordic), not a cycling button, so the current
  one is always visible.
- **Text size** steps by 1 px between 12 and 40 (default 19).
- On desktop systems the top bar's buttons may sit in the window's title bar and stay visible.

### Names (labels and screen reader names)

| Control | Shown | Screen reader name |
|---|---|---|
| Back to the library | ‹ (Library) | Library |
| Contents | list icon (Contents) | Contents |
| Previous page | ‹ | Previous page |
| Smaller text | A− | Smaller text |
| Theme | Paper · Sepia · Night · Nordic | Theme |
| Larger text | A+ | Larger text |
| Next page | › | Next page |

Apple apps may use title case ("Smaller Text"), as Apple's guidelines ask.

## Library details

- Actions: **Add books** (the import; the menu also has **Add Sample Book**).
- Books are sorted by most recently read, then by title; each shows its **own title** (the file
  name only if it has none).
- When empty: *No books yet. Add an EPUB, or try the sample book.* with both buttons.
- Covers come from the book: `cover` in the book info JSON, its bytes from `rc_book_resource`.
  None: the plain cover.

## Words

Plain, short and friendly. "Book", not "file" or "document". No exclamation marks. Errors say
what happened and what to do: *This book is protected by DRM and can't be opened.*
