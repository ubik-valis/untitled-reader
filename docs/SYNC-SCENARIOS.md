# Sync: use-case scenarios

What "install it and it just works" means for sync, one person and one situation at a time.
Each scenario names the end-to-end test that checks it (`core/tests/cloud_providers.rs` unless
another file is named). The research behind it: which providers can be reached on which system,
and their quirks, is summarised in `docs/SYNC.md` § Providers.

Sync never needs an account with us and never uses a server of ours. Reading positions and the
theme travel as small files through storage the person already has. Books are not copied.

## What the app does by itself

| On | Without any setup | With one choice |
|---|---|---|
| iPhone, iPad, Mac | Syncs through iCloud Drive (the app's own iCloud folder) if iCloud Drive is on. Needs the app's iCloud container, which needs the paid Apple Developer Program (owner decision ⚑); until then: pick a folder in iCloud Drive once | WebDAV for anything else (Nextcloud, MagentaCLOUD, HiDrive, …) |
| Windows | Finds OneDrive, Dropbox, iCloud for Windows, Google Drive, Nextcloud, pCloud and Syncthing folders and offers them: "Sync with OneDrive?" | Another folder, or WebDAV |
| Linux | Finds Dropbox, Nextcloud, pCloud and Syncthing folders and offers them | Another folder, or WebDAV |
| Mac (other clouds) | Finds OneDrive, Dropbox, Google Drive, Box and pCloud in the Finder sidebar's cloud folders and preselects them in the folder picker (one click to allow) | |
| Android | Nothing to find (Android apps can't see other apps' folders) | WebDAV, or a folder through the system picker (works with Nextcloud and Syncthing) |

Choosing a provider from the list fills in the WebDAV address; the person types only their user
name and an app password. Before saving, the app tests the connection and says in plain words
what is wrong if it doesn't work.

## Getting started

| # | Who and what | Expected | Test |
|---|---|---|---|
| S1 | Anna installs on iPhone and Mac, both signed in to iCloud with iCloud Drive on | Both sync without her opening Settings; positions meet within a minute of both apps being open | `apple_icloud_container_needs_no_setup` (folder store over the iCloud layout) |
| S2 | Ben has OneDrive on his Windows laptop | First start shows "We found OneDrive. Sync your reading with it?" One click; a `Reader` folder appears in OneDrive | `windows_finds_onedrive_dropbox_google_drive_icloud_nextcloud_syncthing` |
| S3 | Ben also has Dropbox | Both are offered, OneDrive first (Windows' own); he can pick either | same |
| S4 | Carla uses Nextcloud from her hoster and has the desktop client on Linux | The Nextcloud folder is offered; on her phone she picks "Nextcloud" and types server, user and app password | `linux_finds_dropbox_nextcloud_syncthing_pcloud`, `every_preset_makes_a_valid_address` |
| S5 | Deniz has a Telekom MagentaCLOUD account | Picks "MagentaCLOUD", types e-mail and app password; the address is filled in | `every_preset_makes_a_valid_address` |
| S6 | Emil types a wrong password | "The server didn't accept the user name or password." Nothing is saved, no files are written | `the_connection_test_explains_what_is_wrong` |
| S7 | Fatima types `http://` for a server on the internet | "Use an https:// address …" (plain http only for the local network) | `the_connection_test_explains_what_is_wrong` |
| S8 | Gregor's NAS answers, but its WebDAV ignores "create only" (nginx, rclone) | The test notes it, and sync still works, because every file's name carries a checksum of its contents | `the_connection_test_accepts_servers_that_replace_files`, `webdav_server_that_replaces_files_still_converges` |
| S9 | Hana chooses a folder the app can't write to | "This folder can't be written to …" before anything is saved | `the_folder_test_finds_read_only_folders` |
| S10 | A second phone joins a library that already has years of positions | The new device has everything after its first sync | `a_new_device_gets_everything_through_every_provider` |

## Living with it

| # | Situation | Expected | Test |
|---|---|---|---|
| L1 | OneDrive makes a conflict copy (`…-LAPTOP.seg`) | Ignored; never read, never deleted | `conflict_copies_from_every_client_are_ignored` |
| L2 | Dropbox: `… (Anna's conflicted copy 2026-12-14).seg` | same | same |
| L3 | Nextcloud: `… (conflicted copy 2026-12-14 101112).seg` | same | same |
| L4 | Syncthing: `….sync-conflict-20261214-101112-ABCDEFG.seg`, `.syncthing.*.tmp` | same | same |
| L5 | iCloud: `… 2.seg` duplicates and `.….icloud` placeholders | duplicates ignored; placeholders wait until downloaded | same, `icloud_placeholders_are_waited_for` |
| L6 | Google Drive keeps two files with the same name (`… (1).seg` on disk) | ignored | `conflict_copies_from_every_client_are_ignored` |
| L7 | Clients' own files: `desktop.ini`, `.DS_Store`, `.dropbox`, `.sync_*.db`, `.stfolder`, `Icon\r` | ignored, never deleted | same |
| L8 | Files arrive minutes late, out of order, or one device's file arrives before the folder exists elsewhere | Everyone ends with the same positions | `slow_and_out_of_order_clients_still_converge` |
| L9 | Someone uses "Restore deleted files" in OneDrive, Dropbox or Nextcloud: old, tidied-away files come back | Nothing goes backwards; tidying up removes them again | `files_restored_from_the_trash_change_nothing` |
| L10 | A folder on a case-insensitive disk (Windows, Mac) next to a Linux one | Names are lower case only, so they can't collide | `segment_names_are_lower_case_and_short` |
| L11 | Files-on-demand: a file is listed but not downloaded yet | Wait and try again next time; never treat it as damaged | `files_not_downloaded_yet_are_retried` |
| L12 | A server that is busy (429, 503) or offline for a week | The sync says "try again later"; nothing is lost; the next sync catches up | `a_busy_or_offline_server_loses_nothing` |
| L13 | A file was half uploaded when the laptop died | Unreadable files are skipped and the device writes them again | `half_written_files_are_skipped` |
| L14 | Two devices read the same book at the same time | The later page turn wins on both | `the_later_page_turn_wins_through_every_provider` |
| L15 | The person moves from Dropbox to OneDrive | Choosing a new place carries all positions over (the device writes everything again) | `moving_to_another_provider_keeps_everything` |
| L16 | The sync folder is deleted or emptied by someone | "Your library was removed" (existing message); joining again writes everything back | existing: `sync_scenarios.rs` |

## Across systems

These run on real machines in CI (`.github/workflows/cross-platform.yml`). One sync folder goes from Windows to Linux to macOS and back to Windows; each machine runs one step of `core/tests/cross_platform.rs` on what the one before left. Every normal test run also runs all four steps on one machine.

| # | Scenario | What is checked |
|---|---|---|
| X1 | A library started on Windows is joined from Linux | Positions, the theme and goals arrive unchanged; a book key with non-ASCII letters (`Grüße … Straßen.epub`) survives |
| X2 | Linux reads on in the same book | The later place wins on the Mac and back on Windows |
| X3 | A third system (Mac) joins and removes a book's place | The removal reaches Windows |
| X4 | Reading time from three systems | Weekly minutes and the reading rhythm add up across devices, and late-night reading counts for the evening before |
| X5 | Sync clients' own files and conflict copies (Windows `desktop.ini`, a Dropbox conflict copy written on Linux) | Never read, never deleted |
| X6 | A device comes back with the state it kept | Windows step 4 uses the state from step 1 and gets every change since |

Not covered yet: the apps themselves syncing with each other (the per-platform smoke tests each sync with their own local server), Android and iOS devices, and WebDAV across systems.

## Never

| # | Promise | Test |
|---|---|---|
| N1 | Sync never writes, renames or deletes anything outside `devices/<this device>/` in the chosen place | `only_our_own_files_are_touched_with_every_provider` and `data_safety.rs` |
| N2 | Books are never uploaded | `data_safety.rs` |
| N3 | Passwords stay in the system keychain; they are never written to the sync folder, logs or settings files | reviewed per platform; `the_connection_test_explains_what_is_wrong` checks no password appears in any message |
| N4 | Nothing is sent anywhere until the person turns sync on (iCloud on Apple is the person's own iCloud and only when iCloud Drive is on) | per platform |

## Not automatic (yet)

- **Google Drive, OneDrive and Dropbox on phones** need each company's sign-in (OAuth) and a
  registered app: an owner decision (CLAUDE.md: third parties). Until then: their desktop folders,
  or a WebDAV provider.
- **Proton Drive, Tresorit, MEGA** have no way in for other apps. Their desktop folders work.
- **iCloud on Android and Linux** has no way in.
