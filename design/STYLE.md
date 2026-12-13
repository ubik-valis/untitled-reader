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

## Themes

| Theme | Page | Text | Status line | Links | Accent | Bars |
|---|---|---|---|---|---|---|
| Paper | `#ffffff` | `#1a1a1a` | `#5c5c5c` | `#1d4f91` | `#b0532b` | `#f2f2f2` |
| Sepia | `#f4ecd8` | `#3b2f22` | `#66543f` | `#6b3d12` | `#9a4722` | `#ebe0c6` |
| Night | `#000000` | `#c8c8c8` | `#9e9e9e` | `#8fb3e8` | `#e18154` | `#1c1c1e` |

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
│  ‹   A−   [ Paper | Sepia | Night ]   A+  › │  bottom bar  (shown with the top bar)
│ Chapter 12             Page 4 of 54 · 27% │  status line (always)
└──────────────────────────────────────────┘
```

- **Page turns:** tap or click the right third to go forward, the left third to go back
  (mirrored for right-to-left books), swipe, or use the arrow and Page keys.
- **Middle tap** shows or hides both bars together. Bars use the theme's *Bars* colour, the
  book title in *Text*, and buttons in *Accent*.
- **Status line:** chapter title on the left, `Page 4 of 54 · 27%` on the right (from the
  core), small type in the *Status line* colour, 24 px from the sides, never covering text.
- **Theme** is a three-way choice (Paper, Sepia, Night), not a cycling button, so the current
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
| Theme | Paper · Sepia · Night | Theme |
| Larger text | A+ | Larger text |
| Next page | › | Next page |

Apple apps may use title case ("Smaller Text"), as Apple's guidelines ask.

## Library

- Title **Library**. Actions: **Import EPUB…** and **Add Sample Book**.
- One row per book with the book's **own title** (the file name only if the book has none),
  sorted by title.
- When empty: *No books yet. Import an EPUB, or add the sample book.*
- The library follows the system's light or dark mode; the accent colour is the Paper
  accent in light mode and the Night accent in dark mode.

## Words

Plain, short and friendly. "Book", not "file" or "document". No exclamation marks. Errors say
what happened and what to do: *This book is protected by DRM and can't be opened.*
