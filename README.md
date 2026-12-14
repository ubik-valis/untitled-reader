<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/rendered/icon-dark-512.png">
  <img src="design/rendered/icon-light-512.png" alt="App icon: two pages side by side" width="128" height="128">
</picture>

# 📖 Untitled Reader

**A fast, light and private e-book reader for iPhone, iPad, Mac, Android, Windows and Linux.**

[![CI](https://github.com/ubik-valis/untitled-reader/actions/workflows/ci.yml/badge.svg)](https://github.com/ubik-valis/untitled-reader/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/ubik-valis/untitled-reader?label=download)](https://github.com/ubik-valis/untitled-reader/releases/latest)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

### [⬇️ Download the latest version](https://github.com/ubik-valis/untitled-reader/releases/latest)

</div>

<p align="center">
  <img src="docs/screenshots/iphone-sepia.png" alt="A chapter in the sepia theme on iPhone" width="260">
  &nbsp;&nbsp;
  <img src="docs/screenshots/iphone-night-controls.png" alt="The night theme with the reading controls shown" width="260">
</p>

> [!NOTE]
> 🧪 **Early test version.** Things may change or break. "Untitled Reader" is a working title.

## ✨ What it does

- 📚 **Reads EPUB books** with real pages, justified text and a table of contents.
- 🖍️ **Highlights, notes and bookmarks.** Select text, pick one of six colours, add a note. All
  your notes in one list, ready to copy as Markdown.
- 🎨 **Looks you like.** Paper, sepia, night and Nordic page themes, adjustable text size.
- 🔄 **Syncs between your devices** (optional) through a cloud folder you already use: iCloud
  Drive, OneDrive, Dropbox, Nextcloud, Syncthing, or your own WebDAV server.
- 🔒 **Private.** No account, no ads, no tracking. Your books stay on your device.
- ⚡ **Fast and light on battery.** Opens big books instantly and does nothing in the background.
- 💻 **Feels at home everywhere.** A real native app on each system, not a website in a box.
- ♿ **Accessible.** Screen readers, keyboard page turns, large text and good contrast.

## ⬇️ Install

Click the download for your device. The links always get the newest version
([all files and release notes](https://github.com/ubik-valis/untitled-reader/releases/latest)).

| | Your device | Download |
|---|---|---|
| 🪟 | **Windows** (most PCs) | [⬇️ Windows installer](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-windows-x64-setup.exe) |
| 🪟 | **Windows on Arm** (e.g. Snapdragon laptops) | [⬇️ Windows on Arm installer](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-windows-arm64-setup.exe) |
| 🍎 | **Mac** (Apple silicon and Intel) | [⬇️ Mac installer](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-macOS.pkg) |
| 🐧 | **Ubuntu, Debian** | [⬇️ .deb for x86_64](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-linux-x86_64.deb) · [⬇️ .deb for Arm](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-linux-aarch64.deb) |
| 🐧 | **Fedora, openSUSE** | [⬇️ .rpm for x86_64](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-linux-x86_64.rpm) · [⬇️ .rpm for Arm](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-linux-aarch64.rpm) |
| 🤖 | **Android** | [⬇️ Android app (APK)](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-android-test.apk) |
| 📱 | **iPhone, iPad** | Not yet: Apple only allows TestFlight or the App Store |

⚠️ The test versions aren't signed yet, so your system warns you the first time. That's expected:

- 🪟 **Windows** says "Windows protected your PC": click **More info → Run anyway**.
- 🍎 **Mac** says it can't verify the developer: open **System Settings → Privacy & Security**
  and click **Open Anyway**.
- 🤖 **Android** asks whether your browser may install apps: allow it. Uninstall the old test
  version before installing a new one.
- 🐧 **Linux**: open the file in your software app, or run `sudo apt install ./….deb` /
  `sudo dnf install ./….rpm`.

<details>
<summary>More details (requirements, zip files, checksums)</summary>

- **Windows:** Windows 10 (1809) or later. Windows 11 already has everything needed; on Windows 10
  without WebView2 the installer says so and links to Microsoft's download. Installs for your user
  only; remove it in **Settings → Apps**. There's also a [zip for x64](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-windows-x64.zip) and one [for Arm](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-windows-arm64.zip) if you'd rather not install.
- **Mac:** macOS 26 or later, Apple silicon or Intel. There's also a [zip](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-macOS-universal.zip).
- **Linux:** needs GTK 4 and WebKitGTK 6.0 (the packages install them). Debian 13, Ubuntu 24.04,
  Fedora 40 or later. Or use the [x86_64](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-linux-x86_64.tar.gz) or [Arm](https://github.com/ubik-valis/untitled-reader/releases/latest/download/UntitledReader-linux-aarch64.tar.gz) `.tar.gz` with its `INSTALL.md`.
- **Android:** Android 10 or later.
- **Checksums:** every release has [`SHA256SUMS.txt`](https://github.com/ubik-valis/untitled-reader/releases/latest/download/SHA256SUMS.txt). Check with
  `shasum -a 256 -c SHA256SUMS.txt --ignore-missing`.
</details>

## 🚀 First steps

1. Open the app and add a book, or choose **More → Add Sample Book** to try it out.
2. Click or tap the right side of the page to go forward, the left side to go back. Arrow keys
   work too.
3. Tap the middle for the controls: theme, text size, contents, bookmark and notes.
4. Select some text to highlight it or add a note.
5. Want your place on all your devices? Open **Sync** and pick your cloud folder
   ([how sync works](docs/SYNC.md)).

📚 Need free books? [Standard Ebooks](https://standardebooks.org) and
[Project Gutenberg](https://www.gutenberg.org) have thousands.

## 🛠️ For developers

A shared **Rust** core plus a native app per system: **SwiftUI** (Apple), **Android views**,
**WinUI 3** (Windows) and **GTK 4** (Linux). Pages are drawn by the system's own web engine.

- 🧱 [How it works, building and testing](docs/BUILDING.md)
- 🏛️ [Architecture](docs/ARCHITECTURE.md)
- 🔄 [Sync design](docs/SYNC.md) · 🖍️ [Highlights and notes](docs/ANNOTATIONS.md)

## 🤝 Contributing

Issues and pull requests are welcome! Please keep it:

- 🪶 **Native and light:** no cross-platform UI toolkits, nothing running in the background.
- 🔒 **Private:** no analytics, ads or tracking SDKs.
- 📜 **Permissively licensed:** MIT, Apache-2.0, BSD and similar only.
- ✅ **Tested:** add a test for what you change, and keep CI green.

🔏 How Windows builds get signed: [code signing policy](docs/CODE-SIGNING.md).

🛡️ Found a security problem? Please report it privately as described in [SECURITY.md](SECURITY.md).

## 📄 License

[Apache License 2.0](LICENSE). Third-party parts are listed in [ASSETS.md](ASSETS.md); compliance
notes are in [COMPLIANCE.md](COMPLIANCE.md).
