# Building, testing and releasing

Everything a developer needs. For what the app does and how to install it, see the [README](../README.md).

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

More detail: [docs/ARCHITECTURE.md](ARCHITECTURE.md).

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
| Sync | 100,000 random runs with crashes and flaky storage; a real Nextcloud | [CI](../.github/workflows/build.yml), [sync.yml](../.github/workflows/sync.yml) |
| Installers | Each package installed on clean systems (Windows x64 and Arm, macOS, Ubuntu, Debian, Fedora, openSUSE), started and removed | [install-test.yml](../.github/workflows/install-test.yml), before every release |
| Apps on screen | Windows and Linux apps clicked through, with screenshots; Windows also installs and syncs | [Smoke test](../.github/workflows/smoke.yml), by hand |
| All | Builds every app on every push | [CI](../.github/workflows/ci.yml) |

To try sync on one computer, start the small test server and point the app at it:

```bash
python3 scripts/webdav-test-server.py /tmp/dav 8080 me some-password
```

Then use `http://127.0.0.1:8080/Reader/` as the server address (plain `http` is only accepted for
this computer).

### Releases

In the **Actions** tab, start **Release** and type the version (or push a tag such as `v0.2.0`).
[The release workflow](../.github/workflows/release.yml) builds every platform, installs each package
on clean systems and starts it, and only if all of that works tags the commit and publishes the
files with checksums and generated release notes as the latest release. Tick **Practice run** to test
everything without publishing.
