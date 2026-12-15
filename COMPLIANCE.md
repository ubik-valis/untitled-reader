# Compliance log

Short notes on decisions that touch privacy, licences, names, money, AI or legal texts.
Newest first. Not legal advice.

## 2026-12-13: Phase 0 (first test builds)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Name and icon | App name "Untitled Reader", repository `untitled-reader`, bundle IDs `com.ubik.untitledreader*` and the icon in `design/` are **placeholders/drafts**. | Trademark (MarkenG), Apple 5.2 | Owner decides the final name and icon after searching DPMAregister, EUIPO and the app stores. The icon is an original drawing, no SF Symbols, not based on any other app. |
| Licence | The project is published under Apache-2.0. | UrhG, permissive licences only | Chosen by the owner. |
| Dependencies | Rust: `zip` (MIT), `roxmltree` (MIT/Apache-2.0), `jni-sys` (MIT/Apache-2.0), gtk-rs crates (MIT). .NET: Windows App SDK and WebView2 (MIT). Test tools: xunit (Apache-2.0), Microsoft.NET.Test.Sdk (MIT). | Permissive only; GPL/LGPL needs the owner | `scripts/licences.sh` fails the build on any other Rust licence. UniFFI (MPL-2.0) was **not** used; the core has a hand-written C and JNI interface instead. |
| LGPL libraries | The Linux app links the system's GTK 4 and WebKitGTK (LGPL-2.1+) **dynamically**. Nothing is copied, changed or bundled; users install them from their distribution. | GPL/LGPL check | Dynamic linking against system libraries meets the LGPL without extra duties for our code. **Open for owner confirmation.** |
| Privacy | No accounts, no servers, no analytics, no ads, no third-party SDKs. The apps make no network requests: book pages are served from inside the app, each chapter carries a content security policy (`connect-src 'none'`), and the Android app has no internet permission. Settings and reading positions stay on the device. | DSGVO, TDDDG § 25, Apple 5.1 | Nothing to declare beyond UserDefaults. |
| Privacy manifest | `apple/Shared/PrivacyInfo.xcprivacy`: no tracking, no collected data, UserDefaults with reason `CA92.1`. | Apple privacy manifest | Done. |
| Android backup | Backup and device transfer are switched off for now. | Data minimisation | Revisit when sync arrives. |
| DRM | Protected books (Adobe ADEPT, Apple FairPlay, Readium LCP, non-font encryption) are refused, never decrypted. | UrhG § 95a | Done in the core; tested. |
| Book content | Book scripts are removed and blocked; links to the web open only after the user confirms. | Security | Done. |
| Export compliance | `ITSAppUsesNonExemptEncryption = NO`: the apps contain no cryptography of their own. | Export rules | Revisit when encrypted sync arrives. |
| Downloads | GitHub pre-releases with **unsigned** test builds for macOS, Windows, Linux and Android (debug-signed APK). No iOS download. | Product liability (ProdHaftG from 09.12.2026), CRA | Marked as test builds; checksums published. Signing comes with the store releases. |
| Impressum and privacy policy | Not part of this repository yet. | § 5 DDG, DSGVO | Needed before any store release; owner to provide. |
| Private code | Nothing from the owner's other, private projects is included. | Owner instruction | Checked with a text search before publishing. |

## 2026-12-13: Installers and shared style

| Area | Change | Rule | Decision |
|---|---|---|---|
| Windows installer | Built with Inno Setup 6 (its own free licence, allows commercial use; only the installer stub ships inside our setup file). Installs for the current user without admin rights; books and settings are kept on uninstall. | Licences, product liability | Build tool only; no code of ours is affected. Unsigned until code signing exists. |
| macOS installer | `.pkg` built with Apple's `pkgbuild` / `productbuild`; shows the Apache-2.0 licence, installs into Applications. | Apple tools | Unsigned and not notarised until a Developer ID exists. |
| Linux packages | `.deb` and `.rpm`. The `.deb` adds one AppArmor rule (`/etc/apparmor.d/untitled-reader`) that lets only this program start WebKitGTK's sandbox on Ubuntu 24.04+; the archive has `allow-sandbox.sh` for the same. | Security | Narrow rule for one path instead of switching the sandbox off. Users are told what it does and how to undo it. |
| Style | Colours, theme names and the status line now come from the core (`design/STYLE.md`); all text colours meet WCAG AA (body text 7:1), checked by a test. | Accessibility (BFSG spirit) | Done. |

## 2026-12-13: Sync core and WebDAV (not yet used by the apps)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Data sent | Code to sync reading positions and settings through the user's own storage (a synced folder, the app's iCloud Drive folder, or the user's own WebDAV server). No server of ours, no third party chosen by us. **The apps don't use it yet.** | DSGVO, TDDDG § 25, Apple 5.1.1 | Owner decided the design (folder, iCloud Drive, WebDAV first). Before the apps switch it on: update the privacy policy (what is synced, where it goes, that the user picks the storage, that deleted values may stay in files other devices haven't tidied yet), and the App Store privacy labels if needed. |
| Encryption | WebDAV only over HTTPS, done by the operating system's own TLS; the core has no cryptography. Optional end-to-end encryption comes later. | Export compliance, CLAUDE.md crypto rule | `ITSAppUsesNonExemptEncryption = NO` stays true for now. Revisit when end-to-end encryption ships. |
| Passwords | WebDAV passwords must be kept in the system keychain, never in the replica file or logs. | Security | To do when the apps are connected. |
| Test server | CI starts a throw-away Nextcloud container with a random password per run. Nextcloud is only used for testing, not shipped. | Licences (AGPL server, not distributed) | Fine. |

## 2026-12-13: Android app connects sync (WebDAV)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Permission | The Android app now asks for `INTERNET`, used only for WebDAV sync to a server the user enters. Sync is off by default. Book pages still load nothing from the web: the app answers every web view request itself (anything not from the book gets 404), navigation away is blocked, and each chapter keeps its content security policy. Cleartext traffic is off (`usesCleartextTraffic="false"`). | DSGVO, TDDDG § 25, data minimisation | Needed for WebDAV. The Phase 0 note "no internet permission" no longer holds for Android. Privacy policy and the Play data safety form must say what is synced and that it goes only to the user's own server, before release. |
| Dependency | OkHttp 4.12.0 (Apache-2.0), with Okio (Apache-2.0), for the WebDAV requests: `HttpURLConnection` can't send `PROPFIND` or `MKCOL`. No cookies, no redirects, 30-second timeouts, `User-Agent: UntitledReader/<version>` and nothing personal. TLS is Android's own. | Permissive licences only, CRA (dependency list) | Fine; listed in ASSETS.md. |
| Password | The WebDAV password is encrypted with an AES-256-GCM key kept in the Android Keystore (alias `sync-password`, never leaves the Keystore); only the ciphertext and IV are stored, in the app's private settings, which are excluded from backup and device transfer. Never logged: logs exist only in debug builds and hold no addresses, user names or passwords. | Security, CLAUDE.md crypto rule (platform crypto only) | Done. Uses only Android's own Keystore and `javax.crypto`; no cryptography of our own, so export compliance is unchanged. If the key is lost, the app asks for the password again. |
| Device name | A random UUID made once per install and kept in the app's settings; it names this device's folder on the server. Not linked to the person or the hardware. | Data minimisation | Fine. |

## 2026-12-13: Apple apps connect sync (folder or WebDAV)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Data sent | Reading positions (`pos/id:<book identifier>` or `pos/file:<file name>` → chapter and place) and the theme go to a folder the user picks (iCloud Drive or any synced folder) or to the user's own WebDAV server. Sync is off by default. Text size is not synced. | DSGVO, TDDDG § 25, Apple 5.1.1 | Privacy policy must describe this before release. The app's own iCloud container needs a paid team, so the test builds use a user-picked folder instead. |
| Entitlements (Mac) | `network.client` (WebDAV), `files.user-selected.read-write` and `files.bookmarks.app-scope` (keep access to the chosen sync folder across launches). Replaces `files.user-selected.read-only`. | Apple sandbox, data minimisation | Needed for sync only. |
| Password | WebDAV password kept in the Keychain only (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`, not synced to iCloud Keychain), never in settings, the sync state file or logs. | Security | Done. |
| HTTP | URLSession, ephemeral: no cookies, no cache, no redirects, 30-second timeouts, `User-Agent: UntitledReader/<version>`. TLS is the system's own. | CLAUDE.md crypto rule, export compliance | Unchanged: no own cryptography. |
| Privacy manifest | Added File Timestamp reason `C617.1` (the library reads the dates of book files in the app's own folder to know when a title must be read again; this was already the case before sync). | Apple Required Reason APIs | Done. |
| Device name | A random UUID per install, in the app's settings. | Data minimisation | Fine. |
| Test server | `scripts/webdav-test-server.py`, a small local WebDAV server (Python standard library only) for trying sync on one computer. Listens on 127.0.0.1 only; for testing, not shipped. | — | Fine. |

## 2026-12-13: Windows and Linux apps connect sync (folder or WebDAV)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Data sent | As on Apple and Android: positions and the theme go to a folder or WebDAV server the user picks. Off by default. | DSGVO, TDDDG § 25 | Privacy policy before release. The Linux package descriptions no longer say "Everything stays on this computer". |
| Password (Windows) | Windows Credential Locker (`PasswordVault`) only. Turning sync off removes it. Never logged. | Security | Done. |
| Password (Linux) | Secret Service via libsecret (crate `libsecret` 0.8, MIT; links the system's LGPL-2.1+ libsecret dynamically, like GTK). Without a Secret Service the password stays in memory until the app closes, and the dialog says so. Turning sync off removes it. | Security, licences | Done; `.deb` depends on `libsecret-1-0`, `.rpm` on `libsecret`. |
| HTTP | Windows: `HttpClient`, no cookies, no redirects. Linux: libsoup 3 (already part of WebKitGTK), no cookies, no saved sign-ins, redirects only on the same host. TLS is the system's own. 30-second timeouts. | Export compliance | No own cryptography. |
| Device name | A random UUID per install, in the app's state file. | Data minimisation | Fine. |

## 2026-12-14: Release pipeline and installer checks

| Area | Change | Rule | Decision |
|---|---|---|---|
| Releases | Releases are published only after every package was installed on clean systems and started (`install-test.yml`). Manual "Release" in the Actions tab; practice runs publish nothing. | ProdHaftG (tested software), CRA | Done. Builds stay unsigned test builds; signing and store accounts are owner decisions (plan §14). |
| Windows setup | If WebView2 is missing, setup says so and, only if the user clicks Yes, opens Microsoft's WebView2 web page in the browser. Setup downloads and bundles nothing from Microsoft. | No third-party requests without the user's action; Microsoft redistribution terms not needed | Done. Bundling Microsoft's bootstrapper would need the owner to accept Microsoft's terms (plan §14 #3). |
| CI test server | Windows CI and the smoke test start `scripts/webdav-test-server.py` on 127.0.0.1 with throw-away credentials written in the workflow; they protect nothing. | No secrets in git | Fine: not secrets. |

## 2026-12-14: Reading time, goals and rhythm (core)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Reading time | Seconds read per day, book and hour of day (`time/...`, docs/READING-GOALS.md). Stored like reading positions: on the device and in the user's own sync storage only. No session start/end times (owner decision: daily totals). Can be switched off entirely (records nothing) and deleted on all devices. | DSGVO Art. 5(1)(c), Art. 17 | Privacy policy must describe it, how to turn it off and delete it, and that the storage provider can read it while end-to-end encryption is off. |
| Goals and rhythm | All off by default. Rest days, 2 free pause days a month, holiday pause, one missed week a quarter forgiven, totals never go down, no missed-day messages, nothing sold (owner decision 2026-12-14, incl. optional daily rhythm). | CLAUDE.md §2 healthy design, DSA Art. 25, UWG | Done in the core; tests check the rules and the wording. Names ("rhythm") are placeholder wording; check before shipping (CLAUDE.md §1 naming). |
| Health | Not health data; no HealthKit, Health Connect or mindful minutes. | DSGVO Art. 9, Apple 5.1.3 | Fine. |
| Notifications | None in the core. Apps: off by default, only reminders the user sets, never about missed days. | CLAUDE.md §2 | To do in the apps. |

## 2026-12-14: Finding cloud folders (core `sync::setup`)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Local files read | To suggest a sync folder, the desktop apps read on this computer only: OneDrive environment variables, Dropbox `info.json`, Nextcloud `nextcloud.cfg`, Syncthing `config.xml`, and the folders in `~/Library/CloudStorage`. Files over 1 MB are skipped. Nothing is sent anywhere; only the folder paths are used. | Data minimisation | Fine. |
| Connection test | Writes, reads and deletes one test file in this device's own folder in the place the user chose, before saving. | — | Fine. |

## 2026-12-14: Windows crash log

| Area | Change | Rule | Decision |
|---|---|---|---|
| Crash log | An unhandled error is written to `%LOCALAPPDATA%\UntitledReader\crash.log` (at most 64 KB) on the computer only, so a crash can be found and fixed. It may contain file paths. Nothing is sent; the user can delete it. | DSGVO data minimisation, no telemetry | Fine. Mention in the privacy policy with the other local files. |

## 2026-12-14: Highlights, notes and bookmarks

| Area | Change | Rule | Decision |
|---|---|---|---|
| Notes and highlights | The text a person highlights, their own notes and bookmarks (`ann/...`, docs/ANNOTATIONS.md) are stored like reading positions: on the device, and with sync on in the user's own folder or WebDAV server. Nothing goes anywhere else. Deleted ones are kept 30 days for "Recently deleted", then removed on all devices. | DSGVO Art. 5(1)(c), Art. 17 | Privacy policy must describe it, that notes may contain anything the person writes, and that the storage provider can read them while end-to-end encryption is off. |
| Copying | "Copy as Markdown" puts the book's notes on the clipboard only when the person taps it. | — | Fine. |
| Quotes | Highlights keep up to 2000 characters of the book's text, for the person's own use; exports are personal copies. | UrhG § 53 (private copy) | Fine for personal use; no sharing feature. |
| Linux | The Linux app now keeps its local sync state open with sync off, as the other apps do, so notes work without sync; turning sync on is still needed before anything leaves the computer. | Local-first | Fine. |

## 2026-12-14: Microsoft Store package (MSIX)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Distribution | CI builds MSIX packages for the Microsoft Store (`packaging/windows/build-msix.ps1`). They are unsigned; the Store signs them on submission, which is what lets them past SmartScreen and Smart App Control. | — | Owner creates the Partner Center account, reserves the name (after the trademark check) and submits. |
| Capabilities | Only `runFullTrust` (a normal desktop app, as the setup.exe). No camera, microphone, location, contacts or other access. | Data minimisation | Fine. |
| CI test certificate | The CI signs a copy with a self-signed certificate made during the run, only to test-install it on the runner; it's never stored or shipped. | No secrets in git | Fine. |
| Store listing | Needs a privacy policy URL, age rating answers and listing text. Drafts kept in the owner's planning notes for approval. | CLAUDE.md §1 legal texts, names; § 5 DDG | Waiting for the owner. Other companies' names appear only to say which cloud folders work. |

## 2026-12-14: Code signing policy (SignPath Foundation application)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Code signing | `docs/CODE-SIGNING.md` describes what would be signed, team roles, MFA and the privacy statement SignPath requires. It says we're applying; nothing is signed yet. | Honest metadata (UWG § 5), CLAUDE.md §3 (no secrets in git) | The owner applies; the API token goes only into a GitHub secret set by the owner. Publisher shown would be "SignPath Foundation". |

## 2026-12-14: Download page (GitHub Pages)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Website | `site/index.html` on GitHub Pages picks the download for the visitor's system in the browser (user agent and, in Chromium, the CPU type via `getHighEntropyValues`). Nothing is stored or sent; no cookies, no analytics, no outside fonts or scripts; strict content security policy. GitHub (the host) sees visitors' IP addresses under its own privacy terms. | TDDDG § 25 (no storage access), DSGVO | Fine for a test page. **Owner to decide:** an Impressum (§ 5 DDG) and a privacy note for the page once it's more than a project page, and a page on the future domain. |

## 2026-12-14: Automatic updates (outside app stores)

| Area | Change | Rule | Decision |
|---|---|---|---|
| Network request | The Windows setup version and the Linux .tar.gz version fetch `update.txt` and the new version from GitHub once a day; the Mac version from GitHub (sandboxed, cannot replace itself) only fetches `update.txt` and offers the download. Never in App Store or TestFlight builds (receipt present). GitHub sees the IP address and app version; nothing else is sent (no identifier, no account). | TDDDG § 25, DSGVO Art. 6(1)(a), CLAUDE.md §1 (sends to a third party) | Owner decided 2026-12-14: **off until the person agrees** (asked once on first start; switch in Settings). Privacy policy draft section 5 added for approval. |
| Installing | A download installs only if its SHA-256 matches the list, and the list's Ed25519 signature matches the public key built into the core. It installs when the app closes ("Restart Now" installs at once). Owner decided: install on next start with a notice. | Security (CRA: secure updates), UWG (transparency) | Fine. Store builds (Microsoft Store, App Store) never update themselves (Apple 2.5.2). |
| Cryptography | Signature check with `ed25519-dalek` and `sha2` (BSD-3/MIT/Apache, vetted). Used only to authenticate updates, not to encrypt data. | Export compliance, CLAUDE.md crypto rule | Owner approved a vetted library. Authentication only, so the apps stay exempt (`ITSAppUsesNonExemptEncryption = NO`); revisit with end-to-end encryption. |
| Signing key | Made by the owner with `scripts/make-update-key.sh`: the private key goes only into the GitHub secret `UPDATE_SIGNING_KEY` and the owner's Keychain; the public key into `core/src/update_key.txt`. Without it, releases offer no update and the apps never check. | No secrets in git | Waiting for the owner to run the script. |

## 2026-12-14: Time left and keeping the screen on

| Area | Change | Rule | Decision |
|---|---|---|---|
| Data on the device | The status line learns a reading speed (words per minute and a count of page turns, e.g. `231.5|12`) from the time between forward page turns, to say "12 min left in chapter". Stored only in the app's own settings on this device; not synced, not sent, no per-book or per-time log. | DSGVO (data minimisation), CLAUDE.md §2 (no dark patterns) | Fine: a single number, needed for the feature. No goals, streaks or nudges on the line. **Owner to decide:** whether the privacy policy lists it next to reading positions (it never leaves the device). |
| Screen | iPhone/iPad and Android keep the screen on for 10 minutes after each page turn while a book is open, then the usual auto-lock applies; closing the book or leaving the app stops it at once. | CLAUDE.md §2 (healthy design, battery) | Fine. Desktop apps leave the system's display sleep alone. |

## 2026-12-14: Device list in sync settings

| Area | Change | Rule | Decision |
|---|---|---|---|
| Synced data | Each device writes its kind ("iPhone", "Mac", "Windows PC", "Linux PC", "Android phone") to the person's own sync place (their folder or WebDAV server), so the others can list "Mac · active 2 h ago". Never the device's own name (which often holds a person's name), no model or serial number. The time shown is that of the newest synced change, already in the sync files. | DSGVO (data minimisation), CLAUDE.md §1 (sends data) | Fine: stays in the place the person chose for sync, as the positions do; nothing goes to us or third parties. **Owner to decide:** whether the privacy policy's sync section mentions it. |

## 2026-12-15: Look up words, read aloud, saving notes as files

| Area | Change | Rule | Decision |
|---|---|---|---|
| Dictionaries | Look Up uses the system dictionary on Apple. On Windows, Linux and Android the person adds StarDict dictionaries they have; the app copies them into its own folder and reads them on the device. Nothing is bundled and no lookup leaves the device. Entries are shown as plain text only (no markup runs). | UrhG (no third-party content shipped), CLAUDE.md §1 (third-party content, sends data) | Fine: the person supplies the dictionary and is responsible for its licence, as with books. Bundling one stays an **owner decision** (licence, e.g. Wiktionary CC BY-SA). |
| Android hand-off | "Look Up in Another App…" sends the selected words to an app the person picks (`ACTION_PROCESS_TEXT` chooser); the manifest declares that query (package visibility). | DSGVO (data minimisation), CLAUDE.md §1 | Fine: only on the person's tap, only the selected words, to the app they pick. |
| Export | Notes and highlights can be saved as Markdown, CSV or JSON where the person picks. CSV cells that start like a formula get a `'` so spreadsheets never run them. | CLAUDE.md §3 (security) | Fine: a local file the person asked for. |
| Licences | `flate2` (MIT/Apache-2.0) is now used directly; it was already in the build through `zip`. | CLAUDE.md §5 (licences) | Fine. |
| Read aloud | Reads the book's own text with a **system voice** on the device (Apple AVSpeech, Windows SpeechSynthesis, Android TextToSpeech, Linux Speech Dispatcher via its `spd-say` program). No cloud service, no voice model of ours; the controls say "System voice". Stops when the app leaves the screen. | CLAUDE.md §1 (AI: "generates voice"), EU AI Act Art. 50, §5 (LGPL) | **Owner decided (2026-12-15):** system voices only; Linux runs `spd-say` (separate program, nothing LGPL linked); Android reads only while the screen is on (no foreground-service permission). The voice reads the book as written: no generated content, so no AI-content label beyond "System voice". |
