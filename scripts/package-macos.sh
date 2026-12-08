#!/usr/bin/env bash
# Builds riff.o for macOS: a universal (Apple silicon + Intel) riff.o.app,
# packed as a .dmg and a .zip in dist/.
#
#   scripts/package-macos.sh
#
# The app is signed ad hoc, not notarized: on first launch macOS asks you to
# confirm opening it (right-click > Open, or System Settings > Privacy & Security).
set -euo pipefail

cd "$(dirname "$0")/.."
version="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
app="dist/riff.o.app"

rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
# Keep local paths (your home folder) out of the binary.
# (Encoded form: one flag per \x1f-separated field, so paths may contain spaces.)
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"$'\x1f'"--remap-path-prefix=$PWD=."
export MACOSX_DEPLOYMENT_TARGET=11.0
for t in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release -p riffo --target "$t"
done

rm -rf dist
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/riffo" \
  target/aarch64-apple-darwin/release/riffo target/x86_64-apple-darwin/release/riffo
cp assets/icon/icon.icns "$app/Contents/Resources/riffo.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>riff.o</string>
  <key>CFBundleDisplayName</key><string>riff.o</string>
  <key>CFBundleIdentifier</key><string>io.github.lostwizards.riffo</string>
  <key>CFBundleExecutable</key><string>riffo</string>
  <key>CFBundleIconFile</key><string>riffo</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>The tuner listens to your instrument through the microphone or audio interface.</string>
</dict>
</plist>
PLIST
codesign --force --deep --sign - "$app"

cp LICENSE-MIT LICENSE-APACHE THIRD_PARTY_NOTICES.md dist/
name="riffo-${version}-macos-universal"
(cd dist && ditto -c -k --keepParent riff.o.app "$name.zip")
staging="$(mktemp -d)"
cp -R "$app" LICENSE-MIT LICENSE-APACHE THIRD_PARTY_NOTICES.md "$staging/"
ln -s /Applications "$staging/Applications"
hdiutil create -quiet -volname "riff.o $version" -srcfolder "$staging" -ov -format UDZO "dist/$name.dmg"
rm -rf "$staging"
echo "Built dist/$name.dmg and dist/$name.zip"
