#!/bin/bash
# Build "WA Blur.app" dari Sources/main.swift (butuh Xcode Command Line Tools).
set -euo pipefail
cd "$(dirname "$0")"

APP="build/WA Blur.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

SRC="$(mktemp -d)/main.swift"; cp Sources/main.swift "$SRC"   # salinan: OneDrive kadang menyentuh file saat build
swiftc -O -target arm64-apple-macos13 "$SRC" -o build/WABlur-arm64
swiftc -O -target x86_64-apple-macos13 "$SRC" -o build/WABlur-x86_64
lipo -create build/WABlur-arm64 build/WABlur-x86_64 -output "$APP/Contents/MacOS/WABlur"
rm build/WABlur-arm64 build/WABlur-x86_64

cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>WA Blur</string>
  <key>CFBundleDisplayName</key><string>WA Blur</string>
  <key>CFBundleIdentifier</key><string>local.wablur.WABlur</string>
  <key>CFBundleExecutable</key><string>WABlur</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

codesign --force --deep --sign - "$APP"
echo "OK: $APP"
