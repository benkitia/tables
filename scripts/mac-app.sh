#!/bin/bash
# Builds dist/Tables.app on a Mac. It is signed for this machine only, unless SIGN_IDENTITY names a
# Developer ID certificate to sign it for everyone.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

mkdir -p dist
work=$(mktemp -d "$PWD/dist/.tables-build.XXXXXX")
cleanup_build() {
  if [ -e "$work/previous.app" ] && [ ! -e dist/Tables.app ]; then
    if ! mv "$work/previous.app" dist/Tables.app; then
      echo "The previous build is at $work/previous.app" >&2
      return
    fi
  fi
  rm -rf "$work"
}
trap cleanup_build EXIT
app="$work/Tables.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/tables "$app/Contents/MacOS/Tables"
strip "$app/Contents/MacOS/Tables"

set="$work/icon.iconset"
mkdir "$set"
for size in 16 32 128 256 512; do
  sips -z $size $size assets/icon.png --out "$set/icon_${size}x$size.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) assets/icon.png --out "$set/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$set" -o "$app/Contents/Resources/icon.icns"

# The light and dark icon that macOS 26 and later show. Older versions use icon.icns.
icon="$work/icon"
mkdir "$icon"
xcrun actool "$PWD/assets/Tables.icon" --compile "$icon" --app-icon Tables --platform macosx \
  --minimum-deployment-target 13.0 --output-partial-info-plist "$icon/info.plist" >&2
cp "$icon/Assets.car" "$app/Contents/Resources/Assets.car"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Tables</string>
  <key>CFBundleIdentifier</key><string>app.tables</string>
  <key>CFBundleExecutable</key><string>Tables</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundleIconName</key><string>Tables</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Delimited Text</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.comma-separated-values-text</string>
        <string>public.tab-separated-values-text</string>
      </array>
    </dict>
  </array>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSFileProviderDomainUsageDescription</key><string>Tables keeps your tables in the folder you choose there.</string>
</dict>
</plist>
PLIST
if [ -n "${SIGN_IDENTITY:-}" ]; then
  # Apple notarizes only apps with the hardened runtime and a timestamp.
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$app"
else
  codesign --force --sign - "$app"
fi
# Keep the last successful build until its replacement is signed.
# Hold the directory lock through cleanup so another build cannot race a rollback.
exec 9<dist
lockf 9
if [ -e dist/Tables.app ]; then
  mv dist/Tables.app "$work/previous.app"
fi
mv "$app" dist/Tables.app
du -sh dist/Tables.app
