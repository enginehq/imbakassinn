#!/bin/sh
# Builds dist/Imbakassinn.app, signed for this Mac only, or with the certificate named in
# SIGN_IDENTITY. The old app stays until the new one is ready, and a copy that is running keeps running.
set -eu
cd "$(dirname "$0")/.."
cargo build --release --locked
app=dist/new/Imbakassinn.app
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf dist/new
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "${CARGO_TARGET_DIR:-target}/release/imbakassinn" "$app/Contents/MacOS/Imbakassinn"
cp assets/imbakassinn.icns "$app/Contents/Resources/imbakassinn.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>Imbakassinn</string>
  <key>CFBundleIconFile</key><string>imbakassinn</string>
  <key>CFBundleIdentifier</key><string>is.imbakassinn.app</string>
  <key>CFBundleName</key><string>Imbakassinn</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>Til að senda útsendinguna í sjónvarpið með AirPlay.</string>
</dict></plist>
PLIST
if [ -n "${SIGN_IDENTITY:-}" ]; then
  codesign --force --sign "$SIGN_IDENTITY" --options runtime --timestamp "$app"
else
  codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"
rm -rf dist/Imbakassinn.app
mv "$app" dist/Imbakassinn.app
rmdir dist/new
echo dist/Imbakassinn.app
