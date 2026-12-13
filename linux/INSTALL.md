# Untitled Reader for Linux (test build)

Needs GTK 4 and WebKitGTK 6.0 from your distribution:

- Debian 13, Ubuntu 24.04 or later: `sudo apt install libgtk-4-1 libwebkitgtk-6.0-4`
- Fedora 40 or later: `sudo dnf install gtk4 webkitgtk6.0`
- Arch Linux: `sudo pacman -S gtk4 webkitgtk-6.0`

Run it from this folder:

    ./bin/untitled-reader

To add it to your app menu, copy the folders into `~/.local`:

    cp -r bin share ~/.local/

The app keeps its books and settings in `~/.local/share/untitled-reader`.
