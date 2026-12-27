#!/bin/sh
# Builds the ⌥Space launcher: mac/build-launcher.sh OUT.app [IDENTITY]. Without an identity it's
# signed ad hoc (enough for a Mac that built it: install.sh); with one, as a release is, with the
# hardened runtime and a timestamp, ready to notarize (release.sh). SPOT_LAUNCHER_ID gives a test
# build a bundle id of its own, so it's never taken for the installed one (run it with `--demo`:
# mac/Demo.swift).
set -eu
out="$1"
identity="${2:-}"
root="$(cd "$(dirname "$0")/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")"
rm -rf "$out"
mkdir -p "$out/Contents/MacOS"
# macOS 14 and up, Liquid Glass on 26 and up (decided when it runs)
swiftc -O -wmo -swift-version 5 -target arm64-apple-macos14 -o "$out/Contents/MacOS/SpotLauncher" "$root"/mac/*.swift
cat > "$out/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>${SPOT_LAUNCHER_ID:-com.github.boopdotpng.spot.launcher}</string>
  <key>CFBundleName</key><string>Spot Launcher</string>
  <key>CFBundleExecutable</key><string>SpotLauncher</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSUIElement</key><true/>
</dict></plist>
PLIST
if [ -n "$identity" ]; then
  codesign --force --options runtime --timestamp -s "$identity" "$out"
else
  codesign -s - --force "$out" 2>/dev/null
fi
