# Untitled Reader for Linux (test build)

Needs GTK 4 and WebKitGTK 6.0 from your distribution:

- Debian 13, Ubuntu 24.04 or later: `sudo apt install libgtk-4-1 libwebkitgtk-6.0-4`
- Fedora 40 or later: `sudo dnf install gtk4 webkitgtk6.0`
- Arch Linux: `sudo pacman -S gtk4 webkitgtk-6.0`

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
