#!/bin/sh
# Ubuntu 24.04 and later only let apps that come with an AppArmor rule start a sandbox. The
# page engine (WebKitGTK) keeps every book in such a sandbox, so without a rule the app stops
# when a book opens ("bwrap: setting up uid map: Permission denied").
#
# This adds a rule for this one program, at the place it is now, that allows exactly that and
# nothing else. Run it again after moving the program. Needs administrator rights (sudo).
set -eu
[ -d /etc/apparmor.d ] || { echo "No AppArmor on this system: nothing to do."; exit 0; }
app="$(cd "$(dirname "$0")" && pwd)/bin/untitled-reader"
[ -x "$app" ] || { echo "Can't find $app" >&2; exit 1; }
case "$app" in *[[:space:]\"\{\}\[\]*?^,]*) echo "Please move the folder to a path without spaces or special characters first." >&2; exit 1;; esac
rule=/etc/apparmor.d/untitled-reader
sudo tee "$rule" > /dev/null <<RULE
# Lets Untitled Reader's page engine start its sandbox (added by allow-sandbox.sh).
abi <abi/4.0>,
include <tunables/global>

profile untitled-reader $app flags=(unconfined) {
  userns,
  include if exists <local/untitled-reader>
}
RULE
sudo apparmor_parser -r "$rule"
echo "Done. To undo: sudo rm $rule && sudo systemctl reload apparmor"
