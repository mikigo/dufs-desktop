#!/usr/bin/env bash
# Package the Linux build.
#
# Usage: package.sh <version> <binary> <arch> <out-dir>
#   arch: x86_64 | aarch64
#
# Produces:
#   dufs-desktop-<version>-linux-<arch>.tar.gz
#   dufs-desktop_<version>_<debarch>.deb
set -euo pipefail

version=$1
bin=$2
arch=$3
out=$4

case "$arch" in
  x86_64) debarch=amd64 ;;
  aarch64) debarch=arm64 ;;
  *) echo "unknown arch: $arch" >&2; exit 1 ;;
esac

mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# ---- portable tarball ------------------------------------------------------
name="dufs-desktop-$version-linux-$arch"
stage="$work/$name"
mkdir -p "$stage"
install -m755 "$bin" "$stage/dufs-desktop"
install -m644 README.md LICENSE "$stage/"
install -m644 packaging/linux/dufs-desktop.desktop "$stage/"
install -m644 assets/icon.png "$stage/dufs-desktop.png"
tar -C "$work" -czf "$out/$name.tar.gz" "$name"

# ---- Debian package --------------------------------------------------------
debroot="$work/deb"
mkdir -p "$debroot/DEBIAN" \
         "$debroot/usr/bin" \
         "$debroot/usr/share/applications" \
         "$debroot/usr/share/icons/hicolor/512x512/apps" \
         "$debroot/usr/share/doc/dufs-desktop"

install -m755 "$bin" "$debroot/usr/bin/dufs-desktop"
install -m644 packaging/linux/dufs-desktop.desktop "$debroot/usr/share/applications/"
install -m644 assets/icon.png "$debroot/usr/share/icons/hicolor/512x512/apps/dufs-desktop.png"
install -m644 LICENSE "$debroot/usr/share/doc/dufs-desktop/copyright"

installed_size=$(du -sk "$debroot/usr" | cut -f1)
cat > "$debroot/DEBIAN/control" <<EOF
Package: dufs-desktop
Version: $version
Architecture: $debarch
Maintainer: mikigo <mikigo@users.noreply.github.com>
Installed-Size: $installed_size
Depends: libc6, libgcc-s1, libgl1, libegl1, libx11-6, libxcb1, libxkbcommon0, libwayland-client0, libfontconfig1
Recommends: xdg-desktop-portal, fonts-noto-cjk
Section: utils
Priority: optional
Homepage: https://github.com/mikigo/dufs-desktop
Description: Desktop file manager for dufs servers
 A native egui client for dufs file servers: directory tree, file list,
 uploads, downloads and multiple server profiles.
EOF

dpkg-deb --root-owner-group --build "$debroot" \
  "$out/dufs-desktop_${version}_${debarch}.deb"

echo "packaged:"
ls -l "$out"
