#!/usr/bin/env bash
set -euo pipefail

version="${1:?usage: package_macos.sh <version>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

cargo build --release -p axon-gui -p axon-cli --target aarch64-apple-darwin
cargo build --release -p axon-gui -p axon-cli --target x86_64-apple-darwin

dist="$root/dist/AxonProgrammer-$version-macOS"
app="$dist/Axon Programmer.app"
rm -rf "$root/dist"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

lipo -create -output "$app/Contents/MacOS/axon-programmer" target/aarch64-apple-darwin/release/axon-programmer target/x86_64-apple-darwin/release/axon-programmer
lipo -create -output "$dist/axon-cli" target/aarch64-apple-darwin/release/axon-cli target/x86_64-apple-darwin/release/axon-cli
cp assets/icon/icon.icns "$app/Contents/Resources/AppIcon.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Axon Programmer</string>
  <key>CFBundleDisplayName</key><string>Axon Programmer</string>
  <key>CFBundleIdentifier</key><string>eu.qrobotics.axon-programmer</string>
  <key>CFBundleExecutable</key><string>axon-programmer</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
PLIST

codesign --force --deep --sign - "$app"
cp README.md "$dist/README.md"
(cd "$root/dist" && ditto -c -k --keepParent "AxonProgrammer-$version-macOS" "AxonProgrammer-$version-macOS.zip")
echo "$root/dist/AxonProgrammer-$version-macOS.zip"
