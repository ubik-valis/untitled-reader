# Untitled Reader for Linux (test build)

Needs GTK 4, WebKitGTK 6.0 and libsecret (for the sync password) from your distribution:

- Debian 13, Ubuntu 24.04 or later: `sudo apt install libgtk-4-1 libwebkitgtk-6.0-4 libsecret-1-0`
- Fedora 40 or later: `sudo dnf install gtk4 webkitgtk6.0 libsecret`
- Arch Linux: `sudo pacman -S gtk4 webkitgtk-6.0 libsecret`

Read aloud also needs Speech Dispatcher (`speech-dispatcher` on Debian, Ubuntu, Fedora and
Arch); most desktops have it already. Without it, the app says so when you start reading aloud.

Run it from this folder:

    ./bin/untitled-reader

**Ubuntu 24.04 or later:** if the app closes as soon as you open a book, Ubuntu is stopping
the page engine from starting its sandbox, which keeps each book walled off from the rest of
your system. Allow it for this app only, once (asks for your password):

    ./allow-sandbox.sh

It adds one AppArmor rule for this program at its current place; run it again if you move
the folder. Please don't switch the sandbox off instead.

To add it to your app menu, copy the folders into `~/.local`:

    cp -r bin share ~/.local/

The app keeps its books and settings in `~/.local/share/untitled-reader`.
**Preferences** (in the header bar's menu, or Ctrl+,) picks the Appearance: Automatic (light or
dark like your desktop), Paper, Night, Nordic or Glass.
**Sync** (in the library's header bar) is off until you turn it on. It syncs reading positions
and the theme through a folder or a WebDAV server you choose; the WebDAV password is kept by
your desktop's keyring (Secret Service), never in a file.
