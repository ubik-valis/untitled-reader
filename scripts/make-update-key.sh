#!/bin/sh
# Makes the key that signs updates. Run once, by the owner, on your own computer:
#   scripts/make-update-key.sh
# - The public key goes into core/src/update_key.txt (commit it: the apps check updates with it).
# - The private key goes straight into the GitHub secret UPDATE_SIGNING_KEY (the release
#   workflow signs with it) and into this Mac's Keychain as a backup. It is never shown,
#   written to a file or logged.
# If the private key is lost, installed apps can't update themselves any more (people install
# the next version by hand once). Anyone with it can sign updates: keep it to yourself.
set -eu
cd "$(dirname "$0")/.."
pub=core/src/update_key.txt
if [ -s "$pub" ] && [ "${1:-}" != "--replace" ]; then
  echo "There is a key already ($pub). To make a new one anyway: $0 --replace"
  echo "(Apps with the old key then can't update themselves to versions signed with the new one.)"
  exit 1
fi
command -v gh >/dev/null || { echo "Needs the GitHub command line tool (gh), signed in."; exit 1; }
cargo build -q --release --manifest-path core/Cargo.toml --example update_sign
key=$(core/target/release/examples/update_sign keygen "$pub")
printf '%s' "$key" | gh secret set UPDATE_SIGNING_KEY
if command -v security >/dev/null; then
  security add-generic-password -U -s "Untitled Reader update signing key" -a release -w "$key"
  echo "Backup: in the Keychain as \"Untitled Reader update signing key\"."
fi
key=""
echo "Done. Public key: $(cat "$pub")"
echo "Commit $pub; from the next release on, the apps can update themselves."
