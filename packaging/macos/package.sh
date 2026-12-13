#!/usr/bin/env bash
# Build a .app bundle and a .dmg for macOS.
#
# Usage: package.sh <version> <binary> <arch> <out-dir>
#   arch: aarch64 | x86_64  (matches the runner and the built binary)
#
# Output (in <out-dir>):
#   dufs-desktop-<version>-macos-<arch>.dmg
#   dufs-desktop-<version>-macos-<arch>.tar.gz
#
# The bundle is unsigned. Users opening it from a GitHub release will need
#   xattr -dr com.apple.quarantine /Applications/dufs-desktop.app
# or the right-click > Open path through Gatekeeper.
set -euo pipefail

version=$1
bin=$2
arch=$3
out=$4

mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

app_name="dufs-desktop.app"
app="$work/$app_name"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

install -m755 "$bin" "$app/Contents/MacOS/dufs-desktop"
install -m644 assets/icon.png "$app/Contents/Resources/dufs-desktop.png"

# Gatekeeper wants the icon as .icns. `sips` and `iconutil` ship with macOS
# and convert a PNG into an ICNS container without third-party tooling.
# iconutil only accepts these exact sizes; 64 is intentionally absent.
iconset="$work/icon.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/icon.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) assets/icon.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/dufs-desktop.icns"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>dufs-desktop</string>
  <key>CFBundleDisplayName</key>
  <string>dufs-desktop</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.mikigo.dufs-desktop</string>
  <key>CFBundleVersion</key>
  <string>$version</string>
  <key>CFBundleShortVersionString</key>
  <string>$version</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleExecutable</key>
  <string>dufs-desktop</string>
  <key>CFBundleIconFile</key>
  <string>dufs-desktop.icns</string>
  <key>LSMinimumSystemVersion</key>
  <string>11.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSRequiresAquaSystemAppearance</key>
  <false/>
</dict>
</plist>
EOF

# Ad-hoc signature: enough for the bundle to launch on the build machine and
# for Apple Silicon, which refuses unsigned arm64 binaries.
codesign --force --deep --sign - "$app" 2>/dev/null || \
  echo "warning: codesign failed; the bundle is unsigned" >&2

# ---- dmg -------------------------------------------------------------------
dmg="dufs-desktop-$version-macos-$arch.dmg"
rm -f "$out/$dmg"
hdiutil create -volname "dufs-desktop" -srcfolder "$app" -ov -format UDZO \
  "$out/$dmg" >/dev/null

# ---- portable tarball ------------------------------------------------------
tar -C "$work" -czf "$out/dufs-desktop-$version-macos-$arch.tar.gz" "$app_name"

echo "packaged:"
ls -l "$out"
