# Library: series and authors

Every app sorts the library four ways: **Recently Read** (the default), **Title**, **Author** and
**Series**. The rules live in the core (`core/src/series.rs`), so every platform sorts the same way.

## Series

A book's series and its number come from the book itself:

| Where | What |
|---|---|
| EPUB 3 | `<meta property="belongs-to-collection">` with `collection-type` `series` and `group-position` |
| Calibre | `<meta name="calibre:series">` and `calibre:series_index` |

A collection marked `series` wins over one with no type. A `set` (a box set, an anthology) is not a
series, so Calibre's field is used then. Numbers may have fractions ("2.5" for a novella).

Each book in a series shows a line under its title, for example "Discworld · 3".

**Series** order keeps each series together and sorts by series name (leading "The", "A" and
"An" ignored), then by number, then by title. Books without a series come last, by title.

## One series under several names

The same series often comes under several names, for example "Discworld", "The Discworld Series"
and "discworld #8". Before comparing names, the core:

- ignores letter case, accents and punctuation;
- ignores a leading article;
- ignores trailing words like "Series", "Saga", "Trilogy", "Mysteries" or "Reihe";
- ignores a trailing number ("#8", "Book 12", "Vol. 2").

When names match after that, **Series** order shows one suggestion at a time: "These may be one
series" with the spellings, and two buttons.

- **Combine as "Discworld"** shows every spelling under the name most books use.
- **Keep Apart** stops asking about that series.

Nothing is ever combined without asking, and the books themselves never change. The answers are
kept on the device:

| App | Where |
|---|---|
| Mac, iPhone, iPad | UserDefaults `seriesChoices` |
| Windows | `SeriesChoices` in the state file |
| Linux | `series_choices` in the state file |
| Android | the `reader` preferences, `seriesChoices` |

They are not synced yet.

## Authors

**Author** order sorts by the first author's family name, so "Terry Pratchett" and
"Pratchett, Terry" sort together under P. Accents don't change the order. Books without an author
come last. A trailing "Jr." or "III" stays after the family name ("King Martin Luther Jr").

## Books without a cover

Books without a cover show a plain cover: the title in serif on one of six muted colours. The
colour is picked from the title, so it is the same on every device (design/STYLE.md). Nothing is
looked up online.
