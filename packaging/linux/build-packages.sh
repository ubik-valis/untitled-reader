#!/bin/sh
# Builds the .deb and .rpm from a release binary:  build-packages.sh <binary> <version> <arch: x86_64|aarch64> <outdir>
# Installing either one through the system's software app shows its progress there.
set -eu
bin="$1"; version="$2"; arch="$3"; out="$4"
here="$(cd "$(dirname "$0")" && pwd)"; top="$here/../.."
pkgver="$(echo "$version" | tr - '~')"   # 1.2.3-main -> 1.2.3~main (sorts before 1.2.3)
case "$arch" in x86_64) debarch=amd64;; aarch64) debarch=arm64;; *) echo "unknown arch $arch" >&2; exit 1;; esac
mkdir -p "$out"

stage() {   # the installed files, under $1
  install -Dm755 "$bin" "$1/usr/bin/untitled-reader"
  install -Dm644 "$top/linux/data/com.ubik.untitledreader.desktop" "$1/usr/share/applications/com.ubik.untitledreader.desktop"
  for f in $(cd "$top/linux/data" && find icons -type f); do install -Dm644 "$top/linux/data/$f" "$1/usr/share/$f"; done
  install -Dm644 "$top/samples/long-sample.epub" "$1/usr/share/untitled-reader/long-sample.epub"
  install -Dm644 "$top/LICENSE" "$1/usr/share/licenses/untitled-reader/LICENSE"
  install -Dm644 "$top/NOTICE" "$1/usr/share/licenses/untitled-reader/NOTICE"
}

# Newest glibc symbol the binary uses, so the package asks for a new enough system.
glibc=$(objdump -T "$bin" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -V | tail -1)

# --- .deb (Debian 13, Ubuntu 24.04 and later) ---
deb="$(mktemp -d)"
stage "$deb"
install -Dm644 "$here/apparmor-profile" "$deb/etc/apparmor.d/untitled-reader"
mkdir -p "$deb/DEBIAN" "$deb/usr/share/doc/untitled-reader"
cp "$top/LICENSE" "$deb/usr/share/doc/untitled-reader/copyright"
size=$(du -sk "$deb" | cut -f1)
cat > "$deb/DEBIAN/control" <<CONTROL
Package: untitled-reader
Version: $pkgver
Architecture: $debarch
Maintainer: Untitled Reader contributors <noreply@github.com>
Installed-Size: $size
Depends: libc6 (>= $glibc), libgtk-4-1 (>= 4.12), libwebkitgtk-6.0-4, libsecret-1-0
Section: text
Priority: optional
Homepage: https://github.com/ubik-valis/untitled-reader
Description: EPUB reader (test build)
 Opens EPUB books, turns pages, changes text size and theme, and remembers
 where you were. Optional sync of reading positions and theme goes only
 through a folder or WebDAV server you choose.
CONTROL
echo /etc/apparmor.d/untitled-reader > "$deb/DEBIAN/conffiles"
cat > "$deb/DEBIAN/postinst" <<'SCRIPT'
#!/bin/sh
set -e
if [ "$1" = configure ] && command -v apparmor_parser >/dev/null 2>&1 && [ -d /sys/kernel/security/apparmor ]; then
  apparmor_parser -r -W /etc/apparmor.d/untitled-reader || true
fi
SCRIPT
cat > "$deb/DEBIAN/postrm" <<'SCRIPT'
#!/bin/sh
set -e
if [ "$1" = purge ] && command -v apparmor_parser >/dev/null 2>&1 && [ -d /sys/kernel/security/apparmor ]; then
  apparmor_parser -R /etc/apparmor.d/untitled-reader 2>/dev/null || true
fi
SCRIPT
chmod 755 "$deb/DEBIAN/postinst" "$deb/DEBIAN/postrm"
dpkg-deb --root-owner-group -Zxz --build "$deb" "$out/UntitledReader-$version-linux-$arch.deb"
rm -rf "$deb"

# --- .rpm (Fedora 40 and later, openSUSE Tumbleweed) ---
rpmtop="$(mktemp -d)"
stage "$rpmtop/root"
cat > "$rpmtop/untitled-reader.spec" <<SPEC
%global debug_package %{nil}
%global __strip /bin/true
%global _build_id_links none
Name: untitled-reader
Version: $(echo "$pkgver" | tr '~' '_' | sed 's/_.*//')
Release: $(echo "$pkgver" | grep -q '~' && echo "0.$(echo "$pkgver" | sed 's/.*~//')" || echo 1)
Summary: EPUB reader (test build)
License: Apache-2.0
URL: https://github.com/ubik-valis/untitled-reader
Requires: gtk4 >= 4.12
Requires: (webkitgtk6.0 or libwebkitgtk-6_0-4)
Requires: (libsecret or libsecret-1-0)
AutoReqProv: no

%description
Opens EPUB books, turns pages, changes text size and theme, and remembers
where you were. Optional sync of reading positions and theme goes only
through a folder or WebDAV server you choose.

%install
cp -a $rpmtop/root/. %{buildroot}/

%files
/usr/bin/untitled-reader
/usr/share/applications/com.ubik.untitledreader.desktop
/usr/share/icons/hicolor/*/apps/com.ubik.untitledreader.png
/usr/share/untitled-reader
%license /usr/share/licenses/untitled-reader/LICENSE
%license /usr/share/licenses/untitled-reader/NOTICE
SPEC
rpmbuild -bb --target "$arch" --define "_topdir $rpmtop/build" "$rpmtop/untitled-reader.spec" >/dev/null
cp "$rpmtop"/build/RPMS/*/*.rpm "$out/UntitledReader-$version-linux-$arch.rpm"
rm -rf "$rpmtop"
ls -l "$out"
