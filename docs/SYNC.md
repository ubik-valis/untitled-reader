# Sync

The reader syncs reading positions and settings between a reader's own devices through storage
the reader already has. There is no server of ours. This page describes the core part
(`core/src/sync/`), which every platform shares. All four apps use it (Apple, Android, Windows, Linux); Android syncs through WebDAV only for now.

## Where it can sync

| Storage | How | Platforms |
|---|---|---|
| A folder that a cloud app already syncs: iCloud Drive, OneDrive, Dropbox, Nextcloud, Syncthing | `FolderStore` | macOS, Windows, Linux (Android only with limits) |
| The app's own iCloud Drive folder (the default on Apple devices) | `FolderStore` on the app's iCloud container; files not downloaded yet are waited for | iPhone, iPad, Mac |
| WebDAV: Nextcloud, ownCloud, many NAS boxes | `WebDavStore`; the platform sends the requests with its own HTTP stack | all |

Sign-ins to Dropbox, OneDrive or Google Drive inside the app may follow later.

## How it avoids trouble with cloud folders

```text
<sync folder>/
  devices/
    <device>/
      00000001-<checksum>.seg     changes, written once, never changed
      00000002-<checksum>.seg
    <other device>/
      …
```

- **Each device writes only in its own folder** and never changes a file once written, so two
  devices never write the same file. A cloud has nothing to merge and can't make "conflicted
  copies".
- **A file holds changes to single values**, like "the position in this book" or "the theme".
  Each change carries a *hybrid logical clock* stamp: wall-clock time, a counter, and the
  device's name. It's always later than everything the device has seen, even when the device's
  clock is wrong.
- **The newest change wins**, the same way on every device, whatever order the files arrive in.
  Reading a file twice changes nothing. This holds for edits not sent yet too: a place reached
  offline at 10:00 doesn't beat one reached on another device at 11:00 just because it syncs
  later. (Until 2026-12-14 a device's unsent edit won; the many-device random test in
  `core/tests/sync_edge_cases.rs` showed that an older delete could wipe a newer note.)
- **Files are checked.** Each ends with a checksum, so a file still downloading or cut short is
  noticed and read again on a later sync. The checksum is also part of the file's name, so a
  name never comes back with different content.
- **A write is confirmed before it counts.** If the outcome is unknown (the connection dropped),
  the changes go out again in a new file. Copies are harmless.
- **Tidying up:** a device replaces its own old files with one summary. It deletes old files
  only after the summary is written, and only files it has read.
- **A different folder pauses sync.** Once a device has written, its folder must stay there.
  If it's gone, the app points at a different library or the folder was emptied. Sync pauses
  until the user chooses to join the folder as it is.
- **Deleting keeps nothing.** A deletion writes no trace of the old value, and tidying up removes
  the old files.

## WebDAV

The core speaks the protocol and the app sends the requests (the `Http` trait) with the system's
own HTTP stack: URLSession, OkHttp, HttpClient or libsoup. The system's TLS protects the
connection and its proxy settings apply. The core has no network or cryptography code.

- **Requests:** `PROPFIND` (depth 1) lists a folder; `GET` reads; `PUT` with
  `If-None-Match: *` creates a file without ever replacing one; `MKCOL` makes missing folders,
  including the library folder itself; `DELETE` removes.
- **Encryption in transit:** only `https://` addresses are accepted, or `http://` to this
  computer for testing. Sign-in details, queries and fragments in the address are refused.
- **Sign-in:** user name and password (for Nextcloud, an app password) are sent as HTTP Basic,
  which is safe only because the connection is encrypted. The app must keep the password in the
  system keychain.
- **Servers that ignore `If-None-Match`:** still safe, because a file's name carries a checksum
  of its content, so a replaced file holds the same bytes.
- **Tests:**
  - An in-memory server that behaves like Nextcloud: absolute and full-URL listings, encoded
    names, 409 for missing folders, and a variant that ignores `If-None-Match`.
  - A real Nextcloud on every change to the core (`.github/workflows/sync.yml`).

## The file format

Plain text, one change per line, fields separated by tabs:

```text
UR-SYNC 1
device	phone-1234
S	0001765650000000.000000.phone-1234	-	pos/book.epub	3 0.25
D	0001765650000500.000000.phone-1234	0001765640000000.000000.laptop-9	setting/theme
end	2	<checksum>
```

`S` sets a value and `D` deletes one. The second stamp is the value the change replaced, as the
device knew it. A newer app version writes a higher version number. Older apps skip such files
and tell the user to update.

## Tests

`core/src/sync/sim.rs` is a simulator. Two to four devices edit, sync, tidy up, crash and lose
unsaved state, with clocks off by hours. They work through a fake cloud folder that is slow and
out of date, and that cuts writes short, loses replies and fails at random. Each run must end
with every device, plus a new device that joins last, holding the same values.

- Every build runs 3,000 random runs, and the Linux build runs 100,000 more in release mode.
- Five planted mistakes must each be caught. These are mistakes the design rules out, such as
  deleting old files before the summary is written.
- The simulator has found two real problems, both fixed:
  - A file cut short could block a shared library file for good. So there is no shared file.
  - After a crash, tidying up could delete a file the device hadn't read.

Devices can also lose their state file outright and start again; nothing the cloud already has
may be lost.

To replay one run: `SYNC_SIM_SEED=123 cargo test --release --lib sync::sim::one_seed -- --ignored`.

More tests, run on every build:

| File | Checks |
|---|---|
| `core/tests/data_safety.rs` | Reading a book never changes the file (bytes and date, also read-only files). Sync never changes or removes anything else in the folder: books, other apps' files, cloud conflict copies, look-alikes in our own folders. Hostile names can't reach outside the folder. |
| `core/src/sync/webdav/tests.rs` | Over WebDAV only our own `.seg` files in our own device folders are ever written or deleted. |
| `core/tests/sync_scenarios.rs` | A clock ten years ahead can't freeze a position; a clock at 1970 still syncs; weeks offline keep both devices' books; removed stays removed; eight devices agree. |
| `core/src/sync/session.rs` | A damaged state file starts again and gets everything back from the cloud; edits survive a killed app; a stale journal is not applied twice. |
| `core/tests/performance.rs` | Speed budgets (release mode, every OS): a 300,000-word book, a 250,000-word chapter, 2,000 chapters, a 10,000-book library synced and read by a new device, tidying 300 files. |

## Not done yet

- Connecting the apps: the device name, where the state is kept, when to sync, settings,
  each platform's `Http`, keeping the WebDAV password in the keychain, and the C, JNI and C#
  bindings.
- Optional end-to-end encryption, off by default, with a passphrase plus a recovery key.
- Syncing book files, behind a switch per library and over Wi-Fi only by default.

## Connecting an app

Every app does the same, so sync looks and behaves alike everywhere.

**Settings: a "Sync" screen**, opened from the library.

- Choices:
  - **Off** (the default).
  - **Folder**: a folder that a cloud app keeps in sync. On Apple devices this includes iCloud
    Drive. Not on Android.
  - **WebDAV**: server address, user name and password.
- One line explains it: "Syncs your reading positions and theme between your devices through
  storage you choose. Books are not copied."
- WebDAV fields:
  - Address hint: `https://cloud.example.org/remote.php/dav/files/NAME/Reader/`.
  - Note: "For Nextcloud, create an app password under Settings → Security."
  - **Connect** saves the settings and syncs at once, then shows the result.
  - The password goes into the system's keychain (Keychain, Android Keystore, Windows
    Credential Locker, Secret Service) and nowhere else.
- Status line: "Last synced 14:02 · 2 devices", or the error message, or "Another device uses
  a newer version of the app; update to sync everything".
- **Sync now** button.
- Text size is not synced; it depends on the screen.

**The sync state:**

- The device name is a random lowercase UUID, made once and kept in the app's settings.
- The state lives in `sync-state.txt` in the app's own data folder:
  `rc_sync_open(path, device)` / `Core.syncOpen`. Next to it the core keeps `sync-state.journal`
  (one line per edit, so a page turn never rewrites the whole state) and, if the state was ever
  damaged, `sync-state.txt.damaged`. Apps must not touch these files.

**Values:**

- Position key: `rc_sync_book_key(identifier, fileName)`, where `identifier` is the book
  metadata's `identifier`.
- Position value: `"<spine> <progression>"` with 5 decimals, for example `"3 0.25000"`.
- Theme key: `setting/theme`, with value `paper`, `sepia` or `night`.

**When values change:**

- On every page change the app keeps its own position as before. It also calls
  `set(key, value, now)`.
- On a theme change: `set("setting/theme", key, now)`.
- When a book opens, the app uses `get(key)` if it has a value, because it's the newest from
  any device. Otherwise it uses its own saved position.

**When to sync** (off the main thread, one sync at a time):

- When the app starts or comes to the front.
- After closing a book.
- Every 5 minutes while the app is open.
- On **Sync now** and **Connect**.

**After a successful sync:**

- `import(key, value, 0)` every position the app knew before sync was on. It never replaces a
  newer position from another device.
- If `setting/theme` differs from the current theme, apply it.

**Library changed** (`"error":"libraryChanged"`): ask "This folder holds a different library.
Sync with it?", with **Sync with this folder** (calls `join_library`, then sync) and **Turn off
sync**.

**HTTP for WebDAV:**

- Use the system's client.
- 30-second timeout, no cookies, no redirects to another host.
- `User-Agent: UntitledReader/<version>`, and nothing personal.

## Providers

Every cloud is reached in one of two ways: a folder its desktop client keeps in sync (FolderStore), or WebDAV.

| Provider | iPhone, iPad | Android | Mac | Windows | Linux |
|---|---|---|---|---|---|
| iCloud Drive | folder | — | folder, found automatically | folder, found automatically | — |
| OneDrive, Google Drive, Dropbox, Box | — (needs the provider's sign-in, owner decision) | — (same) | folder, found automatically | folder, found automatically | Dropbox folder, found automatically |
| Nextcloud, ownCloud, MagentaCLOUD, HiDrive, GMX, WEB.DE, pCloud, Koofr, Hetzner, Yandex, Seafile, NAS | WebDAV preset | WebDAV preset (or the Nextcloud folder) | WebDAV preset or folder | WebDAV preset or folder | WebDAV preset or folder |
| Syncthing | — | folder (system picker) | folder, found automatically | folder, found automatically | folder, found automatically |

- **Presets** (`setup::PRESETS`, `rc_sync_presets_json`, `rc_sync_preset_address`) turn a user name into the WebDAV address. The person types only a user name and an app password. Sync always uses a `Reader` folder.
- **Finding folders** (`setup::find_folders`, `rc_sync_find_folders`) reads only:
  - Windows: the OneDrive variables, Dropbox's `info.json`, Nextcloud's `nextcloud.cfg` and Syncthing's `config.xml`;
  - Mac: the cloud folders in `~/Library/CloudStorage`;
  - Linux: the same Dropbox, Nextcloud and Syncthing files.

  It only offers folders that exist, and it sends nothing anywhere.
- **The connection test** (`setup::check_store`, `rc_sync_check_folder`, `rc_sync_check_webdav`) runs before a place is saved. It writes one test file in this device's own folder, then reads it, lists it and deletes it. It explains problems in plain words, and it reports servers that replace files (nginx, rclone). Those are safe, because file names never repeat.
- **Only our own names are read:** `00000012-0123456789abcdef.seg`. Conflict copies from OneDrive, Dropbox, iCloud, Google Drive, Nextcloud and Syncthing, the clients' own files, and half-downloaded files are ignored and never deleted.
- The scenarios and their end-to-end tests are in `docs/SYNC-SCENARIOS.md` and `core/tests/cloud_providers.rs`.
