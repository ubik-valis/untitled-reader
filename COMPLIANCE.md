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
