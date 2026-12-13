#!/bin/sh
# Builds the macOS Installer package from a built app:  build-pkg.sh <path/UntitledReader.app> <version> <out.pkg>
set -eu
app="$1"; version="$2"; out="$3"
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
mkdir -p "$work/root" "$work/res"
ditto "$app" "$work/root/UntitledReader.app"
# Always install into /Applications, even if a copy exists elsewhere.
pkgbuild --analyze --root "$work/root" "$work/components.plist"
plutil -replace 0.BundleIsRelocatable -bool NO "$work/components.plist"
pkgbuild --root "$work/root" --component-plist "$work/components.plist" --install-location /Applications \
  --identifier com.ubik.untitledreader.mac --version "$version" "$work/app.pkg"
cp "$here/../../LICENSE" "$work/res/LICENSE.txt"
sed "s/@VERSION@/$version/" "$here/distribution.xml" > "$work/distribution.xml"
productbuild --distribution "$work/distribution.xml" --resources "$work/res" --package-path "$work" "$out"
rm -rf "$work"
echo "Built $out"
