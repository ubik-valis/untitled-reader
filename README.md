<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/rendered/icon-dark-512.png">
  <img src="design/rendered/icon-light-512.png" alt="App icon: two pages side by side" width="128" height="128">
</picture>

# Untitled Reader

**A fast, light and private EPUB reader for iPhone, iPad, Mac, Android, Windows and Linux.**

[![CI](https://github.com/ubik-valis/untitled-reader/actions/workflows/ci.yml/badge.svg)](https://github.com/ubik-valis/untitled-reader/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ubik-valis/untitled-reader?include_prereleases&label=test%20build)](https://github.com/ubik-valis/untitled-reader/releases)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

[Download](#download) · [Features](#features) · [How it works](#how-it-works) · [Build it yourself](#build-it-yourself) · [Contributing](#contributing)

</div>

> [!IMPORTANT]
> **Early test builds.** This is phase 0: the apps open EPUB books, turn pages, change text size
> and theme, and remember your place. Sync, highlights and a real library come later.
> "Untitled Reader" is a working title.

<p align="center">
  <img src="docs/screenshots/iphone-sepia.png" alt="A chapter in the sepia theme on iPhone" width="260">
  &nbsp;&nbsp;
  <img src="docs/screenshots/iphone-night-controls.png" alt="The night theme with the reading controls shown" width="260">
</p>

## Features

- **Native on every system.** SwiftUI on Apple devices, Android views on Android, WinUI 3 on
  Windows and GTK 4 on Linux. No cross-platform UI toolkit, no bundled browser.
- **Fast and light.** A small shared core written in Rust opens a 300,000-word book in about
  0.2 ms and reads chapters straight from the file, so the app never unpacks the book. Pages are laid
  out by the system's own web engine. No timers run in the background.
- **Private by design.** No account, no server of ours, no analytics, no ads. Your books stay on
  your device. Sync is off until you turn it on, and then goes only through storage you choose.
- **Sync your way.** Reading positions and the theme sync through a folder your cloud app already
  keeps in sync (iCloud Drive, OneDrive, Dropbox, Nextcloud, Syncthing) or your own WebDAV server.
  Works on every platform, with no account and no server of ours. See [docs/SYNC.md](docs/SYNC.md).
- **Comfortable reading.** Real pages with justified, hyphenated text. Paper, sepia and night
  themes. Adjustable text size, a table of contents, and the reader picks up where you left off.
- **Safe with any book.** Scripts inside books are removed and blocked, links to websites ask
  first, and broken or oversized files are refused cleanly. DRM-protected books are not supported.
- **Accessible.** Adjustable text size, screen-reader labels, keyboard page turns, and colours
  with enough contrast.

## Download

Get the latest test build from the **[Releases page](https://github.com/ubik-valis/untitled-reader/releases)**.

| Platform | Installer | Also available | Requires |
|---|---|---|---|
| **macOS** (Apple silicon and Intel) | `UntitledReader-…-macOS.pkg` | `…-macOS-universal.zip` | macOS 26 |
| **Windows** (x64) | `UntitledReader-…-windows-x64-setup.exe` | `…-windows-x64.zip` | Windows 10 1809 or later, with WebView2 (included in Windows 11) |
| **Windows** (Arm) | `UntitledReader-…-windows-arm64-setup.exe` | `…-windows-arm64.zip` | Windows 11 on Arm |
| **Debian, Ubuntu** (x86_64, aarch64) | `UntitledReader-…-linux-….deb` | `…-linux-….tar.gz` | Debian 13 or Ubuntu 24.04 and later |
| **Fedora, openSUSE** (x86_64, aarch64) | `UntitledReader-…-linux-….rpm` | `…-linux-….tar.gz` | Fedora 40 or later |
| **Android** | `UntitledReader-…-android-test.apk` | | Android 10 or later |
| **iPhone, iPad** | Not available as a download | | Apple allows these only through TestFlight or the App Store |

Each installer shows its progress: the Windows setup and the macOS Installer have a progress
bar, and the Linux packages install through your software app (or `sudo apt install ./….deb`,
`sudo dnf install ./….rpm`). The test builds are **not signed** yet, so your system warns you
before the first launch:

<details>
<summary><b>macOS</b>: "cannot be opened because the developer cannot be verified"</summary>

Open the `.pkg`. When macOS refuses, go to **System Settings → Privacy & Security** and click
**Open Anyway**, then follow the installer. Open the app once the same way. (Or unzip the
`.zip` and move **UntitledReader** to Applications.)
</details>

<details>
<summary><b>Windows</b>: "Windows protected your PC"</summary>

Run the `setup.exe` and click **More info → Run anyway**. It installs for your user only, adds
a Start menu entry and can be removed in **Settings → Apps**. On Windows 10 without WebView2,
setup says so at the end and offers to open Microsoft's WebView2 page. Your books stay in
`%LOCALAPPDATA%\UntitledReader`. (Or unzip the `.zip` and run `UntitledReader.exe`.)
</details>

<details>
<summary><b>Linux</b></summary>

Install the `.deb` or `.rpm`; it pulls in GTK 4 and WebKitGTK 6.0. On Ubuntu the `.deb` also
adds a small AppArmor rule so the page engine can keep each book in its sandbox. With the
`.tar.gz`, follow `INSTALL.md` in the archive.
</details>

<details>
<summary><b>Android</b></summary>

Open the APK on your phone and allow your browser or file app to install apps when Android asks.
Each test build is signed with a temporary key, so uninstall the old build before installing a
new one.
</details>

Every release lists SHA-256 checksums in `SHA256SUMS.txt`, so you can check your download:

```bash
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

## How it works

```mermaid
flowchart LR
  subgraph App["Native app"]
    UI["Library and controls"]
    WV["System web view"]
  end
  Core["Rust core<br/>opens the book,<br/>prepares each chapter"]
  JS["Shared page script<br/>CSS columns = pages"]
  File[("EPUB file")]
  UI --> Core
  WV -- "asks for a chapter" --> Core
  Core -- "reads only what is needed" --> File
  Core -- "chapter + page script" --> WV
  WV --- JS
  JS -- "page turned, end of chapter, link" --> UI
```

1. The **core** opens the EPUB without unpacking it and answers every request from the web view
   with the matching file from inside the book. Nothing else can load.
2. Before a chapter goes out, the core removes the book's scripts, adds a strict content security
   policy, and adds the reader's style sheet and page script.
3. The **page script** lays the chapter out in columns exactly one screen wide. Turning a page
   moves the view by one screen.
4. The **app** shows the controls and remembers your place.

More detail: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Build it yourself

<details>
<summary><b>Project layout</b></summary>

```text
core/        Rust core: EPUB reading, chapter preparation, settings, C and JNI interfaces
reader-js/   Page script and styles shared by all web views
apple/       SwiftUI app for iOS, iPadOS and macOS (XcodeGen project)
android/     Android app (Gradle)
windows/     WinUI 3 app and its tests (.NET)
linux/       GTK 4 app (Rust)
design/      App icon source (Icon Composer), renders and the style guide (STYLE.md)
packaging/   Installers: Windows (Inno Setup), macOS (.pkg), Linux (.deb, .rpm)
samples/     Made-up test book
scripts/     Build, icon and licence-check scripts
```
</details>

You need [Rust](https://rustup.rs) (stable) for every platform.

**Core**

```bash
cargo test --manifest-path core/Cargo.toml
```

**iPhone, iPad and Mac** (Xcode 26 or later, [XcodeGen](https://github.com/yonaskolb/XcodeGen))

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin x86_64-apple-darwin
```

```bash
scripts/build-apple-core.sh && cd apple && xcodegen && open UntitledReader.xcodeproj
```

**Android** (Android SDK 36, NDK, JDK 17, Gradle 8.14)

```bash
rustup target add aarch64-linux-android x86_64-linux-android
```

```bash
scripts/build-android-core.sh && gradle -p android assembleDebug
```

**Windows** (.NET 10 SDK, PowerShell)

```powershell
rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc
./scripts/build-windows-core.ps1
dotnet test windows/Reader.Tests/Reader.Tests.csproj
dotnet run --project windows/Reader/Reader.csproj -p:Platform=x64
```

**Linux** (GTK 4 and WebKitGTK 6.0 development packages)

```bash
sudo apt install libgtk-4-dev libwebkitgtk-6.0-dev
```

```bash
cargo run --manifest-path linux/Cargo.toml
```

### Tests

| Part | Tests | Run with |
|---|---|---|
| Core | Book reading, chapter preparation, settings, DRM refusal, broken and hostile files | `cargo test` in `core/` |
| Apple | Swift binding against the real core | `xcodebuild test -scheme ReaderMac` |
| Windows | C# binding against the real core, sync through a real WebDAV server | `dotnet test` |
| Linux | App state and message handling | `cargo test` in `linux/` |
| Sync | 100,000 random runs with crashes and flaky storage; a real Nextcloud | [CI](.github/workflows/build.yml), [sync.yml](.github/workflows/sync.yml) |
| Installers | Each package installed on clean systems (Windows x64 and Arm, macOS, Ubuntu, Debian, Fedora, openSUSE), started and removed | [install-test.yml](.github/workflows/install-test.yml), before every release |
| Apps on screen | Windows and Linux apps clicked through, with screenshots; Windows also installs and syncs | [Smoke test](.github/workflows/smoke.yml), by hand |
| All | Builds every app on every push | [CI](.github/workflows/ci.yml) |

To try sync on one computer, start the small test server and point the app at it:

```bash
python3 scripts/webdav-test-server.py /tmp/dav 8080 me some-password
```

Then use `http://127.0.0.1:8080/Reader/` as the server address (plain `http` is only accepted for
this computer).

### Releases

In the **Actions** tab, start **Release** and type the version (or push a tag such as `v0.2.0`).
[The release workflow](.github/workflows/release.yml) builds every platform, installs each package
on clean systems and starts it, and only if all of that works tags the commit and publishes the
files with checksums and generated release notes as a pre-release. Tick **Practice run** to test
everything without publishing.

## Contributing

Issues and pull requests are welcome. Please keep to these principles:

- **Native and light.** No cross-platform UI toolkits, no background timers, nothing that wakes
  the device for no reason.
- **Private.** No network access, analytics or third-party SDKs.
- **Permissive licences only** (MIT, Apache-2.0, BSD and similar). `scripts/licences.sh` checks
  the Rust dependencies.
- **Tested.** Add a test for the behaviour you change, and keep CI green.

Report security problems privately as described in [SECURITY.md](SECURITY.md).

## License

[Apache License 2.0](LICENSE). Third-party parts and their licences are listed in
[ASSETS.md](ASSETS.md); compliance notes are in [COMPLIANCE.md](COMPLIANCE.md).
