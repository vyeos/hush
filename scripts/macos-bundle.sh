#!/bin/sh
# Builds Hush.app from a compiled Hush binary. Used by the release workflow,
# and for a build of your own:
#
#   scripts/macos-bundle.sh STILL_BINARY OUTPUT_APP
#
# Run it from the repository root, on macOS (it needs sips, iconutil and
# codesign).

set -eu

if [ $# -ne 2 ]; then
  echo "usage: $0 STILL_BINARY OUTPUT_APP" >&2
  exit 1
fi
binary=$1
app=$2
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/hush"

iconset=$(mktemp -d)/Hush.iconset
mkdir -p "$iconset"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/brand/icon-512.png --out "$iconset/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) assets/brand/icon-512.png --out "$iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/Hush.icns"
rm -rf "$(dirname "$iconset")"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Hush</string>
  <key>CFBundleDisplayName</key><string>Hush</string>
  <key>CFBundleIdentifier</key><string>io.github.vyeos.hush</string>
  <key>CFBundleExecutable</key><string>hush</string>
  <key>CFBundleIconFile</key><string>Hush</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <!-- macOS asks before an app may record, and shows this line in the question. -->
  <key>NSMicrophoneUsageDescription</key><string>Hush records from the microphone you choose.</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Audio</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.audio</string>
        <string>com.microsoft.waveform-audio</string>
        <string>public.mp3</string>
        <string>org.xiph.flac</string>
        <string>org.xiph.ogg-vorbis</string>
        <string>public.mpeg-4-audio</string>
        <string>public.aac-audio</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
PLIST

# Ad-hoc signature: Apple Silicon refuses to run unsigned code. This is not a
# Developer ID signature, so a copy downloaded with a browser is still blocked
# by Gatekeeper until it is allowed (see the README).
codesign --force --deep --sign - "$app"
echo "Built $app"
