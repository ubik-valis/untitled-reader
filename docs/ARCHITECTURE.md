# Architecture

The goal: one reader that feels native on every system and uses as little battery, memory
and disk space as possible. So each platform gets a small native app, and everything that
should behave the same everywhere lives in one shared core.

```mermaid
flowchart TB
  subgraph Apps["Native apps (one per platform)"]
    A["iOS, iPadOS, macOS<br/>SwiftUI + WKWebView"]
    B["Android<br/>Android views + WebView"]
    C["Windows<br/>WinUI 3 + WebView2"]
    D["Linux<br/>GTK 4 + WebKitGTK"]
  end
  subgraph Shared["Shared by every app"]
    J["Page script and styles<br/>reader-js/"]
    K["Core (Rust)<br/>core/"]
  end
  A -- "C interface" --> K
  B -- "JNI" --> K
  C -- "P/Invoke (C interface)" --> K
  D -- "Rust" --> K
  K -- "serves chapters + page script<br/>to the system web view" --> J
```

## The core (`core/`)

Written in Rust, with no runtime and no garbage collector.

- **Opens EPUB files without unpacking them.** On opening, only the zip directory and the package
  files are read. Each chapter is read from the archive when the web view asks for it.
- **Answers the web view's requests.** Each app routes the web view's requests for the book's
  own origin (`readerbook://book` on Apple and Linux, `https://book.local` on Android and Windows)
  to `resource(path)`. Only files listed in the book's package are served.
- **Prepares chapters.** It removes the book's scripts, adds a content security policy, and adds
  the reader's style sheet, settings and page script.
- **Keeps the settings** (text size, theme, margins…) and turns them into CSS variables.
  Each settings change bumps a version number in the chapter's link to the settings, so a web
  view never shows stale settings from its cache.
- **Refuses dangerous or protected files**: size limits, XML limits, paths outside the book, DRM.

Interfaces: a C interface (`core/include/reader_core.h`) for Swift, C# and anything else, and
JNI entry points for Android (feature `jni`). The Linux app uses the Rust API directly.

## The page script (`reader-js/`)

One script and one style sheet, used unchanged by all four web views.

- **Pages are CSS columns** exactly one screen wide. Turning a page moves the view by one
  screen: the browser engine does the layout, so there is no measuring of text in script.
- **Taps, swipes and keys** turn pages; a tap in the middle shows the app's controls.
- **Messages to the app** (page reached, end of chapter, link, menu) go through the platform's
  message channel.
- **No timers and no polling**: the script only runs when something happens.

## Apps

Each app is a thin layer: a library list, a reading screen with the system web view, and a few
controls (contents, text size, theme). They store settings and reading positions on the
device only.

| | Apple | Android | Windows | Linux |
|---|---|---|---|---|
| UI | SwiftUI | Android views (no AndroidX) | WinUI 3 | GTK 4 |
| Web view | WKWebView | Android WebView | WebView2 | WebKitGTK 6 |
| Core | static library (xcframework) | `libreader_core.so` | `reader_core.dll` | Rust crate |
| Settings stored in | UserDefaults | SharedPreferences | file in `%LOCALAPPDATA%` | file in `~/.local/share` |

## Measured so far

On an Apple silicon Mac, with the 300,000-word sample book (release build):

| | |
|---|---|
| Opening the book in the core | 0.18 ms |
| First chapter, prepared, with the page script | 0.13 ms |
| Peak memory of the core benchmark | 6.5 MB |
| Tap on the book to first page on screen (iPhone simulator, debug build, includes starting the web view) | about 0.9 s |

## What comes next

Sync through the reader's own cloud storage (no server of ours), highlights and notes, a real
library with covers, and store releases with signing.

**Sync plan (decided 2026-12-13):** the first version syncs through **any folder the user's
own cloud already keeps in sync** (iCloud Drive, OneDrive, Dropbox or Nextcloud desktop
folders, Syncthing), **iCloud Drive** on Apple devices, and **WebDAV** (Nextcloud and other
servers) on every platform. Each device writes only its own append-only files, so no cloud
ever has to resolve a conflict. Built-in logins for Dropbox, OneDrive or Google Drive may
follow later. The core part is in place and tested; see [SYNC.md](SYNC.md).
